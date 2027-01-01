use std::collections::HashMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::Serialize;
use uuid::Uuid;

use crate::error::DomainError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Pending,
    Running,
    Success,
    Failed,
    Canceled,
    /// Never started because a job it depends on, through `needs` or a stage barrier, didn't succeed.
    Skipped,
    /// A job with `rules: { manual: true }`, waiting for someone to start it. It doesn't hold the pipeline back.
    Manual,
}

impl JobStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            JobStatus::Success | JobStatus::Failed | JobStatus::Canceled | JobStatus::Skipped
        )
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            JobStatus::Pending => "pending",
            JobStatus::Running => "running",
            JobStatus::Success => "success",
            JobStatus::Failed => "failed",
            JobStatus::Canceled => "canceled",
            JobStatus::Skipped => "skipped",
            JobStatus::Manual => "manual",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "pending" => Ok(JobStatus::Pending),
            "running" => Ok(JobStatus::Running),
            "success" => Ok(JobStatus::Success),
            "failed" => Ok(JobStatus::Failed),
            "canceled" => Ok(JobStatus::Canceled),
            "skipped" => Ok(JobStatus::Skipped),
            "manual" => Ok(JobStatus::Manual),
            other => Err(DomainError::Validation(format!(
                "unknown job status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Job {
    pub id: Uuid,
    pub pipeline_id: Uuid,
    pub stage: String,
    pub name: String,
    /// `None` for a job that runs directly on the machine of a host runner.
    pub image: Option<String>,
    pub script: Vec<String>,
    pub variables: std::collections::BTreeMap<String, String>,
    pub needs: Vec<String>,
    pub tags: Vec<String>,
    pub cache: Vec<String>,
    /// The files it keeps once it ends, from its file's `artifacts`.
    pub artifacts: Option<crate::job_artifacts::JobArtifactsSpec>,
    pub status: JobStatus,
    pub runner_id: Option<Uuid>,
    pub logs: String,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    /// Declared with `rules: { manual: true }`: it waits in `Manual` until someone starts it, and stays manual once it has.
    pub manual: bool,
    /// Who started a manual job. `None` for every other job, and once that account is deleted.
    pub started_by: Option<Uuid>,
    /// For a job a call to another workflow brought: the only CI variables of the repository it receives, and none of
    /// those its pipeline was started with. `None` for every other job.
    pub secrets: Option<Vec<String>>,
}

/// A manual job someone can start now, with where it waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingJob {
    pub id: Uuid,
    pub name: String,
    pub pipeline_id: Uuid,
    pub repository_id: Uuid,
    /// The branch or the tag of the pipeline.
    pub ref_name: String,
    pub pipeline_finished_at: DateTime<Utc>,
}

pub struct NewJob {
    pub pipeline_id: Uuid,
    pub stage: String,
    pub name: String,
    pub image: Option<String>,
    pub script: Vec<String>,
    pub variables: std::collections::BTreeMap<String, String>,
    pub needs: Vec<String>,
    pub tags: Vec<String>,
    pub cache: Vec<String>,
    pub artifacts: Option<crate::job_artifacts::JobArtifactsSpec>,
    pub manual: bool,
    /// A manual job created with someone already starting it, as when a failed one is run again: it is `Pending` rather
    /// than `Manual`.
    pub started_by: Option<Uuid>,
    pub secrets: Option<Vec<String>>,
}

/// The one place that decides which jobs may start, for every engine: `claim_next` (runners poll) and `list_runnable`
/// (the server pushes, as with Kubernetes) both use it. `jobs` come in creation order, which is stage order.
///
/// A pending job is released once all its `needs` succeeded or, without `needs`, once every job of the earlier stages
/// succeeded, manual jobs aside. A job in the first stage with no `needs` starts right away.
pub fn runnable_jobs(jobs: &[Job]) -> Vec<&Job> {
    jobs.iter()
        .zip(dependencies(jobs))
        .filter(|(job, _)| job.status == JobStatus::Pending)
        .filter(|(_, deps)| {
            deps.as_ref().is_some_and(|deps| {
                deps.iter()
                    .all(|&dep| jobs[dep].status == JobStatus::Success)
            })
        })
        .map(|(job, _)| job)
        .collect()
}

/// Pending and manual jobs that can never start because something they wait on failed, was canceled or skipped,
/// transitively. The caller marks them `Skipped` so the pipeline can finish.
pub fn unreachable_jobs(jobs: &[Job]) -> Vec<&Job> {
    let mut dead: std::collections::HashSet<Uuid> = jobs
        .iter()
        .filter(|job| {
            matches!(
                job.status,
                JobStatus::Failed | JobStatus::Canceled | JobStatus::Skipped
            )
        })
        .map(|job| job.id)
        .collect();
    let mut unreachable = Vec::new();
    let dependencies = dependencies(jobs);
    loop {
        let mut progressed = false;
        for (job, deps) in jobs
            .iter()
            .zip(&dependencies)
            .filter(|(j, _)| matches!(j.status, JobStatus::Pending | JobStatus::Manual))
        {
            if dead.contains(&job.id) {
                continue;
            }
            let is_dead = match deps {
                Some(deps) => deps.iter().any(|&dep| dead.contains(&jobs[dep].id)),
                None => true,
            };
            if is_dead {
                dead.insert(job.id);
                unreachable.push(job);
                progressed = true;
            }
        }
        if !progressed {
            return unreachable;
        }
    }
}

/// What running the failed job `failed` again takes, in its finished pipeline: that job, and the jobs that never started
/// because of it. A job that also waits on another one that failed still can't start, and isn't part of it.
pub fn jobs_to_run_again(jobs: &[Job], failed: Uuid) -> std::collections::HashSet<Uuid> {
    let mut retried = jobs.to_vec();
    for job in &mut retried {
        if job.id == failed || job.status == JobStatus::Skipped {
            job.status = JobStatus::Pending;
        }
    }
    let stuck: std::collections::HashSet<Uuid> = unreachable_jobs(&retried)
        .iter()
        .map(|job| job.id)
        .collect();
    retried
        .iter()
        .filter(|job| job.status == JobStatus::Pending && !stuck.contains(&job.id))
        .map(|job| job.id)
        .collect()
}

/// Pending jobs that can only start once a manual job has been started and has succeeded, because they `needs` it,
/// directly or through other jobs.
pub fn waiting_on_manual(jobs: &[Job]) -> std::collections::HashSet<Uuid> {
    let mut blocked: std::collections::HashSet<Uuid> = jobs
        .iter()
        .filter(|job| job.status == JobStatus::Manual)
        .map(|job| job.id)
        .collect();
    let mut waiting = std::collections::HashSet::new();
    let dependencies = dependencies(jobs);
    loop {
        let mut progressed = false;
        for (job, deps) in jobs
            .iter()
            .zip(&dependencies)
            .filter(|(j, _)| j.status == JobStatus::Pending)
        {
            if blocked.contains(&job.id) {
                continue;
            }
            if deps
                .as_ref()
                .is_some_and(|deps| deps.iter().any(|&dep| blocked.contains(&jobs[dep].id)))
            {
                blocked.insert(job.id);
                waiting.insert(job.id);
                progressed = true;
            }
        }
        if !progressed {
            return waiting;
        }
    }
}

/// Everyone who started by hand `job_id` or a job it runs after, directly or not: what those left behind, a cache or an
/// artifact, is part of what `job_id` runs on.
pub fn started_by_before(jobs: &[Job], job_id: Uuid) -> Vec<Uuid> {
    let dependencies = dependencies(jobs);
    let mut seen = vec![false; jobs.len()];
    let mut next: Vec<usize> = jobs
        .iter()
        .position(|job| job.id == job_id)
        .into_iter()
        .collect();
    let mut people = Vec::new();
    while let Some(position) = next.pop() {
        if std::mem::replace(&mut seen[position], true) {
            continue;
        }
        people.extend(jobs[position].started_by);
        next.extend(dependencies[position].iter().flatten());
    }
    people
}

/// The status of a pipeline whose jobs are `jobs`, once nothing is left to run without someone starting a manual job:
/// every job has finished, waits to be started by hand, or waits on such a job. `None` while something still runs or
/// can start. Failed if any job failed, else canceled if any was canceled, else failed if any was skipped, else success.
///
/// A pipeline whose deployment waits to be started is done with what it checks: a merge that requires it to succeed must
/// not wait for that deployment. Starting a manual job reopens it.
pub fn pipeline_outcome(jobs: &[Job]) -> Option<crate::pipeline::PipelineStatus> {
    use crate::pipeline::PipelineStatus;
    let waiting = waiting_on_manual(jobs);
    let settled = jobs.iter().all(|job| {
        job.status.is_terminal() || job.status == JobStatus::Manual || waiting.contains(&job.id)
    });
    if !settled {
        return None;
    }
    let any = |status: JobStatus| jobs.iter().any(|job| job.status == status);
    Some(if any(JobStatus::Failed) {
        PipelineStatus::Failed
    } else if any(JobStatus::Canceled) {
        PipelineStatus::Canceled
    } else if any(JobStatus::Skipped) {
        PipelineStatus::Failed
    } else {
        PipelineStatus::Success
    })
}

/// The jobs each of `jobs` waits on, by their position. `None` when a `needs` names a job that doesn't exist, so it can
/// never run. A stage waits on the jobs of the earlier ones, except the manual jobs and those that `needs` one, directly
/// or not: only they wait for someone to start it.
///
/// Worked out for the whole pipeline at once: job by job, the time it takes would grow with the cube of their number.
fn dependencies(jobs: &[Job]) -> Vec<Option<Vec<usize>>> {
    let mut by_name = HashMap::new();
    let mut first_of_stage = HashMap::new();
    for (position, job) in jobs.iter().enumerate() {
        by_name.entry(job.name.as_str()).or_insert(position);
        first_of_stage.entry(job.stage.as_str()).or_insert(position);
    }
    let needs: Vec<Option<Vec<usize>>> = jobs
        .iter()
        .map(|job| {
            job.needs
                .iter()
                .map(|need| by_name.get(need.as_str()).copied())
                .collect()
        })
        .collect();
    let behind = behind_manual_jobs(jobs, &by_name);
    jobs.iter()
        .zip(needs)
        .map(|(job, needs)| {
            if !job.needs.is_empty() {
                return needs;
            }
            let earlier = 0..first_of_stage[job.stage.as_str()];
            Some(earlier.filter(|&position| !behind[position]).collect())
        })
        .collect()
}

/// Whether each job is a manual one, or `needs` one of them, directly or through other jobs.
fn behind_manual_jobs(jobs: &[Job], by_name: &HashMap<&str, usize>) -> Vec<bool> {
    let mut needed_by: Vec<Vec<usize>> = vec![Vec::new(); jobs.len()];
    for (position, job) in jobs.iter().enumerate() {
        for need in job.needs.iter().filter_map(|n| by_name.get(n.as_str())) {
            needed_by[*need].push(position);
        }
    }
    let mut behind = vec![false; jobs.len()];
    let mut to_visit: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].manual).collect();
    while let Some(position) = to_visit.pop() {
        if !std::mem::replace(&mut behind[position], true) {
            to_visit.extend(&needed_by[position]);
        }
    }
    behind
}

/// What the log of a job keeps at most. A line then says that it was cut.
pub const MAX_LOG_BYTES: usize = 4 * 1024 * 1024;

#[async_trait]
pub trait JobStorePort: Send + Sync {
    async fn create(&self, new_job: NewJob) -> Result<Job, DomainError>;
    /// Copies a finished job into another pipeline with its result, its dates and its log, so that a re-run keeps what it
    /// doesn't run again. `NotFound` for a job that isn't finished.
    async fn copy_finished(&self, id: Uuid, pipeline_id: Uuid) -> Result<Job, DomainError>;
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Job>, DomainError>;
    /// The job with an empty log, for what comes with each piece of it.
    async fn find_without_logs(&self, id: Uuid) -> Result<Option<Job>, DomainError> {
        self.find_by_id(id).await
    }
    /// Logs come back empty: `logs_of_pipeline` has them.
    async fn list_for_pipeline(&self, pipeline_id: Uuid) -> Result<Vec<Job>, DomainError>;
    /// The log of each job. When they are too large together, only the end of the longest ones.
    async fn logs_of_pipeline(
        &self,
        pipeline_id: Uuid,
    ) -> Result<HashMap<Uuid, String>, DomainError> {
        let jobs = self.list_for_pipeline(pipeline_id).await?;
        Ok(jobs.into_iter().map(|job| (job.id, job.logs)).collect())
    }
    /// Picks a pending job whose tags are empty or a subset of the runner's and that `runnable_jobs` releases, and marks it
    /// running. Only a job that the engine of its pipeline gives to runners, of a repository the runner's scope covers, and
    /// only when no closer runner (see `RunnerAudience::distance`) is ready to take it.
    async fn claim_next(
        &self,
        runner_id: Uuid,
        runner_tags: &[String],
    ) -> Result<Option<Job>, DomainError>;
    /// Past `MAX_LOG_BYTES`, nothing more is kept.
    async fn append_logs(&self, id: Uuid, chunk: &str) -> Result<(), DomainError>;
    /// Adds what the log doesn't have yet of `chunk`, which starts at the byte `position` of it. Nothing when the log
    /// stops before that. `chunk` holds no NUL: they are not kept, and would shift what follows.
    async fn append_logs_at(
        &self,
        id: Uuid,
        position: usize,
        chunk: &str,
    ) -> Result<(), DomainError>;
    /// The same limit as `append_logs`.
    async fn replace_logs(&self, id: Uuid, logs: &str) -> Result<(), DomainError>;
    /// Moves a job to `status` unless it is already terminal, in which case it returns `false` (also for a missing job).
    /// That keeps a cancellation final: a late runner report can't bring the job back.
    async fn update_status(&self, id: Uuid, status: JobStatus) -> Result<bool, DomainError>;
    /// Moves a `Manual` job to `Pending` for `user_id`, and only from `Manual`, so that two clicks start it once. `false`
    /// when it isn't waiting to be started (any more).
    async fn start_manual(&self, id: Uuid, user_id: Uuid) -> Result<bool, DomainError>;
    /// Puts the runner's `running` jobs back to `pending` when it is revoked. `jobs.runner_id` is `ON DELETE SET NULL` and
    /// `claim_next` only picks `pending`, so they'd be stranded otherwise. Returns how many were released.
    async fn release_jobs_claimed_by(&self, runner_id: Uuid) -> Result<u64, DomainError>;
    /// The jobs the instance's runners are running, to enforce `max_concurrent_jobs`. Those on Kubernetes, or on the runner
    /// of a group, a repository or a user, don't count.
    async fn count_running(&self) -> Result<i64, DomainError>;
    /// The pipeline's jobs that `runnable_jobs` releases, without claiming them. Lets an engine with no polling, like
    /// Kubernetes, move forward. Logs come back empty.
    async fn list_runnable(&self, pipeline_id: Uuid) -> Result<Vec<Job>, DomainError>;
    /// The manual jobs still to start in the last pipeline of each branch and tag, when it succeeded after `since`, most
    /// recent first. Those of merge requests don't count.
    async fn list_waiting_manual(
        &self,
        repository_ids: &[Uuid],
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<WaitingJob>, DomainError>;
}

/// Log retention. Kept apart from `JobStorePort` because only a background sweep and the pipeline detail page need it.
#[async_trait]
pub trait JobLogRetentionPort: Send + Sync {
    /// Empties the logs of at most `limit` terminal jobs finished before `cutoff` and records when. Returns how many were
    /// purged; fewer than `limit` means nothing eligible is left.
    async fn purge_logs_finished_before(
        &self,
        cutoff: DateTime<Utc>,
        limit: i64,
    ) -> Result<u64, DomainError>;
    /// When each purged job of the pipeline had its logs purged.
    async fn logs_purged_at(
        &self,
        pipeline_id: Uuid,
    ) -> Result<std::collections::HashMap<Uuid, DateTime<Utc>>, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_through_its_string_form() {
        assert_eq!(JobStatus::parse("failed").unwrap(), JobStatus::Failed);
        assert_eq!(JobStatus::Canceled.as_str(), "canceled");
    }

    #[test]
    fn parsing_an_unknown_status_is_a_validation_error() {
        assert!(matches!(
            JobStatus::parse("bogus"),
            Err(DomainError::Validation(_))
        ));
    }

    #[test]
    fn skipped_round_trips_and_is_terminal() {
        assert_eq!(JobStatus::parse("skipped").unwrap(), JobStatus::Skipped);
        assert_eq!(JobStatus::Skipped.as_str(), "skipped");
        assert!(JobStatus::Skipped.is_terminal());
        assert!(!JobStatus::Pending.is_terminal());
        assert!(!JobStatus::Running.is_terminal());
    }

    fn job(stage: &str, name: &str, needs: &[&str], status: JobStatus) -> Job {
        Job {
            secrets: None,
            id: Uuid::new_v4(),
            pipeline_id: Uuid::nil(),
            stage: stage.to_string(),
            name: name.to_string(),
            image: Some("alpine".to_string()),
            script: vec![],
            variables: Default::default(),
            needs: needs.iter().map(|n| n.to_string()).collect(),
            tags: vec![],
            cache: vec![],
            artifacts: None,
            status,
            runner_id: None,
            logs: String::new(),
            created_at: Utc::now(),
            started_at: None,
            finished_at: None,
            manual: false,
            started_by: None,
        }
    }

    fn manual(stage: &str, name: &str, needs: &[&str], status: JobStatus) -> Job {
        Job {
            manual: true,
            ..job(stage, name, needs, status)
        }
    }

    fn names(jobs: Vec<&Job>) -> Vec<&str> {
        jobs.into_iter().map(|j| j.name.as_str()).collect()
    }

    use crate::pipeline::PipelineStatus;
    use JobStatus::{Failed, Manual, Pending, Running, Skipped, Success};

    #[test]
    fn manual_round_trips_and_is_not_terminal() {
        assert_eq!(JobStatus::parse("manual").unwrap(), Manual);
        assert_eq!(Manual.as_str(), "manual");
        assert!(!Manual.is_terminal());
    }

    #[test]
    fn a_manual_job_waits_and_holds_back_only_what_needs_it() {
        let jobs = [
            job("build", "compile", &[], Success),
            manual("deploy", "release", &[], Manual),
            job("deploy", "announce", &["release"], Pending),
            job("report", "summary", &[], Pending),
        ];
        assert_eq!(
            names(runnable_jobs(&jobs)),
            ["summary"],
            "the report stage doesn't wait for the release"
        );
        assert_eq!(waiting_on_manual(&jobs), [jobs[2].id].into());
        assert!(unreachable_jobs(&jobs).is_empty());
    }

    #[test]
    fn a_pipeline_is_done_once_only_manual_jobs_and_what_needs_them_are_left() {
        let mut jobs = [
            job("build", "compile", &[], Running),
            manual("deploy", "release", &[], Manual),
            job("deploy", "announce", &["release"], Pending),
        ];
        assert_eq!(pipeline_outcome(&jobs), None, "compile is still running");
        jobs[0].status = Success;
        assert_eq!(pipeline_outcome(&jobs), Some(PipelineStatus::Success));
        jobs[0].status = Failed;
        assert_eq!(pipeline_outcome(&jobs), Some(PipelineStatus::Failed));
    }

    #[test]
    fn a_started_manual_job_holds_the_pipeline_until_it_finishes() {
        let mut jobs = [
            job("build", "compile", &[], Success),
            manual("deploy", "release", &[], Pending),
            job("deploy", "announce", &["release"], Pending),
        ];
        assert_eq!(names(runnable_jobs(&jobs)), ["release"]);
        assert_eq!(pipeline_outcome(&jobs), None);
        jobs[1].status = Failed;
        assert_eq!(names(unreachable_jobs(&jobs)), ["announce"]);
        jobs[2].status = Skipped;
        assert_eq!(pipeline_outcome(&jobs), Some(PipelineStatus::Failed));
    }

    #[test]
    fn a_manual_job_whose_dependency_failed_can_never_start() {
        let jobs = [
            job("build", "compile", &[], Failed),
            manual("deploy", "release", &[], Manual),
        ];
        assert_eq!(names(unreachable_jobs(&jobs)), ["release"]);
    }

    #[test]
    fn a_pipeline_of_manual_jobs_alone_is_done_from_the_start() {
        let jobs = [manual("deploy", "release", &[], Manual)];
        assert_eq!(pipeline_outcome(&jobs), Some(PipelineStatus::Success));
    }

    #[test]
    fn the_first_stage_is_released_at_once_and_later_stages_wait() {
        let jobs = [
            job("build", "a", &[], Pending),
            job("build", "b", &[], Pending),
            job("test", "c", &[], Pending),
        ];
        assert_eq!(names(runnable_jobs(&jobs)), ["a", "b"]);
    }

    #[test]
    fn a_stage_is_a_barrier_for_every_job_of_every_earlier_stage() {
        let mut jobs = [
            job("build", "a", &[], Success),
            job("build", "b", &[], Running),
            job("test", "c", &[], Pending),
            job("deploy", "d", &[], Pending),
        ];
        assert!(runnable_jobs(&jobs).is_empty(), "b is still running");

        jobs[1].status = Success;
        assert_eq!(names(runnable_jobs(&jobs)), ["c"]);

        jobs[2].status = Success;
        assert_eq!(names(runnable_jobs(&jobs)), ["d"]);
    }

    #[test]
    fn needs_replace_the_barrier_for_the_job_that_declares_them() {
        let jobs = [
            job("build", "fast", &[], Success),
            job("build", "slow", &[], Running),
            job("test", "early", &["fast"], Pending),
            job("test", "late", &[], Pending),
        ];
        assert_eq!(names(runnable_jobs(&jobs)), ["early"]);
    }

    #[test]
    fn a_job_with_needs_waits_for_all_of_them_even_within_its_stage() {
        let mut jobs = [
            job("build", "a", &[], Success),
            job("build", "b", &["a", "c"], Pending),
            job("build", "c", &[], Running),
        ];
        assert!(runnable_jobs(&jobs).is_empty());
        jobs[2].status = Success;
        assert_eq!(names(runnable_jobs(&jobs)), ["b"]);
    }

    #[test]
    fn jobs_that_are_not_pending_are_never_released() {
        let jobs = [
            job("build", "a", &[], Running),
            job("build", "b", &[], Success),
        ];
        assert!(runnable_jobs(&jobs).is_empty());
    }

    #[test]
    fn a_failure_makes_its_needs_dependents_and_the_following_stages_unreachable() {
        let jobs = [
            job("build", "compile", &[], Failed),
            job("build", "lint", &[], Success),
            job("test", "unit", &["compile"], Pending),
            job("test", "docs", &[], Pending),
            job("deploy", "ship", &["docs"], Pending),
            job("deploy", "notify", &[], Pending),
        ];
        // `docs` waits on the build barrier, `ship` on `docs` (transitively), `notify` on the test barrier.
        assert_eq!(
            names(unreachable_jobs(&jobs)),
            ["unit", "docs", "ship", "notify"]
        );
    }

    #[test]
    fn a_job_with_needs_survives_a_failure_it_does_not_depend_on() {
        let jobs = [
            job("build", "ok", &[], Success),
            job("build", "broken", &[], Failed),
            job("test", "independent", &["ok"], Pending),
            job("test", "barrier", &[], Pending),
        ];
        assert_eq!(names(unreachable_jobs(&jobs)), ["barrier"]);
        assert_eq!(names(runnable_jobs(&jobs)), ["independent"]);
    }

    #[test]
    fn skipped_and_canceled_jobs_block_their_dependents_like_a_failure() {
        let jobs = [
            job("build", "a", &[], Skipped),
            job("test", "b", &[], Pending),
        ];
        assert_eq!(names(unreachable_jobs(&jobs)), ["b"]);
        let jobs = [
            job("build", "a", &[], JobStatus::Canceled),
            job("test", "b", &["a"], Pending),
        ];
        assert_eq!(names(unreachable_jobs(&jobs)), ["b"]);
    }

    #[test]
    fn a_running_job_does_not_make_anything_unreachable() {
        let jobs = [
            job("build", "a", &[], Running),
            job("test", "b", &[], Pending),
        ];
        assert!(unreachable_jobs(&jobs).is_empty());
    }

    #[test]
    fn a_need_naming_no_job_is_never_released_and_unreachable() {
        let jobs = [job("build", "a", &["ghost"], Pending)];
        assert!(runnable_jobs(&jobs).is_empty());
        assert_eq!(names(unreachable_jobs(&jobs)), ["a"]);
    }

    #[test]
    fn running_a_failed_job_again_takes_the_jobs_that_never_started_because_of_it() {
        let jobs = [
            job("build", "compile", &[], Failed),
            job("build", "lint", &[], Success),
            job("test", "unit", &["compile"], Skipped),
            job("test", "docs", &["lint"], Success),
            job("deploy", "ship", &[], Skipped),
        ];
        let again = jobs_to_run_again(&jobs, jobs[0].id);
        let names: Vec<_> = jobs
            .iter()
            .filter(|job| again.contains(&job.id))
            .map(|job| job.name.as_str())
            .collect();
        assert_eq!(names, ["compile", "unit", "ship"]);
    }

    #[test]
    fn a_job_that_waits_on_another_failed_one_stays_skipped() {
        let jobs = [
            job("build", "a", &[], Failed),
            job("build", "b", &[], Failed),
            job("test", "of-a", &["a"], Skipped),
            job("test", "of-both", &["a", "b"], Skipped),
            job("deploy", "ship", &[], Skipped),
        ];
        let again = jobs_to_run_again(&jobs, jobs[0].id);
        assert_eq!(again, [jobs[0].id, jobs[2].id].into());
    }

    #[test]
    fn the_jobs_of_the_largest_pipeline_are_sorted_out_quickly() {
        let jobs: Vec<Job> = (0..crate::pipeline_definition::MAX_JOBS)
            .map(|i| job(&format!("s{}", i / 5), &format!("j{i}"), &[], Pending))
            .collect();

        assert_eq!(names(runnable_jobs(&jobs)), ["j0", "j1", "j2", "j3", "j4"]);
        assert!(unreachable_jobs(&jobs).is_empty());
    }

    #[test]
    fn who_started_what_a_job_runs_after_is_found_through_the_jobs_in_between() {
        let (alice, bob, carol) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let started = |name: &str, needs: &[&str], by| Job {
            started_by: Some(by),
            ..manual("deploy", name, needs, JobStatus::Success)
        };
        let jobs = [
            job("build", "build", &[], JobStatus::Success),
            started("prepare", &["build"], bob),
            started("unrelated", &["build"], carol),
            job("deploy", "check", &["prepare"], JobStatus::Success),
            started("deploy", &["check"], alice),
        ];
        let people = |at: usize| started_by_before(&jobs, jobs[at].id);
        assert_eq!(people(4), [alice, bob]);
        assert!(people(0).is_empty());
    }
}
