use std::sync::Arc;

use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{JobStatus, JobStorePort};
use ferrisgit_domain::job_reports::{
    JobReport, JobReportStoragePort, JobReportStorePort, JobTokenPort, MAX_REPORTS_PER_JOB,
    ReportFormat, check_report, check_report_name,
};
use ferrisgit_domain::pipeline::PipelineStorePort;
use uuid::Uuid;

use crate::token_hash::hash_token;
use crate::use_cases::record_findings::RecordFindingsUseCase;

/// The reports jobs attach to their pipeline: checked when they arrive, then kept with the pipeline.
pub struct JobReportsUseCase {
    pub jobs: Arc<dyn JobStorePort>,
    pub pipelines: Arc<dyn PipelineStorePort>,
    pub reports: Arc<dyn JobReportStorePort>,
    pub storage: Arc<dyn JobReportStoragePort>,
    pub tokens: Arc<dyn JobTokenPort>,
    pub record_findings: RecordFindingsUseCase,
}

impl JobReportsUseCase {
    /// The job whose `CI_JOB_TOKEN` this is, while the job runs. Anything else is refused alike, so that a caller can't
    /// tell a finished job's token from one that never existed.
    pub async fn job_of_token(&self, token: &str) -> Result<Uuid, DomainError> {
        self.tokens
            .unfinished_job(&hash_token(token))
            .await?
            .ok_or_else(|| DomainError::Unauthorized("invalid token".to_string()))
    }

    /// Attaches `content` to the running job `job_id`, as a report of `format` named `name` (the format's own name when
    /// there is none). It replaces the job's earlier report of the same format and name.
    pub async fn attach(
        &self,
        job_id: Uuid,
        format: ReportFormat,
        name: Option<&str>,
        content: &[u8],
        now: DateTime<Utc>,
    ) -> Result<JobReport, DomainError> {
        let name = name.unwrap_or(format.as_str());
        check_report_name(name)?;
        let job = self
            .jobs
            .find_without_logs(job_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("job".to_string()))?;
        if job.status != JobStatus::Running {
            return Err(DomainError::Conflict(
                "the job is not running: it can't attach reports any more".to_string(),
            ));
        }
        if self.reports.count_for_job(job_id).await? >= MAX_REPORTS_PER_JOB {
            let replaces = self
                .reports
                .list_for_pipeline(job.pipeline_id)
                .await?
                .iter()
                .any(|r| r.job_id == job_id && r.format == format && r.name == name);
            if !replaces {
                return Err(DomainError::Validation(format!(
                    "a job attaches {MAX_REPORTS_PER_JOB} reports at most"
                )));
            }
        }
        let encoding = check_report(format, content)?;
        let pipeline = self
            .pipelines
            .find_by_id(job.pipeline_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("job".to_string()))?;

        let id = Uuid::new_v4();
        let disk_path = self.storage.disk_path(pipeline.repository_id, id, encoding);
        self.storage.write(&disk_path, content).await?;
        let report = JobReport {
            id,
            job_id,
            pipeline_id: pipeline.id,
            repository_id: pipeline.repository_id,
            format,
            name: name.to_string(),
            encoding,
            disk_path: disk_path.clone(),
            size_bytes: content.len() as i64,
            created_at: now,
        };
        let saved = match self.reports.save(&report).await {
            Ok(saved) => saved,
            Err(e) => {
                self.storage.delete(&disk_path).await.ok();
                return Err(e);
            }
        };
        if let Some(replaced) = saved.replaced_disk_path
            && replaced != disk_path
            && let Err(e) = self.storage.delete(&replaced).await
        {
            tracing::warn!(report_id = %saved.report.id, "failed to delete a replaced report: {e}");
        }
        // The report is kept whatever comes of this: the job gets the error, and can send it again.
        if format == ReportFormat::Sarif {
            self.record_findings
                .execute(&pipeline, job_id, name, content, now)
                .await?;
        }
        Ok(saved.report)
    }

    pub async fn list(&self, pipeline_id: Uuid) -> Result<Vec<JobReport>, DomainError> {
        self.reports.list_for_pipeline(pipeline_id).await
    }

    /// A report of `pipeline_id`; one of another pipeline is not found, like one that doesn't exist.
    pub async fn find(&self, pipeline_id: Uuid, report_id: Uuid) -> Result<JobReport, DomainError> {
        self.reports
            .find(report_id)
            .await?
            .filter(|report| report.pipeline_id == pipeline_id)
            .ok_or_else(|| DomainError::NotFound("report".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        FakeFindings, FakeJobReports, FakeJobTokens, FakeJobs, FakeMergeRequests, FakePipelines,
    };
    use crate::use_cases::fixtures;
    use ferrisgit_domain::job::Job;
    use ferrisgit_domain::job_reports::{JobTokenPort, MAX_REPORTS_PER_JOB, ReportEncoding};
    use ferrisgit_domain::pipeline::PipelineStatus;
    use std::path::PathBuf;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeStorage {
        written: Mutex<Vec<String>>,
        deleted: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl JobReportStoragePort for FakeStorage {
        fn disk_path(
            &self,
            repository_id: Uuid,
            report_id: Uuid,
            encoding: ReportEncoding,
        ) -> String {
            format!(
                "job-reports/{repository_id}/{report_id}.{}",
                encoding.extension()
            )
        }
        fn absolute_path(&self, disk_path: &str) -> PathBuf {
            PathBuf::from("/data").join(disk_path)
        }
        async fn write(&self, disk_path: &str, _: &[u8]) -> Result<(), DomainError> {
            self.written.lock().unwrap().push(disk_path.to_string());
            Ok(())
        }
        async fn delete(&self, disk_path: &str) -> Result<(), DomainError> {
            self.deleted.lock().unwrap().push(disk_path.to_string());
            Ok(())
        }
        async fn delete_all_for_repository(&self, _: Uuid) -> Result<(), DomainError> {
            Ok(())
        }
    }

    const JUNIT: &[u8] = b"<testsuite name='unit'><testcase name='a'/></testsuite>";

    fn use_case(
        jobs: Vec<Job>,
        pipeline_id: Uuid,
    ) -> (JobReportsUseCase, Arc<FakeStorage>, Arc<FakeJobTokens>) {
        let storage = Arc::new(FakeStorage::default());
        let tokens = Arc::new(FakeJobTokens::default());
        let pipelines = Arc::new(FakePipelines::new(vec![fixtures::pipeline(
            pipeline_id,
            PipelineStatus::Running,
        )]));
        (
            JobReportsUseCase {
                jobs: Arc::new(FakeJobs::new(jobs)),
                pipelines: pipelines.clone(),
                reports: Arc::new(FakeJobReports::default()),
                storage: storage.clone(),
                tokens: tokens.clone(),
                record_findings: RecordFindingsUseCase {
                    pipelines,
                    merge_requests: Arc::new(FakeMergeRequests::empty()),
                    findings: Arc::new(FakeFindings::default()),
                },
            },
            storage,
            tokens,
        )
    }

    #[tokio::test]
    async fn a_running_job_attaches_reports_and_a_second_one_of_the_same_name_replaces_the_first() {
        let pipeline_id = Uuid::new_v4();
        let job = fixtures::job(pipeline_id, JobStatus::Running);
        let (reports, storage, _) = use_case(vec![job.clone()], pipeline_id);
        let now = Utc::now();

        let first = reports
            .attach(job.id, ReportFormat::Junit, None, JUNIT, now)
            .await
            .unwrap();
        assert_eq!(first.name, "junit", "without a name, the format's own");
        assert_eq!(first.encoding, ReportEncoding::Xml);
        assert_eq!(first.size_bytes, JUNIT.len() as i64);
        assert_eq!(first.pipeline_id, pipeline_id);

        let second = reports
            .attach(job.id, ReportFormat::Junit, None, JUNIT, now)
            .await
            .unwrap();
        assert_eq!(second.id, first.id);
        assert_eq!(
            storage.deleted.lock().unwrap().as_slice(),
            [first.disk_path.as_str()]
        );

        reports
            .attach(
                job.id,
                ReportFormat::Lcov,
                Some("rust"),
                b"SF:a\nend_of_record\n",
                now,
            )
            .await
            .unwrap();
        let listed = reports.list(pipeline_id).await.unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(
            reports.find(pipeline_id, first.id).await.unwrap().id,
            first.id
        );
        assert!(matches!(
            reports.find(Uuid::new_v4(), first.id).await,
            Err(DomainError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn a_report_is_refused_before_anything_is_written() {
        let pipeline_id = Uuid::new_v4();
        let running = fixtures::job(pipeline_id, JobStatus::Running);
        let finished = fixtures::job(pipeline_id, JobStatus::Success);
        let (reports, storage, _) = use_case(vec![running.clone(), finished.clone()], pipeline_id);
        let now = Utc::now();

        let refused = reports
            .attach(finished.id, ReportFormat::Junit, None, JUNIT, now)
            .await;
        assert!(
            matches!(refused, Err(DomainError::Conflict(_))),
            "{refused:?}"
        );
        let refused = reports
            .attach(running.id, ReportFormat::Sarif, None, JUNIT, now)
            .await;
        assert!(
            matches!(refused, Err(DomainError::Validation(_))),
            "{refused:?}"
        );
        let refused = reports
            .attach(running.id, ReportFormat::Junit, Some("../x"), JUNIT, now)
            .await;
        assert!(
            matches!(refused, Err(DomainError::Validation(_))),
            "{refused:?}"
        );
        let refused = reports
            .attach(Uuid::new_v4(), ReportFormat::Junit, None, JUNIT, now)
            .await;
        assert!(
            matches!(refused, Err(DomainError::NotFound(_))),
            "{refused:?}"
        );
        assert!(storage.written.lock().unwrap().is_empty());

        for index in 0..MAX_REPORTS_PER_JOB {
            reports
                .attach(
                    running.id,
                    ReportFormat::Junit,
                    Some(&format!("r{index}")),
                    JUNIT,
                    now,
                )
                .await
                .unwrap();
        }
        let refused = reports
            .attach(
                running.id,
                ReportFormat::Junit,
                Some("one-more"),
                JUNIT,
                now,
            )
            .await;
        assert!(
            matches!(refused, Err(DomainError::Validation(_))),
            "{refused:?}"
        );
        reports
            .attach(running.id, ReportFormat::Junit, Some("r0"), JUNIT, now)
            .await
            .expect("replacing one is still allowed");
    }

    #[tokio::test]
    async fn only_a_known_token_names_a_job() {
        let pipeline_id = Uuid::new_v4();
        let (reports, _, tokens) = use_case(vec![], pipeline_id);
        let job_id = Uuid::new_v4();
        tokens
            .issue(job_id, &hash_token("fgr_secret"))
            .await
            .unwrap();

        assert_eq!(reports.job_of_token("fgr_secret").await.unwrap(), job_id);
        assert!(matches!(
            reports.job_of_token("fgr_other").await,
            Err(DomainError::Unauthorized(_))
        ));
    }
}
