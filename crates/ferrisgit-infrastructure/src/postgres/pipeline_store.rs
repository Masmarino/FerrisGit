use crate::error::infra;
use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::text_limits::{PAGE_SIZE, Page};
use std::collections::BTreeMap;

use ferrisgit_domain::pipeline::{
    MergeRequestPipeline, NewPipeline, Pipeline, PipelineRef, PipelineSource, PipelineStatus,
    PipelineStorePort, PipelineWorkflow,
};
use ferrisgit_domain::settings::ExecutionEngine;
use sqlx::PgPool;
use uuid::Uuid;

pub struct PostgresPipelineStore {
    pool: PgPool,
}

impl PostgresPipelineStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

// Runtime queries: SELECT * would otherwise need every new column in the offline cache.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    repository_id: Uuid,
    commit_sha: String,
    execution_engine: String,
    status: String,
    triggered_by: Uuid,
    created_at: chrono::DateTime<chrono::Utc>,
    finished_at: Option<chrono::DateTime<chrono::Utc>>,
    error: Option<String>,
    merge_request_id: Option<Uuid>,
    source_sha: Option<String>,
    ref_kind: Option<String>,
    ref_name: Option<String>,
    rerun_of: Option<Uuid>,
    source: String,
    schedule_id: Option<Uuid>,
    workflow: Option<String>,
    workflow_name: Option<String>,
}

impl TryFrom<Row> for Pipeline {
    type Error = DomainError;

    fn try_from(row: Row) -> Result<Self, DomainError> {
        Ok(Pipeline {
            id: row.id,
            repository_id: row.repository_id,
            commit_sha: row.commit_sha,
            execution_engine: ExecutionEngine::parse(&row.execution_engine)?,
            status: PipelineStatus::parse(&row.status)?,
            triggered_by: row.triggered_by,
            created_at: row.created_at,
            finished_at: row.finished_at,
            error: row.error,
            merge_request: row.merge_request_id.zip(row.source_sha).map(
                |(merge_request_id, source_sha)| MergeRequestPipeline {
                    merge_request_id,
                    source_sha,
                },
            ),
            git_ref: row
                .ref_kind
                .zip(row.ref_name)
                .map(|(kind, name)| PipelineRef::parse(&kind, name))
                .transpose()?,
            rerun_of: row.rerun_of,
            source: match PipelineSource::parse(&row.source)? {
                PipelineSource::Schedule(_) => PipelineSource::Schedule(row.schedule_id),
                source => source,
            },
            workflow: PipelineWorkflow {
                key: row.workflow,
                name: row.workflow_name,
            },
        })
    }
}

#[async_trait]
impl PipelineStorePort for PostgresPipelineStore {
    /// The pipeline and its variables together, or neither.
    async fn create(&self, new_pipeline: NewPipeline) -> Result<Pipeline, DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        let row: Row = sqlx::query_as(
            "INSERT INTO pipelines (repository_id, commit_sha, execution_engine, triggered_by, merge_request_id, source_sha, ref_kind, ref_name, rerun_of, source, schedule_id, workflow, workflow_name) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) RETURNING *",
        )
        .bind(new_pipeline.repository_id)
        .bind(new_pipeline.commit_sha)
        .bind(new_pipeline.execution_engine.as_str())
        .bind(new_pipeline.triggered_by)
        .bind(new_pipeline.merge_request.as_ref().map(|mr| mr.merge_request_id))
        .bind(new_pipeline.merge_request.map(|mr| mr.source_sha))
        .bind(new_pipeline.git_ref.as_ref().map(PipelineRef::kind))
        .bind(new_pipeline.git_ref.as_ref().map(PipelineRef::name))
        .bind(new_pipeline.rerun_of)
        .bind(new_pipeline.source.as_str())
        .bind(new_pipeline.source.schedule_id())
        .bind(new_pipeline.workflow.key)
        .bind(new_pipeline.workflow.name)
        .fetch_one(&mut *tx)
        .await
        .map_err(infra)?;
        let (keys, values): (Vec<String>, Vec<String>) = new_pipeline.variables.into_iter().unzip();
        sqlx::query(
            "INSERT INTO pipeline_variables (pipeline_id, key, value) SELECT $1, * FROM UNNEST($2::text[], $3::text[])",
        )
        .bind(row.id)
        .bind(keys)
        .bind(values)
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        tx.commit().await.map_err(infra)?;
        Pipeline::try_from(row)
    }

    async fn create_failed(
        &self,
        new_pipeline: NewPipeline,
        error: &str,
    ) -> Result<Pipeline, DomainError> {
        let row: Row = sqlx::query_as(
            "INSERT INTO pipelines (repository_id, commit_sha, execution_engine, triggered_by, status, finished_at, error, merge_request_id, source_sha, ref_kind, ref_name, source, schedule_id, workflow, workflow_name) VALUES ($1, $2, $3, $4, 'failed', now(), $5, $6, $7, $8, $9, $10, $11, $12, $13) RETURNING *",
        )
        .bind(new_pipeline.repository_id)
        .bind(new_pipeline.commit_sha)
        .bind(new_pipeline.execution_engine.as_str())
        .bind(new_pipeline.triggered_by)
        .bind(error)
        .bind(new_pipeline.merge_request.as_ref().map(|mr| mr.merge_request_id))
        .bind(new_pipeline.merge_request.map(|mr| mr.source_sha))
        .bind(new_pipeline.git_ref.as_ref().map(PipelineRef::kind))
        .bind(new_pipeline.git_ref.as_ref().map(PipelineRef::name))
        .bind(new_pipeline.source.as_str())
        .bind(new_pipeline.source.schedule_id())
        .bind(new_pipeline.workflow.key)
        .bind(new_pipeline.workflow.name)
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?;
        Pipeline::try_from(row)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Pipeline>, DomainError> {
        let row: Option<Row> = sqlx::query_as("SELECT * FROM pipelines WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?;
        row.map(Pipeline::try_from).transpose()
    }

    async fn list_for_repository(
        &self,
        repository_id: Uuid,
        page: Page,
    ) -> Result<Vec<Pipeline>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT * FROM pipelines WHERE repository_id = $1 ORDER BY created_at DESC, id LIMIT $2 OFFSET $3",
        )
        .bind(repository_id)
        .bind(PAGE_SIZE)
        .bind(page.offset())
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(Pipeline::try_from).collect()
    }

    async fn update_status(&self, id: Uuid, status: PipelineStatus) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE pipelines SET status = $1::text, \
                 finished_at = CASE WHEN $1::text IN ('success', 'failed', 'canceled') THEN COALESCE(finished_at, now()) ELSE finished_at END \
             WHERE id = $2",
        )
        .bind(status.as_str())
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn mark_running(&self, id: Uuid) -> Result<bool, DomainError> {
        let result = sqlx::query(
            "UPDATE pipelines SET status = 'running' WHERE id = $1 AND status = 'pending'",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(result.rows_affected() > 0)
    }

    async fn reopen(&self, id: Uuid) -> Result<bool, DomainError> {
        let result = sqlx::query(
            "UPDATE pipelines SET status = 'running', finished_at = NULL \
             WHERE id = $1 AND status IN ('success', 'failed', 'canceled')",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(result.rows_affected() > 0)
    }

    async fn trust(&self, id: Uuid) -> Result<(), DomainError> {
        sqlx::query("UPDATE pipelines SET trusted = true WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(infra)?;
        Ok(())
    }

    async fn is_trusted(&self, id: Uuid) -> Result<bool, DomainError> {
        let trusted: Option<bool> =
            sqlx::query_scalar("SELECT trusted FROM pipelines WHERE id = $1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(infra)?;
        Ok(trusted.unwrap_or(false))
    }

    async fn variables(&self, id: Uuid) -> Result<BTreeMap<String, String>, DomainError> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT key, value FROM pipeline_variables WHERE pipeline_id = $1")
                .bind(id)
                .fetch_all(&self.pool)
                .await
                .map_err(infra)?;
        Ok(rows.into_iter().collect())
    }

    async fn count_active(&self, repository_id: Uuid) -> Result<i64, DomainError> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM pipelines WHERE repository_id = $1 AND status IN ('pending', 'running')",
        )
        .bind(repository_id)
        .fetch_one(&self.pool)
        .await
        .map_err(infra)
    }

    async fn count_created_since(
        &self,
        since: chrono::DateTime<chrono::Utc>,
    ) -> Result<i64, DomainError> {
        sqlx::query_scalar!(
            "SELECT COUNT(*) FROM pipelines WHERE created_at >= $1",
            since
        )
        .fetch_one(&self.pool)
        .await
        .map(|count| count.unwrap_or(0))
        .map_err(infra)
    }

    async fn list_for_merge_request(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<Pipeline>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT * FROM pipelines WHERE merge_request_id = $1 ORDER BY created_at DESC, id",
        )
        .bind(merge_request_id)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(Pipeline::try_from).collect()
    }

    async fn latest_for_merge_requests(
        &self,
        merge_request_ids: &[Uuid],
    ) -> Result<Vec<Pipeline>, DomainError> {
        // Of the pipelines of its newest source commit, the newest of each workflow, the worst one says how the merge
        // request is.
        let rows: Vec<Row> = sqlx::query_as(
            "WITH newest AS ( \
                 SELECT DISTINCT ON (merge_request_id) merge_request_id, source_sha FROM pipelines \
                 WHERE merge_request_id = ANY($1) ORDER BY merge_request_id, created_at DESC, id \
             ), per_workflow AS ( \
                 SELECT DISTINCT ON (p.merge_request_id, p.workflow) p.* FROM pipelines p \
                 JOIN newest n ON n.merge_request_id = p.merge_request_id AND n.source_sha = p.source_sha \
                 ORDER BY p.merge_request_id, p.workflow, p.created_at DESC, p.id \
             ) \
             SELECT DISTINCT ON (p.merge_request_id) p.* FROM per_workflow p \
             ORDER BY p.merge_request_id, \
                 CASE p.status WHEN 'failed' THEN 0 WHEN 'canceled' THEN 1 WHEN 'running' THEN 2 WHEN 'pending' THEN 3 ELSE 4 END, \
                 p.created_at DESC, p.id",
        )
        .bind(merge_request_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(Pipeline::try_from).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::test_support::seed_owned_repository;
    use ferrisgit_domain::user::{NewUser, UserRepositoryPort};

    async fn seed_repository(pool: &PgPool) -> (Uuid, Uuid) {
        seed_owned_repository(pool, "florian").await
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn creating_then_finding_a_pipeline_returns_it(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);
        let created = store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "abc123".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();

        let found = store.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(found.commit_sha, "abc123");
        assert_eq!(found.status, PipelineStatus::Pending);

        assert_eq!(store.count_active(repository_id).await.unwrap(), 1);
        assert_eq!(store.count_active(Uuid::new_v4()).await.unwrap(), 0);
        store
            .update_status(created.id, PipelineStatus::Success)
            .await
            .unwrap();
        assert_eq!(store.count_active(repository_id).await.unwrap(), 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_pipeline_keeps_the_ref_it_was_created_for_failed_or_not(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);
        for git_ref in [
            Some(PipelineRef::Branch("release/1.0".to_string())),
            Some(PipelineRef::Tag("v1.0".to_string())),
            None,
        ] {
            let new = || NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "abc123".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: git_ref.clone(),
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            };
            let created = store.create(new()).await.unwrap();
            let failed = store.create_failed(new(), "bad file").await.unwrap();
            for id in [created.id, failed.id] {
                let found = store.find_by_id(id).await.unwrap().unwrap();
                assert_eq!(found.git_ref, git_ref);
            }
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_status_persists(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);
        let created = store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "abc123".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();

        store
            .update_status(created.id, PipelineStatus::Running)
            .await
            .unwrap();

        let found = store.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(found.status, PipelineStatus::Running);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_terminal_status_stamps_finished_at_and_a_non_terminal_one_does_not(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);
        let created = store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "abc123".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();

        store
            .update_status(created.id, PipelineStatus::Running)
            .await
            .unwrap();
        assert!(
            store
                .find_by_id(created.id)
                .await
                .unwrap()
                .unwrap()
                .finished_at
                .is_none()
        );

        store
            .update_status(created.id, PipelineStatus::Success)
            .await
            .unwrap();
        assert!(
            store
                .find_by_id(created.id)
                .await
                .unwrap()
                .unwrap()
                .finished_at
                .is_some()
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_for_repository_returns_only_that_repositorys_pipelines(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);
        store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "a".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();
        store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "b".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();

        let pipelines = store
            .list_for_repository(repository_id, Page::default())
            .await
            .unwrap();
        assert_eq!(pipelines.len(), 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn creating_a_pipeline_persists_and_returns_its_execution_engine(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);

        let created = store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "abc".to_string(),
                execution_engine: ExecutionEngine::Kubernetes,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();
        assert_eq!(created.execution_engine, ExecutionEngine::Kubernetes);

        let found = store.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(
            found.execution_engine,
            ExecutionEngine::Kubernetes,
            "execution_engine must round-trip through the database, not just the in-memory return value"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn triggered_by_round_trips_through_the_database(pool: PgPool) {
        let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
        let pusher_id = users
            .create(NewUser {
                username: "pusher".to_string(),
                email: "p@example.com".to_string(),
                password_hash: "h".to_string(),
                is_admin: false,
            })
            .await
            .unwrap()
            .id;
        let (_, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);

        let created = store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "abc".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: pusher_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();

        assert_eq!(created.triggered_by, pusher_id);
        let found = store.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(found.triggered_by, pusher_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn count_created_since_excludes_pipelines_created_before_the_cutoff(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);
        let old = store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "old".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();

        // Real gap between the two created_at values: sub-millisecond inserts would make the cutoff ambiguous.
        std::thread::sleep(std::time::Duration::from_millis(5));

        store
            .create(NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "new".to_string(),
                execution_engine: ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap();

        let cutoff = old.created_at + chrono::Duration::milliseconds(1);

        let count = store.count_created_since(cutoff).await.unwrap();
        assert_eq!(count, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_failed_pipeline_is_created_finished_with_its_error(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);

        let created = store
            .create_failed(
                NewPipeline {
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
                },
                "invalid YAML: boom",
            )
            .await
            .unwrap();
        assert_eq!(created.status, PipelineStatus::Failed);

        let found = store.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(found.status, PipelineStatus::Failed);
        assert_eq!(found.error.as_deref(), Some("invalid YAML: boom"));
        assert!(found.finished_at.is_some());
        let listed = store
            .list_for_repository(repository_id, Page::default())
            .await
            .unwrap();
        assert_eq!(listed[0].error.as_deref(), Some("invalid YAML: boom"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_regular_pipeline_has_no_error(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);
        let created = store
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
            .unwrap();
        assert!(created.error.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn mark_running_only_moves_a_pending_pipeline(pool: PgPool) {
        let (owner_id, repository_id) = seed_repository(&pool).await;
        let store = PostgresPipelineStore::new(pool);
        let created = store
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
            .unwrap();

        assert!(store.mark_running(created.id).await.unwrap());
        assert_eq!(
            store.find_by_id(created.id).await.unwrap().unwrap().status,
            PipelineStatus::Running
        );
        assert!(
            !store.mark_running(created.id).await.unwrap(),
            "already running: nothing to announce"
        );

        store
            .update_status(created.id, PipelineStatus::Canceled)
            .await
            .unwrap();
        assert!(!store.mark_running(created.id).await.unwrap());
        assert_eq!(
            store.find_by_id(created.id).await.unwrap().unwrap().status,
            PipelineStatus::Canceled,
            "a finished pipeline must not be brought back to running"
        );
    }
}
