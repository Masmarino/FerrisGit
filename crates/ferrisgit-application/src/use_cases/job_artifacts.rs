use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{Job, JobStatus};
use ferrisgit_domain::job_artifacts::{JobArtifact, JobArtifactStoragePort, JobArtifactStorePort};
use ferrisgit_domain::pipeline::PipelineStorePort;
use ferrisgit_domain::settings::SystemSettingsStorePort;
use uuid::Uuid;

/// How many expired archives one statement of the sweep forgets.
const SWEEP_BATCH: i64 = 500;

/// Where a job's upload goes, and how much it may hold.
#[derive(Debug, Clone)]
pub struct ArtifactUpload {
    pub job_id: Uuid,
    pub repository_id: Uuid,
    pub disk_path: String,
    /// The final file; the upload is written beside it first.
    pub file: PathBuf,
    pub max_bytes: u64,
    pub expire_in_seconds: i64,
}

/// The archive of what a job keeps: accepted while the job runs, read until it expires, then swept.
pub struct JobArtifactsUseCase {
    pub pipelines: Arc<dyn PipelineStorePort>,
    pub artifacts: Arc<dyn JobArtifactStorePort>,
    pub storage: Arc<dyn JobArtifactStoragePort>,
    pub settings: Arc<dyn SystemSettingsStorePort>,
}

impl JobArtifactsUseCase {
    /// A running job that declares `artifacts` may upload them, once its script is over. The caller has checked that
    /// the uploader is this job's runner, or holds this job's token.
    pub async fn start_upload(&self, job: &Job) -> Result<ArtifactUpload, DomainError> {
        if job.status != JobStatus::Running {
            return Err(DomainError::Conflict(
                "the job is not running: its artifacts can't change any more".to_string(),
            ));
        }
        let Some(spec) = &job.artifacts else {
            return Err(DomainError::Validation(
                "this job declares no artifacts".to_string(),
            ));
        };
        let pipeline = self
            .pipelines
            .find_by_id(job.pipeline_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("job".to_string()))?;
        let settings = self.settings.get().await?;
        let disk_path = self.storage.disk_path(pipeline.repository_id, job.id);
        Ok(ArtifactUpload {
            job_id: job.id,
            repository_id: pipeline.repository_id,
            file: self.storage.absolute_path(&disk_path),
            disk_path,
            max_bytes: u64::try_from(settings.max_artifact_size_mb.max(1)).unwrap_or(1)
                * 1024
                * 1024,
            expire_in_seconds: spec.expire_in_seconds,
        })
    }

    /// Once the upload is in place at `upload.file`.
    pub async fn finish_upload(
        &self,
        upload: &ArtifactUpload,
        size_bytes: u64,
        now: DateTime<Utc>,
    ) -> Result<JobArtifact, DomainError> {
        let artifact = JobArtifact {
            job_id: upload.job_id,
            repository_id: upload.repository_id,
            disk_path: upload.disk_path.clone(),
            size_bytes: i64::try_from(size_bytes).unwrap_or(i64::MAX),
            created_at: now,
            expires_at: now + Duration::seconds(upload.expire_in_seconds),
        };
        self.artifacts.save(&artifact).await?;
        Ok(artifact)
    }

    /// The archive of a job, with its file, unless it expired. The caller has checked that the reader may see the job.
    pub async fn find(
        &self,
        job_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<(JobArtifact, PathBuf)>, DomainError> {
        Ok(self
            .artifacts
            .find(job_id)
            .await?
            .filter(|artifact| artifact.expires_at > now)
            .map(|artifact| {
                let file = self.storage.absolute_path(&artifact.disk_path);
                (artifact, file)
            }))
    }

    /// The archives of these jobs that haven't expired.
    pub async fn list_for_jobs(
        &self,
        job_ids: &[Uuid],
        now: DateTime<Utc>,
    ) -> Result<Vec<JobArtifact>, DomainError> {
        let mut artifacts = self.artifacts.list_for_jobs(job_ids).await?;
        artifacts.retain(|artifact| artifact.expires_at > now);
        Ok(artifacts)
    }

    /// Forgets the expired archives and deletes their files. Returns how many went.
    pub async fn sweep(&self, now: DateTime<Utc>) -> Result<usize, DomainError> {
        let mut swept = 0;
        loop {
            let expired = self.artifacts.take_expired(now, SWEEP_BATCH).await?;
            for artifact in &expired {
                if let Err(e) = self.storage.delete(&artifact.disk_path).await {
                    tracing::warn!(job_id = %artifact.job_id, "failed to delete expired artifacts: {e}");
                }
            }
            swept += expired.len();
            if (expired.len() as i64) < SWEEP_BATCH {
                return Ok(swept);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeJobArtifacts, FakePipelines, FakeSystemSettings};
    use crate::use_cases::fixtures;
    use ferrisgit_domain::job_artifacts::{ArtifactsWhen, JobArtifactsSpec};
    use ferrisgit_domain::pipeline::PipelineStatus;
    use std::sync::Mutex;

    struct FakeStorage {
        deleted: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl JobArtifactStoragePort for FakeStorage {
        fn disk_path(&self, repository_id: Uuid, job_id: Uuid) -> String {
            format!("job-artifacts/{repository_id}/{job_id}.tar.gz")
        }
        fn absolute_path(&self, disk_path: &str) -> PathBuf {
            PathBuf::from("/data").join(disk_path)
        }
        async fn delete(&self, disk_path: &str) -> Result<(), DomainError> {
            self.deleted.lock().unwrap().push(disk_path.to_string());
            Ok(())
        }
        async fn delete_all_for_repository(&self, _: Uuid) -> Result<(), DomainError> {
            Ok(())
        }
    }

    fn use_case(
        pipelines: Vec<ferrisgit_domain::pipeline::Pipeline>,
    ) -> (JobArtifactsUseCase, Arc<FakeStorage>, Arc<FakeJobArtifacts>) {
        let storage = Arc::new(FakeStorage {
            deleted: Mutex::new(vec![]),
        });
        let artifacts = Arc::new(FakeJobArtifacts::default());
        (
            JobArtifactsUseCase {
                pipelines: Arc::new(FakePipelines::new(pipelines)),
                artifacts: artifacts.clone(),
                storage: storage.clone(),
                settings: Arc::new(FakeSystemSettings::new(fixtures::system_settings())),
            },
            storage,
            artifacts,
        )
    }

    fn running_job(pipeline_id: Uuid) -> Job {
        let mut job = fixtures::job(pipeline_id, JobStatus::Running);
        job.artifacts = Some(JobArtifactsSpec {
            paths: vec!["dist/".to_string()],
            when: ArtifactsWhen::OnSuccess,
            expire_in_seconds: 3_600,
        });
        job
    }

    #[tokio::test]
    async fn a_running_job_with_artifacts_uploads_under_its_repository_and_they_expire() {
        let pipeline = fixtures::pipeline(Uuid::new_v4(), PipelineStatus::Running);
        let (use_case, storage, _) = use_case(vec![pipeline.clone()]);
        let job = running_job(pipeline.id);

        let upload = use_case.start_upload(&job).await.unwrap();
        assert_eq!(
            upload.disk_path,
            format!("job-artifacts/{}/{}.tar.gz", pipeline.repository_id, job.id)
        );
        assert_eq!(upload.max_bytes, 100 * 1024 * 1024);

        let now = Utc::now();
        let artifact = use_case.finish_upload(&upload, 42, now).await.unwrap();
        assert_eq!(artifact.expires_at, now + Duration::hours(1));
        assert!(use_case.find(job.id, now).await.unwrap().is_some());
        assert_eq!(
            use_case.list_for_jobs(&[job.id], now).await.unwrap().len(),
            1
        );

        let later = now + Duration::hours(2);
        assert!(use_case.find(job.id, later).await.unwrap().is_none());
        assert_eq!(use_case.sweep(later).await.unwrap(), 1);
        assert_eq!(
            storage.deleted.lock().unwrap().as_slice(),
            &[upload.disk_path]
        );
        assert_eq!(use_case.sweep(later).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn only_a_running_job_that_declares_artifacts_uploads() {
        let pipeline = fixtures::pipeline(Uuid::new_v4(), PipelineStatus::Running);
        let (use_case, _, _) = use_case(vec![pipeline.clone()]);

        let mut finished = running_job(pipeline.id);
        finished.status = JobStatus::Success;
        assert!(matches!(
            use_case.start_upload(&finished).await,
            Err(DomainError::Conflict(_))
        ));
        let mut without = running_job(pipeline.id);
        without.artifacts = None;
        assert!(matches!(
            use_case.start_upload(&without).await,
            Err(DomainError::Validation(_))
        ));
    }
}
