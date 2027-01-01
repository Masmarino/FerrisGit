use crate::error::infra;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{
    Job, JobStatus, JobStorePort, MAX_LOG_BYTES, NewJob, WaitingJob, runnable_jobs,
};
use ferrisgit_domain::job_artifacts::{ArtifactsWhen, JobArtifactsSpec};
use ferrisgit_domain::runner::{RunnerAudience, RunnerExecutor, RunnerScope};
use ferrisgit_domain::settings::ExecutionEngine;
use sqlx::{PgConnection, PgPool};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

use super::runner_repository::{runner_audiences, scope_from};

/// A runner that called the server this recently, and has no job, is about to ask for one: runners poll every 5 seconds
/// by default. A runner further from a repository leaves it the job.
const READY_RUNNER_SECONDS: f64 = 30.0;

pub struct PostgresJobStore {
    pool: PgPool,
}

impl PostgresJobStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    pipeline_id: Uuid,
    stage: String,
    name: String,
    image: Option<String>,
    script: serde_json::Value,
    variables: serde_json::Value,
    needs: Vec<String>,
    tags: Vec<String>,
    cache: Vec<String>,
    status: String,
    runner_id: Option<Uuid>,
    logs: String,
    created_at: chrono::DateTime<chrono::Utc>,
    started_at: Option<chrono::DateTime<chrono::Utc>>,
    finished_at: Option<chrono::DateTime<chrono::Utc>>,
    manual: bool,
    started_by: Option<Uuid>,
    secrets: Option<Vec<String>>,
    artifact_paths: Vec<String>,
    artifact_when: Option<String>,
    artifact_expire_seconds: Option<i64>,
}

const LOG_END_LEFT_OUT: &str = "\n[This log has reached 4 MiB: what comes next is not kept.]\n";
const LOG_START_LEFT_OUT: &str =
    "[The logs of this pipeline are too large to be sent whole: this is the end of this one.]\n";
/// The logs of a pipeline sent together.
/// How many pipelines a runner's claim looks into at a time, oldest first.
const PIPELINES_PER_CLAIM_READ: usize = 20;
const MAX_PIPELINE_LOG_BYTES: i64 = 32 * 1024 * 1024;

/// Everything but `logs`, which can be large.
/// The whole log of a job: what it held once finished, and the pieces it wrote as it ran.
macro_rules! whole_log {
    () => {
        "logs || COALESCE((SELECT string_agg(content, '' ORDER BY job_log_pieces.id) FROM job_log_pieces WHERE job_id = jobs.id), '')"
    };
}

/// A piece is added to the last one until that size, so that a job writing one line at a time doesn't leave a row for each.
const LOG_PIECE_BYTES: i32 = 8 * 1024;

macro_rules! select_without_logs {
    ($tail:literal) => {
        concat!(
            "SELECT id, pipeline_id, stage, name, image, script, variables, needs, tags, cache, status, runner_id, ''::text AS logs, created_at, started_at, finished_at, manual, started_by, secrets, artifact_paths, artifact_when, artifact_expire_seconds FROM jobs ",
            $tail
        )
    };
}

impl PostgresJobStore {
    /// Every job of the given pipelines in creation (= stage) order, which is what `runnable_jobs` expects.
    async fn pipelines_jobs(&self, pipeline_ids: &[Uuid]) -> Result<Vec<Job>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(select_without_logs!(
            "WHERE pipeline_id = ANY($1) ORDER BY created_at"
        ))
        .bind(pipeline_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(Job::try_from).collect()
    }
}

impl PostgresJobStore {
    /// What `runnable_jobs` and `Turn::takes` look at in the jobs of the given pipelines, in the same order: no script, no
    /// variables and no log.
    async fn pipelines_jobs_to_sort_out(
        &self,
        pipeline_ids: &[Uuid],
    ) -> Result<Vec<Job>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, pipeline_id, stage, name, image, '[]'::jsonb AS script, '{}'::jsonb AS variables, needs, tags, cache, status, runner_id, ''::text AS logs, created_at, started_at, finished_at, manual, started_by, NULL::text[] AS secrets, artifact_paths, artifact_when, artifact_expire_seconds FROM jobs \
             WHERE pipeline_id = ANY($1) ORDER BY created_at",
        )
        .bind(pipeline_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(Job::try_from).collect()
    }
}

/// Whose turn it is: what a runner asking for a job may take, given its scope and the closer runners ready to work.
struct Turn {
    scope: RunnerScope,
    executor: RunnerExecutor,
    audiences: HashMap<Uuid, RunnerAudience>,
    /// The pipelines that Kubernetes runs too: it has their jobs without tags.
    shared_with_kubernetes: HashSet<Uuid>,
    ready: Vec<ReadyRunner>,
}

struct ReadyRunner {
    scope: RunnerScope,
    executor: RunnerExecutor,
    tags: Vec<String>,
}

/// A runner that hasn't said what it is runs containers, as they all did before they could say.
fn executor_from(column: Option<String>) -> Result<RunnerExecutor, DomainError> {
    column.map_or(Ok(RunnerExecutor::Docker), |value| {
        RunnerExecutor::parse(&value)
    })
}

impl Turn {
    /// Whether the runner's scope covers the pipeline's repository.
    fn serves(&self, pipeline_id: Uuid) -> bool {
        self.audiences
            .get(&pipeline_id)
            .is_some_and(|audience| audience.is_served_by(self.scope))
    }

    fn takes_jobs_without_tags(&self, pipeline_id: Uuid) -> bool {
        !self.shared_with_kubernetes.contains(&pipeline_id)
    }

    /// Whether the runner takes this job, rather than leave it to a closer one or to one that runs jobs where it needs.
    fn takes(&self, pipeline_id: Uuid, image: Option<&str>, tags: &[String]) -> bool {
        if !self.executor.takes(image, tags) {
            return false;
        }
        let Some(audience) = self.audiences.get(&pipeline_id) else {
            return false;
        };
        let Some(mine) = audience.distance(self.scope) else {
            return false;
        };
        !self.ready.iter().any(|closer| {
            audience.distance(closer.scope).is_some_and(|d| d < mine)
                && closer.executor.takes(image, tags)
                && tags.iter().all(|tag| closer.tags.contains(tag))
        })
    }
}

impl PostgresJobStore {
    /// `None` for a runner that doesn't exist (any more).
    async fn turn_of(
        &self,
        runner_id: Uuid,
        pipeline_ids: &[Uuid],
    ) -> Result<Option<Turn>, DomainError> {
        let Some(runner) = sqlx::query!(
            "SELECT group_id, repository_id, user_id, executor FROM runners WHERE id = $1",
            runner_id
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?
        else {
            return Ok(None);
        };
        let pipelines: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
            "SELECT id, repository_id, execution_engine FROM pipelines WHERE id = ANY($1)",
        )
        .bind(pipeline_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        let mut repository_ids: Vec<Uuid> = pipelines
            .iter()
            .map(|(_, repository_id, _)| *repository_id)
            .collect();
        repository_ids.sort();
        repository_ids.dedup();
        let by_repository: HashMap<Uuid, RunnerAudience> =
            runner_audiences(&self.pool, &repository_ids)
                .await?
                .into_iter()
                .map(|audience| (audience.repository_id, audience))
                .collect();
        // The instance's runners come last for every repository, so nobody ever leaves them a job.
        let ready = sqlx::query!(
            "SELECT group_id, repository_id, user_id, executor, tags FROM runners r \
             WHERE r.id <> $1 AND num_nonnulls(r.group_id, r.repository_id, r.user_id) = 1 \
             AND r.last_heartbeat_at > now() - make_interval(secs => $2) \
             AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.runner_id = r.id AND j.status = 'running')",
            runner_id,
            READY_RUNNER_SECONDS
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(Some(Turn {
            scope: scope_from(runner.group_id, runner.repository_id, runner.user_id),
            executor: executor_from(runner.executor)?,
            shared_with_kubernetes: pipelines
                .iter()
                .filter(|(_, _, engine)| engine != ExecutionEngine::DockerRunners.as_str())
                .map(|(id, _, _)| *id)
                .collect(),
            audiences: pipelines
                .into_iter()
                .filter_map(|(id, repository_id, _)| {
                    Some((id, by_repository.get(&repository_id)?.clone()))
                })
                .collect(),
            ready: ready
                .into_iter()
                .map(|r| {
                    Ok(ReadyRunner {
                        scope: scope_from(r.group_id, r.repository_id, r.user_id),
                        executor: executor_from(r.executor)?,
                        tags: r.tags,
                    })
                })
                .collect::<Result<_, DomainError>>()?,
        }))
    }
}

impl TryFrom<Row> for Job {
    type Error = DomainError;

    fn try_from(row: Row) -> Result<Self, DomainError> {
        let script: Vec<String> = serde_json::from_value(row.script).map_err(infra)?;
        let variables: BTreeMap<String, String> =
            serde_json::from_value(row.variables).map_err(infra)?;
        let artifacts = match (row.artifact_when, row.artifact_expire_seconds) {
            (Some(when), Some(expire_in_seconds)) if !row.artifact_paths.is_empty() => {
                Some(JobArtifactsSpec {
                    paths: row.artifact_paths,
                    when: ArtifactsWhen::parse(&when)?,
                    expire_in_seconds,
                })
            }
            _ => None,
        };
        Ok(Job {
            id: row.id,
            pipeline_id: row.pipeline_id,
            stage: row.stage,
            name: row.name,
            image: row.image,
            script,
            variables,
            needs: row.needs,
            tags: row.tags,
            cache: row.cache,
            artifacts,
            status: JobStatus::parse(&row.status)?,
            runner_id: row.runner_id,
            logs: row.logs,
            created_at: row.created_at,
            started_at: row.started_at,
            finished_at: row.finished_at,
            manual: row.manual,
            started_by: row.started_by,
            secrets: row.secrets,
        })
    }
}

/// The size of a job's log, which nobody else writes to until the transaction ends. `None` for a missing job.
async fn lock_log(connection: &mut PgConnection, id: Uuid) -> Result<Option<usize>, DomainError> {
    let written: Option<i32> =
        sqlx::query_scalar("SELECT log_bytes FROM jobs WHERE id = $1 FOR NO KEY UPDATE")
            .bind(id)
            .fetch_optional(connection)
            .await
            .map_err(infra)?;
    Ok(written.and_then(|bytes| usize::try_from(bytes).ok()))
}

async fn add_to_log(
    connection: &mut PgConnection,
    id: Uuid,
    written: usize,
    mut chunk: String,
) -> Result<(), DomainError> {
    let left = MAX_LOG_BYTES.saturating_sub(written);
    if left == 0 {
        return Ok(());
    }
    let mut size = written + chunk.len();
    if chunk.len() > left {
        chunk.truncate(chunk.floor_char_boundary(left));
        chunk.push_str(LOG_END_LEFT_OUT);
        size = MAX_LOG_BYTES;
    }
    let added = sqlx::query(
        "UPDATE job_log_pieces SET content = content || $2 \
         WHERE id = (SELECT MAX(id) FROM job_log_pieces WHERE job_id = $1) AND octet_length(content) < $3",
    )
    .bind(id)
    .bind(&chunk)
    .bind(LOG_PIECE_BYTES)
    .execute(&mut *connection)
    .await
    .map_err(infra)?;
    if added.rows_affected() == 0 {
        sqlx::query("INSERT INTO job_log_pieces (job_id, content) VALUES ($1, $2)")
            .bind(id)
            .bind(&chunk)
            .execute(&mut *connection)
            .await
            .map_err(infra)?;
    }
    sqlx::query("UPDATE jobs SET log_bytes = $2 WHERE id = $1")
        .bind(id)
        .bind(size as i32)
        .execute(&mut *connection)
        .await
        .map_err(infra)?;
    Ok(())
}

#[async_trait]
impl JobStorePort for PostgresJobStore {
    async fn create(&self, new_job: NewJob) -> Result<Job, DomainError> {
        let script = serde_json::to_value(&new_job.script).map_err(infra)?;
        let variables = serde_json::to_value(&new_job.variables).map_err(infra)?;
        let artifact_paths: &[String] = new_job
            .artifacts
            .as_ref()
            .map(|a| a.paths.as_slice())
            .unwrap_or_default();
        let status = if new_job.manual && new_job.started_by.is_none() {
            JobStatus::Manual
        } else {
            JobStatus::Pending
        };
        let row: Row = sqlx::query_as(
            "INSERT INTO jobs (pipeline_id, stage, name, image, script, variables, needs, tags, cache, status, manual, started_by, secrets, artifact_paths, artifact_when, artifact_expire_seconds) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16) RETURNING *",
        )
        .bind(new_job.pipeline_id)
        .bind(new_job.stage)
        .bind(new_job.name)
        .bind(new_job.image)
        .bind(script)
        .bind(variables)
        .bind(&new_job.needs)
        .bind(&new_job.tags)
        .bind(&new_job.cache)
        .bind(status.as_str())
        .bind(new_job.manual)
        .bind(new_job.started_by)
        .bind(new_job.secrets.as_deref())
        .bind(artifact_paths)
        .bind(new_job.artifacts.as_ref().map(|a| a.when.as_str()))
        .bind(new_job.artifacts.as_ref().map(|a| a.expire_in_seconds))
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?;
        Job::try_from(row)
    }

    async fn copy_finished(&self, id: Uuid, pipeline_id: Uuid) -> Result<Job, DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        let row: Row = sqlx::query_as(concat!(
            "INSERT INTO jobs (pipeline_id, stage, name, image, script, variables, needs, tags, cache, status, runner_id, log_bytes, logs, started_at, finished_at, manual, started_by, secrets, artifact_paths, artifact_when, artifact_expire_seconds) \
             SELECT $2, stage, name, image, script, variables, needs, tags, cache, status, runner_id, log_bytes, ",
            whole_log!(),
            ", started_at, finished_at, manual, started_by, secrets, artifact_paths, artifact_when, artifact_expire_seconds \
             FROM jobs WHERE id = $1 AND status IN ('success', 'failed', 'canceled', 'skipped') \
             RETURNING *",
        ))
        .bind(id)
        .bind(pipeline_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(infra)?
        .ok_or_else(|| DomainError::NotFound("job".to_string()))?;
        // Without this, a log that retention emptied would look like one that was never written.
        sqlx::query(
            "INSERT INTO job_log_purges (job_id, purged_at) SELECT $2, purged_at FROM job_log_purges WHERE job_id = $1",
        )
        .bind(id)
        .bind(row.id)
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        tx.commit().await.map_err(infra)?;
        Job::try_from(row)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Job>, DomainError> {
        let row: Option<Row> = sqlx::query_as(concat!(
            "SELECT id, pipeline_id, stage, name, image, script, variables, needs, tags, cache, status, runner_id, ",
            whole_log!(),
            " AS logs, created_at, started_at, finished_at, manual, started_by, secrets, artifact_paths, artifact_when, artifact_expire_seconds FROM jobs WHERE id = $1"
        ))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?;
        row.map(Job::try_from).transpose()
    }

    async fn find_without_logs(&self, id: Uuid) -> Result<Option<Job>, DomainError> {
        let row: Option<Row> = sqlx::query_as(select_without_logs!("WHERE id = $1"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?;
        row.map(Job::try_from).transpose()
    }

    async fn list_for_pipeline(&self, pipeline_id: Uuid) -> Result<Vec<Job>, DomainError> {
        self.pipelines_jobs(&[pipeline_id]).await
    }

    async fn logs_of_pipeline(
        &self,
        pipeline_id: Uuid,
    ) -> Result<HashMap<Uuid, String>, DomainError> {
        let logs: Vec<(Uuid, String)> = sqlx::query_as(concat!(
            "SELECT id, CASE WHEN total <= $2 OR size <= $2 / jobs THEN logs ELSE $3 || right(logs, ($2 / jobs)::int) END \
             FROM (SELECT id, ",
            whole_log!(),
            " AS logs, log_bytes AS size, SUM(log_bytes) OVER () AS total, COUNT(*) OVER () AS jobs \
             FROM jobs WHERE pipeline_id = $1) AS sized"
        ))
        .bind(pipeline_id)
        .bind(MAX_PIPELINE_LOG_BYTES)
        .bind(LOG_START_LEFT_OUT)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(logs.into_iter().collect())
    }

    /// The engines in the query are those of `ExecutionEngine::gives_to_runners`.
    ///
    /// `runnable_jobs` decides which jobs may start (same rule as `list_runnable`) and needs the whole pipeline. So
    /// read the candidates first, then claim with a conditional `UPDATE ... WHERE status = 'pending'`: if another
    /// runner got there first, try the next candidate. A stale read only errs on the side of waiting, since a
    /// success never goes back.
    ///
    /// Every runner asks every few seconds, whatever waits: only ids are read of all the pipelines, the jobs of a few
    /// pipelines at a time, and a script only once its job is claimed.
    async fn claim_next(
        &self,
        runner_id: Uuid,
        runner_tags: &[String],
    ) -> Result<Option<Job>, DomainError> {
        // The repositories that run the least come first, so that one with hundreds of jobs doesn't keep the runners.
        let pipelines: Vec<(Uuid, i64)> = sqlx::query_as(
            "WITH running AS ( \
                 SELECT r.repository_id, COUNT(*) AS jobs FROM jobs j JOIN pipelines r ON r.id = j.pipeline_id \
                 WHERE j.status = 'running' GROUP BY r.repository_id \
             ) \
             SELECT jobs.pipeline_id, COALESCE(MAX(running.jobs), 0) FROM jobs JOIN pipelines p ON p.id = jobs.pipeline_id \
             LEFT JOIN running ON running.repository_id = p.repository_id \
             WHERE jobs.status = 'pending' AND jobs.tags <@ $1::text[] \
             AND (p.execution_engine = 'docker-runners' \
             OR (p.execution_engine = 'kubernetes-and-runners' AND cardinality(jobs.tags) > 0)) \
             GROUP BY jobs.pipeline_id ORDER BY 2, MIN(jobs.created_at)",
        )
        .bind(runner_tags)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        if pipelines.is_empty() {
            return Ok(None);
        }
        let running: HashMap<Uuid, i64> = pipelines.iter().copied().collect();
        let mut pipeline_ids: Vec<Uuid> = pipelines.into_iter().map(|(id, _)| id).collect();
        let Some(turn) = self.turn_of(runner_id, &pipeline_ids).await? else {
            return Ok(None);
        };
        pipeline_ids.retain(|id| turn.serves(*id));

        for some in pipeline_ids.chunks(PIPELINES_PER_CLAIM_READ) {
            let mut jobs_of: HashMap<Uuid, Vec<Job>> = HashMap::new();
            for job in self.pipelines_jobs_to_sort_out(some).await? {
                jobs_of.entry(job.pipeline_id).or_default().push(job);
            }
            let mut candidates: Vec<&Job> = jobs_of
                .values()
                .flat_map(|jobs| runnable_jobs(jobs))
                .filter(|job| {
                    job.tags.iter().all(|tag| runner_tags.contains(tag))
                        && (!job.tags.is_empty() || turn.takes_jobs_without_tags(job.pipeline_id))
                        && turn.takes(job.pipeline_id, job.image.as_deref(), &job.tags)
                })
                .collect();
            candidates.sort_by_key(|job| (running[&job.pipeline_id], job.created_at));
            for candidate in candidates {
                let claimed: Option<Row> = sqlx::query_as(
                    "UPDATE jobs SET status = 'running', runner_id = $1, started_at = now() WHERE id = $2 AND status = 'pending' RETURNING *",
                )
                .bind(runner_id)
                .bind(candidate.id)
                .fetch_optional(&self.pool)
                .await
                .map_err(infra)?;
                if let Some(row) = claimed {
                    return Job::try_from(row).map(Some);
                }
            }
        }
        Ok(None)
    }

    async fn append_logs(&self, id: Uuid, chunk: &str) -> Result<(), DomainError> {
        // PostgreSQL has no NUL in its texts, and refuses the whole piece for one.
        let chunk = chunk.replace('\0', "");
        if chunk.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool.begin().await.map_err(infra)?;
        if let Some(written) = lock_log(&mut tx, id).await? {
            add_to_log(&mut tx, id, written, chunk).await?;
        }
        tx.commit().await.map_err(infra)
    }

    async fn append_logs_at(
        &self,
        id: Uuid,
        position: usize,
        chunk: &str,
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        if let Some(written) = lock_log(&mut tx, id).await?
            && let Some(known) = written.checked_sub(position)
            && let Some(new) = chunk.get(known..)
            && !new.is_empty()
        {
            add_to_log(&mut tx, id, written, new.to_string()).await?;
        }
        tx.commit().await.map_err(infra)
    }

    async fn replace_logs(&self, id: Uuid, logs: &str) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        if lock_log(&mut tx, id).await?.is_some() {
            sqlx::query("DELETE FROM job_log_pieces WHERE job_id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(infra)?;
            sqlx::query("UPDATE jobs SET logs = '', log_bytes = 0 WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(infra)?;
            add_to_log(&mut tx, id, 0, logs.replace('\0', "")).await?;
        }
        tx.commit().await.map_err(infra)
    }

    /// The `status NOT IN (...)` predicate keeps "terminal is terminal" in the database instead of a racy
    /// read-then-write. `rows_affected() == 0` means the job was already terminal.
    async fn update_status(&self, id: Uuid, status: JobStatus) -> Result<bool, DomainError> {
        let result = sqlx::query(
            "UPDATE jobs SET status = $1::text, \
                 started_at = CASE WHEN $1::text = 'running' THEN COALESCE(started_at, now()) ELSE started_at END, \
                 finished_at = CASE WHEN $1::text IN ('success', 'failed', 'canceled', 'skipped') THEN now() ELSE finished_at END \
             WHERE id = $2 AND status NOT IN ('success', 'failed', 'canceled', 'skipped')",
        )
        .bind(status.as_str())
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(result.rows_affected() > 0)
    }

    async fn start_manual(&self, id: Uuid, user_id: Uuid) -> Result<bool, DomainError> {
        let result = sqlx::query(
            "UPDATE jobs SET status = 'pending', started_by = $2 WHERE id = $1 AND status = 'manual'",
        )
        .bind(id)
        .bind(user_id)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(result.rows_affected() > 0)
    }

    async fn release_jobs_claimed_by(&self, runner_id: Uuid) -> Result<u64, DomainError> {
        let result = sqlx::query!("UPDATE jobs SET status = 'pending', runner_id = NULL, started_at = NULL WHERE runner_id = $1 AND status = 'running'", runner_id)
            .execute(&self.pool)
            .await
            .map_err(infra)?;
        Ok(result.rows_affected())
    }

    async fn count_running(&self) -> Result<i64, DomainError> {
        let row = sqlx::query!("SELECT COUNT(*) as count FROM jobs j JOIN runners r ON r.id = j.runner_id \
             WHERE j.status = 'running' AND num_nonnulls(r.group_id, r.repository_id, r.user_id) = 0")
            .fetch_one(&self.pool)
            .await
            .map_err(infra)?;
        Ok(row.count.unwrap_or(0))
    }

    async fn list_runnable(&self, pipeline_id: Uuid) -> Result<Vec<Job>, DomainError> {
        let jobs = self.pipelines_jobs(&[pipeline_id]).await?;
        Ok(runnable_jobs(&jobs).into_iter().cloned().collect())
    }

    async fn list_waiting_manual(
        &self,
        repository_ids: &[Uuid],
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<WaitingJob>, DomainError> {
        let rows: Vec<(Uuid, String, Uuid, Uuid, String, DateTime<Utc>)> = sqlx::query_as(
            "WITH last AS ( \
                 SELECT DISTINCT ON (repository_id, workflow, ref_kind, ref_name) * FROM pipelines \
                 WHERE repository_id = ANY($1) AND merge_request_id IS NULL AND ref_name IS NOT NULL \
                 ORDER BY repository_id, workflow, ref_kind, ref_name, created_at DESC, id \
             ) \
             SELECT j.id, j.name, last.id, last.repository_id, last.ref_name, last.finished_at \
             FROM last JOIN jobs j ON j.pipeline_id = last.id \
             WHERE last.status = 'success' AND last.finished_at >= $2 AND j.status = 'manual' \
             ORDER BY last.finished_at DESC, j.created_at, j.id LIMIT $3",
        )
        .bind(repository_ids)
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(rows
            .into_iter()
            .map(
                |(id, name, pipeline_id, repository_id, ref_name, pipeline_finished_at)| {
                    WaitingJob {
                        id,
                        name,
                        pipeline_id,
                        repository_id,
                        ref_name,
                        pipeline_finished_at,
                    }
                },
            )
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::pipeline_store::PostgresPipelineStore;
    use ferrisgit_domain::pipeline::{NewPipeline, PipelineStorePort};
    use ferrisgit_domain::repository::{NewRepository, RepositoryStorePort, RepositoryVisibility};

    use ferrisgit_domain::user::{NewUser, UserRepositoryPort};

    async fn seed_pipeline(pool: &PgPool) -> Uuid {
        let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
        let owner_id = users
            .create(NewUser {
                username: "florian".to_string(),
                email: "f@example.com".to_string(),
                password_hash: "h".to_string(),
                is_admin: false,
            })
            .await
            .unwrap()
            .id;
        let repos = crate::postgres::repository_store::PostgresRepositoryStore::new(pool.clone());
        let repository_id = repos
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "path".to_string(),
            )
            .await
            .unwrap()
            .id;
        let pipelines = PostgresPipelineStore::new(pool.clone());
        pipelines
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "abc".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap()
            .id
    }

    fn job(pipeline_id: Uuid, name: &str, needs: Vec<String>, tags: Vec<String>) -> NewJob {
        NewJob {
            secrets: None,
            pipeline_id,
            stage: "test".to_string(),
            name: name.to_string(),
            image: Some("alpine".to_string()),
            script: vec!["echo hi".to_string()],
            variables: BTreeMap::new(),
            needs,
            tags,
            cache: vec![],
            artifacts: None,
            manual: false,
            started_by: None,
        }
    }

    /// `jobs.runner_id` is a foreign key, so claim_next tests that expect a claim need a runner id that really exists.
    async fn seed_runner(pool: &PgPool) -> Uuid {
        sqlx::query_scalar!(
            "INSERT INTO runners (name, token_hash) VALUES ($1, $2) RETURNING id",
            "test-runner",
            Uuid::new_v4().to_string()
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn claim_next_returns_none_when_nothing_is_pending(pool: PgPool) {
        let store = PostgresJobStore::new(pool);
        assert!(
            store
                .claim_next(Uuid::new_v4(), &[])
                .await
                .unwrap()
                .is_none()
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn claim_next_ignores_a_job_whose_tags_are_not_a_subset_of_the_runners(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        store
            .create(job(pipeline_id, "build", vec![], vec!["gpu".to_string()]))
            .await
            .unwrap();

        let claimed = store
            .claim_next(Uuid::new_v4(), &["docker".to_string()])
            .await
            .unwrap();
        assert!(
            claimed.is_none(),
            "a job requiring 'gpu' must not be claimable by a runner tagged only 'docker'"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn with_both_engines_a_runner_only_claims_jobs_with_tags(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let tags = ["macos".to_string()];
        let store = PostgresJobStore::new(pool.clone());
        for (name, tags) in [("linux", vec![]), ("mac", tags.to_vec())] {
            store
                .create(job(pipeline_id, name, vec![], tags))
                .await
                .unwrap();
        }
        let engine = |engine: &'static str| {
            sqlx::query("UPDATE pipelines SET execution_engine = $1")
                .bind(engine)
                .execute(&pool)
        };

        engine("kubernetes").await.unwrap();
        assert!(store.claim_next(runner_id, &tags).await.unwrap().is_none());

        engine("kubernetes-and-runners").await.unwrap();
        let claimed = store.claim_next(runner_id, &tags).await.unwrap().unwrap();
        assert_eq!(claimed.name, "mac");
        assert!(store.claim_next(runner_id, &tags).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_host_runner_only_claims_jobs_without_an_image_and_a_docker_runner_only_the_others(
        pool: PgPool,
    ) {
        use ferrisgit_domain::runner::RunnerRepositoryPort;

        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let runners =
            crate::postgres::runner_repository::PostgresRunnerRepository::new(pool.clone());
        let tags = ["macos".to_string()];
        let store = PostgresJobStore::new(pool);
        store
            .create(job(pipeline_id, "in-an-image", vec![], tags.to_vec()))
            .await
            .unwrap();
        store
            .create(job(pipeline_id, "untagged", vec![], vec![]))
            .await
            .unwrap();
        store
            .create(NewJob {
                image: None,
                ..job(pipeline_id, "on-the-machine", vec![], tags.to_vec())
            })
            .await
            .unwrap();

        runners
            .set_executor(runner_id, RunnerExecutor::Host)
            .await
            .unwrap();
        let claimed = store.claim_next(runner_id, &tags).await.unwrap().unwrap();
        assert_eq!(claimed.name, "on-the-machine");
        assert_eq!(claimed.image, None);
        assert!(store.claim_next(runner_id, &tags).await.unwrap().is_none());

        store.release_jobs_claimed_by(runner_id).await.unwrap();
        runners
            .set_executor(runner_id, RunnerExecutor::Docker)
            .await
            .unwrap();
        for expected in ["in-an-image", "untagged"] {
            let claimed = store.claim_next(runner_id, &tags).await.unwrap().unwrap();
            assert_eq!(claimed.name, expected);
        }
        assert!(store.claim_next(runner_id, &tags).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn claim_next_ignores_a_job_whose_needs_are_not_yet_satisfied(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let store = PostgresJobStore::new(pool);
        store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();
        store
            .create(job(pipeline_id, "test", vec!["build".to_string()], vec![]))
            .await
            .unwrap();

        let claimed = store.claim_next(runner_id, &[]).await.unwrap().unwrap();
        assert_eq!(
            claimed.name, "build",
            "only the job with no unmet needs should be claimable"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn claim_next_claims_a_job_once_its_needs_succeed(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let store = PostgresJobStore::new(pool);
        let build = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();
        store
            .create(job(pipeline_id, "test", vec!["build".to_string()], vec![]))
            .await
            .unwrap();

        store
            .update_status(build.id, JobStatus::Success)
            .await
            .unwrap();

        let claimed = store.claim_next(runner_id, &[]).await.unwrap().unwrap();
        assert_eq!(claimed.name, "test");
        assert_eq!(claimed.status, JobStatus::Running);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn two_concurrent_claims_never_pick_the_same_job(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_a = seed_runner(&pool).await;
        let runner_b = seed_runner(&pool).await;
        let store = std::sync::Arc::new(PostgresJobStore::new(pool));
        store
            .create(job(pipeline_id, "only-job", vec![], vec![]))
            .await
            .unwrap();

        let store_a = store.clone();
        let store_b = store.clone();
        let (a, b) = tokio::join!(
            store_a.claim_next(runner_a, &[]),
            store_b.claim_next(runner_b, &[])
        );
        let claims: Vec<_> = [a.unwrap(), b.unwrap()].into_iter().flatten().collect();
        assert_eq!(
            claims.len(),
            1,
            "exactly one of the two concurrent claims should succeed for a single pending job"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn append_logs_concatenates_chunks(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let created = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();

        store.append_logs(created.id, "line one\n").await.unwrap();
        store.append_logs(created.id, "line\0 two\n").await.unwrap();

        let found = store.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(found.logs, "line one\nline two\n");
        let without = store.find_without_logs(created.id).await.unwrap().unwrap();
        assert_eq!((without.id, without.logs.as_str()), (created.id, ""));
        let logs = store.logs_of_pipeline(pipeline_id).await.unwrap();
        assert_eq!(logs[&created.id], "line one\nline two\n");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_piece_at_a_position_adds_only_what_is_missing(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let id = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap()
            .id;
        for (position, chunk, expected) in [
            (0, "one\n", "one\n"),
            (0, "one\n", "one\n"),
            (0, "one\ntwé\n", "one\ntwé\n"),
            (4, "twé\nthree\n", "one\ntwé\nthree\n"),
            // Past the end, or older than what is there.
            (99, "lost\n", "one\ntwé\nthree\n"),
            (0, "one\n", "one\ntwé\nthree\n"),
        ] {
            store.append_logs_at(id, position, chunk).await.unwrap();
            let logs = store.find_by_id(id).await.unwrap().unwrap().logs;
            assert_eq!(logs, expected, "{chunk:?} at {position}");
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn replacing_a_log_leaves_nothing_of_it(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let id = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap()
            .id;
        let long = "x".repeat(MAX_LOG_BYTES + 10);
        store.append_logs(id, &long).await.unwrap();
        store.replace_logs(id, "all\0 of it\n").await.unwrap();
        store.append_logs_at(id, 11, "more\n").await.unwrap();
        let logs = store.find_by_id(id).await.unwrap().unwrap().logs;
        assert_eq!(logs, "all of it\n");
        store.append_logs_at(id, 10, "more\n").await.unwrap();
        let logs = store.find_by_id(id).await.unwrap().unwrap().logs;
        assert_eq!(logs, "all of it\nmore\n");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_log_stops_at_its_limit_and_says_so_once(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let created = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();

        let chunk = "x".repeat(MAX_LOG_BYTES / 2 + 10);
        for _ in 0..4 {
            store.append_logs(created.id, &chunk).await.unwrap();
        }

        let logs = store.find_by_id(created.id).await.unwrap().unwrap().logs;
        assert_eq!(logs.len(), MAX_LOG_BYTES + LOG_END_LEFT_OUT.len());
        assert_eq!(logs.matches(LOG_END_LEFT_OUT).count(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_pipeline_with_large_logs_gives_the_end_of_each(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool.clone());
        for index in 0..9 {
            store
                .create(job(pipeline_id, &format!("job{index}"), vec![], vec![]))
                .await
                .unwrap();
        }
        sqlx::query("UPDATE jobs SET logs = repeat('x', $1) || 'end', log_bytes = $1 + 3 WHERE name <> 'job0'")
            .bind(MAX_LOG_BYTES as i32)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE jobs SET logs = 'short', log_bytes = 5 WHERE name = 'job0'")
            .execute(&pool)
            .await
            .unwrap();

        let logs = store.logs_of_pipeline(pipeline_id).await.unwrap();

        assert_eq!(logs.len(), 9);
        assert!(logs.values().any(|log| log == "short"));
        let cut: Vec<_> = logs.values().filter(|log| *log != "short").collect();
        assert!(
            cut.iter()
                .all(|log| log.starts_with(LOG_START_LEFT_OUT) && log.ends_with("end"))
        );
        assert!(logs.values().map(String::len).sum::<usize>() < 33 * 1024 * 1024);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn count_running_counts_only_the_jobs_the_instances_runners_are_running(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let store = PostgresJobStore::new(pool);

        store
            .create(job(pipeline_id, "on-a-runner", vec![], vec![]))
            .await
            .unwrap();
        store.claim_next(runner_id, &[]).await.unwrap().unwrap();
        // Kubernetes starts a job without a runner.
        let in_the_cluster = store
            .create(job(pipeline_id, "in-the-cluster", vec![], vec![]))
            .await
            .unwrap();
        store
            .update_status(in_the_cluster.id, JobStatus::Running)
            .await
            .unwrap();
        store
            .create(job(pipeline_id, "pending", vec![], vec![]))
            .await
            .unwrap();

        assert_eq!(store.count_running().await.unwrap(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_status_refuses_to_move_a_job_out_of_a_terminal_status(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);

        for terminal in [
            JobStatus::Success,
            JobStatus::Failed,
            JobStatus::Canceled,
            JobStatus::Skipped,
        ] {
            let created = store
                .create(job(pipeline_id, terminal.as_str(), vec![], vec![]))
                .await
                .unwrap();
            assert!(
                store.update_status(created.id, terminal).await.unwrap(),
                "pending -> terminal must be allowed and report that it changed a row"
            );

            for attempted in [
                JobStatus::Success,
                JobStatus::Failed,
                JobStatus::Canceled,
                JobStatus::Skipped,
                JobStatus::Running,
                JobStatus::Pending,
            ] {
                assert!(
                    !store.update_status(created.id, attempted).await.unwrap(),
                    "a {} job must not be movable to {}",
                    terminal.as_str(),
                    attempted.as_str()
                );
                assert_eq!(
                    store.find_by_id(created.id).await.unwrap().unwrap().status,
                    terminal,
                    "the stored status must be unchanged after a refused update"
                );
            }
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_status_reports_false_for_a_job_that_does_not_exist(pool: PgPool) {
        let store = PostgresJobStore::new(pool);
        assert!(
            !store
                .update_status(Uuid::new_v4(), JobStatus::Success)
                .await
                .unwrap()
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_runnable_returns_a_pending_job_whose_needs_are_all_satisfied(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let build = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();
        let test_job = store
            .create(job(pipeline_id, "test", vec!["build".to_string()], vec![]))
            .await
            .unwrap();
        store
            .update_status(build.id, JobStatus::Success)
            .await
            .unwrap();

        let runnable = store.list_runnable(pipeline_id).await.unwrap();

        assert_eq!(runnable.len(), 1);
        assert_eq!(runnable[0].id, test_job.id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_runnable_excludes_a_pending_job_whose_needs_are_not_yet_satisfied(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let build = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();
        let test_job = store
            .create(job(pipeline_id, "test", vec!["build".to_string()], vec![]))
            .await
            .unwrap();

        let runnable = store.list_runnable(pipeline_id).await.unwrap();

        assert!(
            runnable.iter().any(|j| j.id == build.id),
            "build has no needs and should be runnable"
        );
        assert!(
            !runnable.iter().any(|j| j.id == test_job.id),
            "build hasn't succeeded yet, so test must not be considered runnable"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_runnable_excludes_a_job_that_is_already_running_or_terminal(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let already_running = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();
        store
            .update_status(already_running.id, JobStatus::Running)
            .await
            .unwrap();

        let runnable = store.list_runnable(pipeline_id).await.unwrap();

        assert!(
            runnable.is_empty(),
            "a job already Running (or terminal) is not Pending and must not be re-submitted"
        );
    }

    fn job_in_stage(pipeline_id: Uuid, stage: &str, name: &str) -> NewJob {
        NewJob {
            stage: stage.to_string(),
            ..job(pipeline_id, name, vec![], vec![])
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_later_stage_is_neither_listed_nor_claimable_until_the_earlier_ones_all_succeed(
        pool: PgPool,
    ) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let store = PostgresJobStore::new(pool);
        let compile = store
            .create(job_in_stage(pipeline_id, "build", "compile"))
            .await
            .unwrap();
        let lint = store
            .create(job_in_stage(pipeline_id, "build", "lint"))
            .await
            .unwrap();
        let unit = store
            .create(job_in_stage(pipeline_id, "test", "unit"))
            .await
            .unwrap();

        let runnable = store.list_runnable(pipeline_id).await.unwrap();
        assert_eq!(
            runnable.iter().map(|j| j.id).collect::<Vec<_>>(),
            [compile.id, lint.id],
            "the first stage starts at once, the second one waits"
        );

        store
            .update_status(compile.id, JobStatus::Success)
            .await
            .unwrap();
        assert!(
            store
                .list_runnable(pipeline_id)
                .await
                .unwrap()
                .iter()
                .all(|j| j.id != unit.id),
            "lint has not succeeded yet"
        );
        let first = store.claim_next(runner_id, &[]).await.unwrap().unwrap();
        assert_eq!(first.id, lint.id);
        assert!(
            store.claim_next(runner_id, &[]).await.unwrap().is_none(),
            "unit must not be claimed while lint is running"
        );

        store
            .update_status(lint.id, JobStatus::Success)
            .await
            .unwrap();
        let second = store.claim_next(runner_id, &[]).await.unwrap().unwrap();
        assert_eq!(second.id, unit.id);
        assert_eq!(second.status, JobStatus::Running);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_failed_earlier_stage_never_releases_the_next_one(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let store = PostgresJobStore::new(pool);
        let compile = store
            .create(job_in_stage(pipeline_id, "build", "compile"))
            .await
            .unwrap();
        store
            .create(job_in_stage(pipeline_id, "test", "unit"))
            .await
            .unwrap();
        store
            .update_status(compile.id, JobStatus::Failed)
            .await
            .unwrap();

        assert!(store.list_runnable(pipeline_id).await.unwrap().is_empty());
        assert!(store.claim_next(runner_id, &[]).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn claim_next_looks_at_each_pipeline_on_its_own(pool: PgPool) {
        let first_pipeline = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let second_pipeline: Uuid = sqlx::query_scalar(
            "INSERT INTO pipelines (repository_id, commit_sha, execution_engine, triggered_by) SELECT repository_id, 'def', execution_engine, triggered_by FROM pipelines WHERE id = $1 RETURNING id",
        )
        .bind(first_pipeline)
        .fetch_one(&pool)
        .await
        .unwrap();
        let store = PostgresJobStore::new(pool);
        store
            .create(job_in_stage(first_pipeline, "build", "compile"))
            .await
            .unwrap();
        store
            .create(job_in_stage(first_pipeline, "test", "unit"))
            .await
            .unwrap();
        let other = store
            .create(job_in_stage(second_pipeline, "test", "alone"))
            .await
            .unwrap();
        // First pipeline's jobs come first by age: its "unit" is blocked, "compile" is taken, then the other pipeline's
        // job (first stage of its own pipeline) is released.
        let first = store.claim_next(runner_id, &[]).await.unwrap().unwrap();
        assert_eq!(first.name, "compile");
        let second = store.claim_next(runner_id, &[]).await.unwrap().unwrap();
        assert_eq!(second.id, other.id);
        assert!(store.claim_next(runner_id, &[]).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_claim_goes_past_the_pipelines_that_have_nothing_for_it_and_brings_the_script(
        pool: PgPool,
    ) {
        let first = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let others: Vec<Uuid> = sqlx::query_scalar(
            "INSERT INTO pipelines (repository_id, commit_sha, execution_engine, triggered_by) \
             SELECT repository_id, 'def', execution_engine, triggered_by FROM pipelines, generate_series(1, $2) WHERE id = $1 RETURNING id",
        )
        .bind(first)
        .bind(PIPELINES_PER_CLAIM_READ as i32 + 1)
        .fetch_all(&pool)
        .await
        .unwrap();
        let store = PostgresJobStore::new(pool.clone());
        // Blocked: each waits for a job that waits for a person.
        for id in &others {
            let wait = NewJob {
                manual: true,
                ..job(*id, "wait", vec![], vec![])
            };
            store.create(wait).await.unwrap();
            store
                .create(job(*id, "after", vec!["wait".to_string()], vec![]))
                .await
                .unwrap();
        }
        let last = store
            .create(job(first, "build", vec![], vec![]))
            .await
            .unwrap();

        let claimed = store.claim_next(runner_id, &[]).await.unwrap().unwrap();

        assert_eq!(claimed.id, last.id);
        assert_eq!(claimed.script, ["echo hi"]);
        assert!(store.claim_next(runner_id, &[]).await.unwrap().is_none());
    }

    async fn find(store: &PostgresJobStore, pipeline_id: Uuid, id: Uuid) -> Job {
        store
            .list_for_pipeline(pipeline_id)
            .await
            .unwrap()
            .into_iter()
            .find(|j| j.id == id)
            .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn claim_next_stamps_started_at_and_leaves_finished_at_empty(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let store = PostgresJobStore::new(pool);
        store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();

        let claimed = store.claim_next(runner_id, &[]).await.unwrap().unwrap();

        assert!(
            claimed.started_at.is_some(),
            "claiming moves the job to running, which starts its clock"
        );
        assert!(claimed.finished_at.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_job_created_pending_has_no_timestamps(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let created = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();

        let stored = find(&store, pipeline_id, created.id).await;
        assert!(stored.started_at.is_none() && stored.finished_at.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_status_to_running_sets_started_at_once_and_never_moves_it(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let created = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();

        store
            .update_status(created.id, JobStatus::Running)
            .await
            .unwrap();
        let first = find(&store, pipeline_id, created.id)
            .await
            .started_at
            .expect("started_at set on running");
        store
            .update_status(created.id, JobStatus::Running)
            .await
            .unwrap();
        let second = find(&store, pipeline_id, created.id)
            .await
            .started_at
            .unwrap();

        assert_eq!(
            first, second,
            "a repeated running update must not restart the clock"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_status_to_a_terminal_status_sets_finished_at_and_it_is_never_overwritten(
        pool: PgPool,
    ) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool);
        let created = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();

        assert!(
            store
                .update_status(created.id, JobStatus::Success)
                .await
                .unwrap()
        );
        let finished = find(&store, pipeline_id, created.id)
            .await
            .finished_at
            .expect("finished_at set on terminal");

        assert!(
            !store
                .update_status(created.id, JobStatus::Failed)
                .await
                .unwrap(),
            "terminal is terminal"
        );
        assert_eq!(
            find(&store, pipeline_id, created.id).await.finished_at,
            Some(finished)
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn releasing_a_dead_runners_jobs_clears_started_at(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let runner_id = seed_runner(&pool).await;
        let store = PostgresJobStore::new(pool);
        let created = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();
        store.claim_next(runner_id, &[]).await.unwrap().unwrap();

        store.release_jobs_claimed_by(runner_id).await.unwrap();

        let stored = find(&store, pipeline_id, created.id).await;
        assert_eq!(stored.status, JobStatus::Pending);
        assert!(
            stored.started_at.is_none(),
            "a job back in the queue has not started"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_log_written_in_small_pieces_stays_whole_wherever_it_goes(pool: PgPool) {
        let pipeline_id = seed_pipeline(&pool).await;
        let store = PostgresJobStore::new(pool.clone());
        let created = store
            .create(job(pipeline_id, "build", vec![], vec![]))
            .await
            .unwrap();
        let mut expected = String::new();
        for number in 0..60 {
            let piece = format!("{number}: {}\n", "é".repeat(200));
            store.append_logs(created.id, &piece).await.unwrap();
            expected.push_str(&piece);
        }
        let pieces: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM job_log_pieces")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!((2..10).contains(&pieces), "{pieces} rows");

        assert_eq!(find(&store, pipeline_id, created.id).await.id, created.id);
        let read = store.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(read.logs, expected);
        let logs = store.logs_of_pipeline(pipeline_id).await.unwrap();
        assert_eq!(logs[&created.id], expected);

        store
            .update_status(created.id, JobStatus::Failed)
            .await
            .unwrap();
        let rerun: Uuid = sqlx::query_scalar(
            "INSERT INTO pipelines (repository_id, commit_sha, triggered_by) \
             SELECT repository_id, commit_sha, triggered_by FROM pipelines RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let copy = store.copy_finished(created.id, rerun).await.unwrap();
        assert_eq!(copy.logs, expected);
        store.append_logs(copy.id, "more").await.unwrap();
        let copy = store.find_by_id(copy.id).await.unwrap().unwrap();
        assert_eq!(copy.logs, format!("{expected}more"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_repository_with_nothing_running_goes_before_one_that_keeps_runners_busy(
        pool: PgPool,
    ) {
        let busy = seed_pipeline(&pool).await;
        let quiet: Uuid = sqlx::query_scalar(
            "WITH r AS (INSERT INTO repositories (owner_id, name, disk_path) \
             SELECT owner_id, 'quiet', 'quiet.git' FROM repositories RETURNING id, owner_id) \
             INSERT INTO pipelines (repository_id, commit_sha, execution_engine, triggered_by) \
             SELECT id, 'abc', 'docker-runners', owner_id FROM r RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let store = PostgresJobStore::new(pool.clone());
        for name in ["busy-1", "busy-2", "busy-3"] {
            store.create(job(busy, name, vec![], vec![])).await.unwrap();
        }
        store
            .create(job(quiet, "quiet-1", vec![], vec![]))
            .await
            .unwrap();
        let mut order = Vec::new();
        for _ in 0..4 {
            let runner_id: Uuid = sqlx::query_scalar(
                "INSERT INTO runners (name, token_hash) VALUES ('r', gen_random_uuid()::text) RETURNING id",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            order.push(
                store
                    .claim_next(runner_id, &[])
                    .await
                    .unwrap()
                    .unwrap()
                    .name,
            );
        }
        assert_eq!(order, ["busy-1", "quiet-1", "busy-2", "busy-3"]);
    }
}
