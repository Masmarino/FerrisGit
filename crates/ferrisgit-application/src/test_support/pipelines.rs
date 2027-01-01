use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{Job, JobStatus, JobStorePort, NewJob, runnable_jobs};
use ferrisgit_domain::job_execution::JobExecutionPort;
use ferrisgit_domain::pipeline::{NewPipeline, Pipeline, PipelineStatus, PipelineStorePort};
use ferrisgit_domain::pipeline_file_reader::PipelineFileReaderPort;
use uuid::Uuid;

use super::{filter_in, find_in, update_in};

pub struct FakeJobs {
    jobs: Mutex<Vec<Job>>,
}

impl FakeJobs {
    pub fn new(jobs: Vec<Job>) -> Self {
        Self {
            jobs: Mutex::new(jobs),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, id: Uuid) -> Option<Job> {
        find_in(&self.jobs, |j| j.id == id)
    }

    pub fn snapshot(&self) -> Vec<Job> {
        self.jobs.lock().unwrap().clone()
    }
}

#[async_trait]
impl JobStorePort for FakeJobs {
    async fn list_waiting_manual(
        &self,
        _repository_ids: &[Uuid],
        _since: chrono::DateTime<chrono::Utc>,
        _limit: i64,
    ) -> Result<Vec<ferrisgit_domain::job::WaitingJob>, DomainError> {
        Ok(Vec::new())
    }
    async fn create(&self, new_job: NewJob) -> Result<Job, DomainError> {
        let job = Job {
            secrets: new_job.secrets,
            id: Uuid::new_v4(),
            pipeline_id: new_job.pipeline_id,
            stage: new_job.stage,
            name: new_job.name,
            image: new_job.image,
            script: new_job.script,
            variables: new_job.variables,
            needs: new_job.needs,
            tags: new_job.tags,
            cache: new_job.cache,
            artifacts: new_job.artifacts,
            status: if new_job.manual && new_job.started_by.is_none() {
                JobStatus::Manual
            } else {
                JobStatus::Pending
            },
            runner_id: None,
            logs: String::new(),
            created_at: Utc::now(),
            started_at: None,
            finished_at: None,
            manual: new_job.manual,
            started_by: new_job.started_by,
        };
        self.jobs.lock().unwrap().push(job.clone());
        Ok(job)
    }

    async fn copy_finished(&self, id: Uuid, pipeline_id: Uuid) -> Result<Job, DomainError> {
        let copy = Job {
            id: Uuid::new_v4(),
            pipeline_id,
            created_at: Utc::now(),
            ..find_in(&self.jobs, |j| j.id == id && j.status.is_terminal())
                .ok_or_else(|| DomainError::NotFound("job".to_string()))?
        };
        self.jobs.lock().unwrap().push(copy.clone());
        Ok(copy)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Job>, DomainError> {
        Ok(find_in(&self.jobs, |j| j.id == id))
    }

    async fn list_for_pipeline(&self, pipeline_id: Uuid) -> Result<Vec<Job>, DomainError> {
        let mut jobs: Vec<Job> = filter_in(&self.jobs, |j| j.pipeline_id == pipeline_id);
        jobs.sort_by_key(|j| j.created_at);
        Ok(jobs)
    }

    /// Claims the earliest pending job whose tags fit the runner and that `runnable_jobs` releases in its pipeline.
    async fn claim_next(
        &self,
        runner_id: Uuid,
        runner_tags: &[String],
    ) -> Result<Option<Job>, DomainError> {
        let mut jobs = self.jobs.lock().unwrap();
        let snapshot = jobs.clone();
        let mut pipeline_ids: Vec<Uuid> = snapshot.iter().map(|j| j.pipeline_id).collect();
        pipeline_ids.sort();
        pipeline_ids.dedup();
        let mut candidates: Vec<Job> = Vec::new();
        for pipeline_id in pipeline_ids {
            let mut siblings: Vec<Job> = snapshot
                .iter()
                .filter(|j| j.pipeline_id == pipeline_id)
                .cloned()
                .collect();
            siblings.sort_by_key(|j| j.created_at);
            candidates.extend(
                runnable_jobs(&siblings)
                    .into_iter()
                    .filter(|job| job.tags.iter().all(|t| runner_tags.contains(t)))
                    .cloned(),
            );
        }
        candidates.sort_by_key(|j| j.created_at);
        let Some(mut claimed) = candidates.into_iter().next() else {
            return Ok(None);
        };
        claimed.status = JobStatus::Running;
        claimed.runner_id = Some(runner_id);
        if let Some(stored) = jobs.iter_mut().find(|j| j.id == claimed.id) {
            *stored = claimed.clone();
        }
        Ok(Some(claimed))
    }

    async fn append_logs_at(
        &self,
        _id: Uuid,
        _position: usize,
        _chunk: &str,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }
    async fn replace_logs(&self, _id: Uuid, _logs: &str) -> Result<(), DomainError> {
        unimplemented!()
    }
    async fn append_logs(&self, id: Uuid, chunk: &str) -> Result<(), DomainError> {
        update_in(
            &self.jobs,
            |j| j.id == id,
            |job| {
                job.logs.push_str(chunk);
            },
        );
        Ok(())
    }

    /// Terminal statuses are final: a job already in one is left alone and this returns `false`, as for an unknown id.
    async fn update_status(&self, id: Uuid, status: JobStatus) -> Result<bool, DomainError> {
        let mut jobs = self.jobs.lock().unwrap();
        let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
            return Ok(false);
        };
        if job.status.is_terminal() {
            return Ok(false);
        }
        job.status = status;
        Ok(true)
    }

    async fn start_manual(&self, id: Uuid, user_id: Uuid) -> Result<bool, DomainError> {
        let mut jobs = self.jobs.lock().unwrap();
        let Some(job) = jobs
            .iter_mut()
            .find(|j| j.id == id && j.status == JobStatus::Manual)
        else {
            return Ok(false);
        };
        job.status = JobStatus::Pending;
        job.started_by = Some(user_id);
        Ok(true)
    }

    async fn release_jobs_claimed_by(&self, runner_id: Uuid) -> Result<u64, DomainError> {
        let mut released = 0;
        for job in self.jobs.lock().unwrap().iter_mut() {
            if job.runner_id == Some(runner_id) && job.status == JobStatus::Running {
                job.status = JobStatus::Pending;
                job.runner_id = None;
                released += 1;
            }
        }
        Ok(released)
    }

    async fn count_running(&self) -> Result<i64, DomainError> {
        Ok(self
            .jobs
            .lock()
            .unwrap()
            .iter()
            .filter(|j| j.status == JobStatus::Running)
            .count() as i64)
    }

    async fn list_runnable(&self, pipeline_id: Uuid) -> Result<Vec<Job>, DomainError> {
        let jobs = self.list_for_pipeline(pipeline_id).await?;
        Ok(runnable_jobs(&jobs).into_iter().cloned().collect())
    }
}

/// `update_status` sets unconditionally, the terminal-status guards live in the use cases.
pub struct FakePipelines {
    pipelines: Mutex<Vec<Pipeline>>,
    variables: Mutex<HashMap<Uuid, BTreeMap<String, String>>>,
    trusted: Mutex<Vec<Uuid>>,
}

impl FakePipelines {
    pub fn new(pipelines: Vec<Pipeline>) -> Self {
        Self {
            pipelines: Mutex::new(pipelines),
            variables: Mutex::default(),
            trusted: Mutex::default(),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, id: Uuid) -> Option<Pipeline> {
        find_in(&self.pipelines, |p| p.id == id)
    }

    pub fn snapshot(&self) -> Vec<Pipeline> {
        self.pipelines.lock().unwrap().clone()
    }

    pub fn insert(&self, pipeline: Pipeline) {
        self.pipelines.lock().unwrap().push(pipeline);
    }
}

impl Default for FakePipelines {
    fn default() -> Self {
        Self::empty()
    }
}

#[async_trait]
impl PipelineStorePort for FakePipelines {
    async fn trust(&self, id: Uuid) -> Result<(), DomainError> {
        self.trusted.lock().unwrap().push(id);
        Ok(())
    }

    async fn is_trusted(&self, id: Uuid) -> Result<bool, DomainError> {
        Ok(self.trusted.lock().unwrap().contains(&id))
    }

    async fn create(&self, new_pipeline: NewPipeline) -> Result<Pipeline, DomainError> {
        let pipeline = Pipeline {
            workflow: new_pipeline.workflow.clone(),
            id: Uuid::new_v4(),
            repository_id: new_pipeline.repository_id,
            commit_sha: new_pipeline.commit_sha,
            execution_engine: new_pipeline.execution_engine,
            status: PipelineStatus::Pending,
            triggered_by: new_pipeline.triggered_by,
            created_at: Utc::now(),
            finished_at: None,
            error: None,
            merge_request: new_pipeline.merge_request,
            git_ref: new_pipeline.git_ref,
            rerun_of: new_pipeline.rerun_of,
            source: new_pipeline.source,
        };
        self.variables
            .lock()
            .unwrap()
            .insert(pipeline.id, new_pipeline.variables);
        self.pipelines.lock().unwrap().push(pipeline.clone());
        Ok(pipeline)
    }

    async fn create_failed(
        &self,
        new_pipeline: NewPipeline,
        error: &str,
    ) -> Result<Pipeline, DomainError> {
        let mut pipeline = self.create(new_pipeline).await?;
        pipeline.status = PipelineStatus::Failed;
        pipeline.finished_at = Some(Utc::now());
        pipeline.error = Some(error.to_string());
        update_in(
            &self.pipelines,
            |p| p.id == pipeline.id,
            |stored| {
                *stored = pipeline.clone();
            },
        );
        Ok(pipeline)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Pipeline>, DomainError> {
        Ok(find_in(&self.pipelines, |p| p.id == id))
    }

    async fn list_for_repository(
        &self,
        repository_id: Uuid,
        _page: ferrisgit_domain::text_limits::Page,
    ) -> Result<Vec<Pipeline>, DomainError> {
        let mut pipelines: Vec<Pipeline> =
            filter_in(&self.pipelines, |p| p.repository_id == repository_id);
        pipelines.sort_by_key(|p| Reverse(p.created_at));
        Ok(pipelines)
    }

    async fn update_status(&self, id: Uuid, status: PipelineStatus) -> Result<(), DomainError> {
        update_in(
            &self.pipelines,
            |p| p.id == id,
            |pipeline| pipeline.status = status,
        );
        Ok(())
    }

    async fn mark_running(&self, id: Uuid) -> Result<bool, DomainError> {
        let mut pipelines = self.pipelines.lock().unwrap();
        let Some(pipeline) = pipelines
            .iter_mut()
            .find(|p| p.id == id && p.status == PipelineStatus::Pending)
        else {
            return Ok(false);
        };
        pipeline.status = PipelineStatus::Running;
        Ok(true)
    }

    async fn reopen(&self, id: Uuid) -> Result<bool, DomainError> {
        let mut pipelines = self.pipelines.lock().unwrap();
        let Some(pipeline) = pipelines
            .iter_mut()
            .find(|p| p.id == id && !p.status.is_active())
        else {
            return Ok(false);
        };
        pipeline.status = PipelineStatus::Running;
        pipeline.finished_at = None;
        Ok(true)
    }

    async fn variables(&self, id: Uuid) -> Result<BTreeMap<String, String>, DomainError> {
        Ok(self
            .variables
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .unwrap_or_default())
    }

    async fn count_active(&self, repository_id: Uuid) -> Result<i64, DomainError> {
        let active = filter_in(&self.pipelines, |p| {
            p.repository_id == repository_id && p.status.is_active()
        });
        Ok(active.len() as i64)
    }

    async fn count_created_since(&self, since: DateTime<Utc>) -> Result<i64, DomainError> {
        Ok(self
            .pipelines
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.created_at >= since)
            .count() as i64)
    }

    async fn list_for_merge_request(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<Pipeline>, DomainError> {
        // Newest first, the latest created winning a tie: the fake's clock can give two pipelines the same instant.
        let mut pipelines: Vec<Pipeline> = filter_in(&self.pipelines, |p| {
            p.merge_request
                .as_ref()
                .is_some_and(|mr| mr.merge_request_id == merge_request_id)
        });
        pipelines.reverse();
        pipelines.sort_by_key(|p| Reverse(p.created_at));
        Ok(pipelines)
    }

    async fn latest_for_merge_requests(
        &self,
        merge_request_ids: &[Uuid],
    ) -> Result<Vec<Pipeline>, DomainError> {
        let mut latest = Vec::new();
        for id in merge_request_ids {
            if let Some(pipeline) = self.list_for_merge_request(*id).await?.into_iter().next() {
                latest.push(pipeline);
            }
        }
        Ok(latest)
    }
}

/// Records `submit` and `cancel` in separate lists so asserting on one can't be satisfied by a call to the other.
#[derive(Default)]
pub struct FakeExecution {
    submitted: Mutex<Vec<Uuid>>,
    canceled: Mutex<Vec<Uuid>>,
}

impl FakeExecution {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn submitted(&self) -> Vec<Uuid> {
        self.submitted.lock().unwrap().clone()
    }

    pub fn canceled(&self) -> Vec<Uuid> {
        self.canceled.lock().unwrap().clone()
    }
}

#[async_trait]
impl JobExecutionPort for FakeExecution {
    async fn submit(&self, job: &Job) -> Result<(), DomainError> {
        self.submitted.lock().unwrap().push(job.id);
        Ok(())
    }

    async fn cancel(&self, job: &Job) -> Result<(), DomainError> {
        self.canceled.lock().unwrap().push(job.id);
        Ok(())
    }
}

/// The same file at every revision. `changed_paths` answers with what `with_changed_paths` gave, and remembers what it
/// was asked to compare.
pub struct FakeFileReader {
    content: Option<Vec<u8>>,
    changed: Option<Vec<String>>,
    compared: Mutex<Vec<(String, String)>>,
}

impl FakeFileReader {
    pub fn new(content: Option<Vec<u8>>) -> Self {
        Self {
            content,
            changed: None,
            compared: Mutex::new(Vec::new()),
        }
    }

    pub fn none() -> Self {
        Self::new(None)
    }

    pub fn with_changed_paths(mut self, paths: &[&str]) -> Self {
        self.changed = Some(paths.iter().map(|path| path.to_string()).collect());
        self
    }

    pub fn compared(&self) -> Vec<(String, String)> {
        self.compared.lock().unwrap().clone()
    }
}

#[async_trait]
impl PipelineFileReaderPort for FakeFileReader {
    async fn read_file_at_revision(
        &self,
        _repository_disk_path: &str,
        _revision: &str,
        _path: &str,
    ) -> Result<Option<Vec<u8>>, DomainError> {
        Ok(self.content.clone())
    }

    async fn changed_paths(
        &self,
        _repository_disk_path: &str,
        base_revision: &str,
        head_revision: &str,
    ) -> Result<Option<Vec<String>>, DomainError> {
        self.compared
            .lock()
            .unwrap()
            .push((base_revision.to_string(), head_revision.to_string()));
        Ok(self.changed.clone())
    }
}

/// Clone tokens of unfinished jobs, by hash, with the repository each reads. Issued tokens are kept by job.
pub struct FakeJobCloneTokens {
    active: Mutex<Vec<(String, Uuid)>>,
    issued: Mutex<Vec<(Uuid, String)>>,
}

impl FakeJobCloneTokens {
    pub fn new(active: Vec<(String, Uuid)>) -> Self {
        Self {
            active: Mutex::new(active),
            issued: Mutex::new(vec![]),
        }
    }

    pub fn issued(&self) -> Vec<(Uuid, String)> {
        self.issued.lock().unwrap().clone()
    }
}

#[async_trait]
impl ferrisgit_domain::job_containers::JobCloneTokenPort for FakeJobCloneTokens {
    async fn issue(&self, job_id: Uuid, token_hash: &str) -> Result<(), DomainError> {
        self.issued
            .lock()
            .unwrap()
            .push((job_id, token_hash.to_string()));
        Ok(())
    }

    async fn repository_of_unfinished_job(
        &self,
        token_hash: &str,
    ) -> Result<Option<Uuid>, DomainError> {
        Ok(self
            .active
            .lock()
            .unwrap()
            .iter()
            .find(|(hash, _)| hash == token_hash)
            .map(|(_, repository)| *repository))
    }

    /// The job a token was issued for, as the fake doesn't track job statuses.
    async fn unfinished_job(&self, token_hash: &str) -> Result<Option<Uuid>, DomainError> {
        Ok(self
            .issued
            .lock()
            .unwrap()
            .iter()
            .find(|(_, hash)| hash == token_hash)
            .map(|(job, _)| *job))
    }
}

/// Job artifacts kept in memory, like the Postgres store: one per job.
#[derive(Default)]
pub struct FakeJobArtifacts {
    artifacts: Mutex<Vec<ferrisgit_domain::job_artifacts::JobArtifact>>,
}

#[async_trait]
impl ferrisgit_domain::job_artifacts::JobArtifactStorePort for FakeJobArtifacts {
    async fn save(
        &self,
        artifact: &ferrisgit_domain::job_artifacts::JobArtifact,
    ) -> Result<(), DomainError> {
        let mut artifacts = self.artifacts.lock().unwrap();
        artifacts.retain(|kept| kept.job_id != artifact.job_id);
        artifacts.push(artifact.clone());
        Ok(())
    }

    async fn find(
        &self,
        job_id: Uuid,
    ) -> Result<Option<ferrisgit_domain::job_artifacts::JobArtifact>, DomainError> {
        Ok(self
            .artifacts
            .lock()
            .unwrap()
            .iter()
            .find(|artifact| artifact.job_id == job_id)
            .cloned())
    }

    async fn list_for_jobs(
        &self,
        job_ids: &[Uuid],
    ) -> Result<Vec<ferrisgit_domain::job_artifacts::JobArtifact>, DomainError> {
        Ok(self
            .artifacts
            .lock()
            .unwrap()
            .iter()
            .filter(|artifact| job_ids.contains(&artifact.job_id))
            .cloned()
            .collect())
    }

    async fn take_expired(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        limit: i64,
    ) -> Result<Vec<ferrisgit_domain::job_artifacts::JobArtifact>, DomainError> {
        let mut artifacts = self.artifacts.lock().unwrap();
        let (expired, kept): (Vec<_>, Vec<_>) = artifacts
            .drain(..)
            .partition(|artifact| artifact.expires_at <= now);
        let limit = usize::try_from(limit).unwrap_or(0);
        let (taken, left) = expired.split_at(expired.len().min(limit));
        artifacts.extend(kept);
        artifacts.extend(left.iter().cloned());
        Ok(taken.to_vec())
    }
}

#[derive(Default)]
pub struct FakeJobReports {
    reports: Mutex<Vec<ferrisgit_domain::job_reports::JobReport>>,
}

#[async_trait]
impl ferrisgit_domain::job_reports::JobReportStorePort for FakeJobReports {
    async fn save(
        &self,
        report: &ferrisgit_domain::job_reports::JobReport,
    ) -> Result<ferrisgit_domain::job_reports::SavedReport, DomainError> {
        let mut reports = self.reports.lock().unwrap();
        let earlier = reports.iter().position(|kept| {
            kept.job_id == report.job_id && kept.format == report.format && kept.name == report.name
        });
        let mut kept = report.clone();
        let replaced_disk_path = earlier.map(|index| {
            let earlier = reports.remove(index);
            kept.id = earlier.id;
            earlier.disk_path
        });
        reports.push(kept.clone());
        Ok(ferrisgit_domain::job_reports::SavedReport {
            report: kept,
            replaced_disk_path,
        })
    }

    async fn find(
        &self,
        id: Uuid,
    ) -> Result<Option<ferrisgit_domain::job_reports::JobReport>, DomainError> {
        Ok(self
            .reports
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.id == id)
            .cloned())
    }

    async fn list_for_pipeline(
        &self,
        pipeline_id: Uuid,
    ) -> Result<Vec<ferrisgit_domain::job_reports::JobReport>, DomainError> {
        Ok(self
            .reports
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.pipeline_id == pipeline_id)
            .cloned()
            .collect())
    }

    async fn count_for_job(&self, job_id: Uuid) -> Result<usize, DomainError> {
        Ok(self
            .reports
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.job_id == job_id)
            .count())
    }
}

/// Job tokens by hash, each naming its job; `finished` jobs' tokens no longer count.
#[derive(Default)]
pub struct FakeJobTokens {
    pub tokens: Mutex<Vec<(Uuid, String)>>,
}

#[async_trait]
impl ferrisgit_domain::job_reports::JobTokenPort for FakeJobTokens {
    async fn issue(&self, job_id: Uuid, token_hash: &str) -> Result<(), DomainError> {
        let mut tokens = self.tokens.lock().unwrap();
        tokens.retain(|(job, _)| *job != job_id);
        tokens.push((job_id, token_hash.to_string()));
        Ok(())
    }

    async fn unfinished_job(&self, token_hash: &str) -> Result<Option<Uuid>, DomainError> {
        Ok(self
            .tokens
            .lock()
            .unwrap()
            .iter()
            .find(|(_, hash)| hash == token_hash)
            .map(|(job, _)| *job))
    }
}

/// Keeps the commits whose findings were recorded, with how many analyses each had.
#[derive(Default)]
pub struct FakeFindings {
    pub recorded: Mutex<Vec<(ferrisgit_domain::finding::ScannedCommit, usize)>>,
}

#[async_trait]
impl ferrisgit_domain::finding::FindingStorePort for FakeFindings {
    async fn record(
        &self,
        commit: &ferrisgit_domain::finding::ScannedCommit,
        analyses: &[ferrisgit_domain::finding::Analysis],
        _now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let recorded = (commit.clone(), analyses.len());
        self.recorded.lock().unwrap().push(recorded);
        Ok(())
    }
    async fn list_for_pipeline(
        &self,
        _pipeline_id: Uuid,
    ) -> Result<Vec<ferrisgit_domain::finding::Scan>, DomainError> {
        unimplemented!()
    }
    async fn list_for_merge_request(
        &self,
        _merge_request_id: Uuid,
    ) -> Result<
        Vec<(
            ferrisgit_domain::finding::Scan,
            Vec<ferrisgit_domain::finding::Finding>,
        )>,
        DomainError,
    > {
        unimplemented!()
    }
    async fn baselines(
        &self,
        _repository_id: Uuid,
        _branch: &str,
    ) -> Result<Vec<ferrisgit_domain::finding::Baseline>, DomainError> {
        unimplemented!()
    }
    async fn list_for_branch(
        &self,
        _repository_id: Uuid,
        _branch: &str,
        _filter: &ferrisgit_domain::finding::FindingFilter,
        _page: ferrisgit_domain::text_limits::Page,
    ) -> Result<Vec<ferrisgit_domain::finding::BranchFinding>, DomainError> {
        unimplemented!()
    }
    async fn sweep(&self, _now: DateTime<Utc>) -> Result<u64, DomainError> {
        unimplemented!()
    }
}
