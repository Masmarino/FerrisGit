use crate::error::infra;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::runner::{
    NewRunner, Runner, RunnerAudience, RunnerChanges, RunnerExecutor, RunnerRepositoryPort,
    RunnerScope, RunnerScopeSettingsPort,
};
use sqlx::PgPool;
use uuid::Uuid;

pub struct PostgresRunnerRepository {
    pool: PgPool,
}

impl PostgresRunnerRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct Row {
    id: Uuid,
    name: String,
    token_hash: String,
    tags: Vec<String>,
    last_heartbeat_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    executor: Option<String>,
    group_id: Option<Uuid>,
    repository_id: Option<Uuid>,
    user_id: Option<Uuid>,
}

impl From<Row> for Runner {
    fn from(row: Row) -> Self {
        Runner {
            // A constraint only lets known values in.
            executor: row
                .executor
                .and_then(|value| RunnerExecutor::parse(&value).ok()),
            id: row.id,
            name: row.name,
            token_hash: row.token_hash,
            tags: row.tags,
            scope: scope_from(row.group_id, row.repository_id, row.user_id),
            last_heartbeat_at: row.last_heartbeat_at,
            created_at: row.created_at,
        }
    }
}

/// The scope held by the three columns, of which a constraint lets one at most be set.
pub(crate) fn scope_from(
    group_id: Option<Uuid>,
    repository_id: Option<Uuid>,
    user_id: Option<Uuid>,
) -> RunnerScope {
    match (group_id, repository_id, user_id) {
        (Some(id), _, _) => RunnerScope::Group(id),
        (_, Some(id), _) => RunnerScope::Repository(id),
        (_, _, Some(id)) => RunnerScope::User(id),
        (None, None, None) => RunnerScope::Instance,
    }
}

/// `(group_id, repository_id, user_id)`, as the tables hold a scope.
fn scope_columns(scope: RunnerScope) -> (Option<Uuid>, Option<Uuid>, Option<Uuid>) {
    match scope {
        RunnerScope::Instance => (None, None, None),
        RunnerScope::Group(id) => (Some(id), None, None),
        RunnerScope::Repository(id) => (None, Some(id), None),
        RunnerScope::User(id) => (None, None, Some(id)),
    }
}

/// Who serves each of these repositories. The ones that don't exist are left out.
pub(crate) async fn runner_audiences(
    pool: &PgPool,
    repository_ids: &[Uuid],
) -> Result<Vec<RunnerAudience>, DomainError> {
    let rows = sqlx::query!(
        r#"
        WITH RECURSIVE chain AS (
            SELECT r.id AS repository_id, r.group_id, 0 AS depth
            FROM repositories r WHERE r.id = ANY($1) AND r.group_id IS NOT NULL
            UNION ALL
            SELECT c.repository_id, g.parent_group_id, c.depth + 1
            FROM chain c JOIN groups g ON g.id = c.group_id WHERE g.parent_group_id IS NOT NULL
        )
        SELECT r.id,
               CASE WHEN r.group_id IS NULL THEN r.owner_id END AS owner_id,
               ARRAY(SELECT c.group_id FROM chain c WHERE c.repository_id = r.id ORDER BY c.depth) AS "group_ids!: Vec<Uuid>",
               EXISTS (SELECT 1 FROM repositories_with_own_runners_only o WHERE o.repository_id = r.id) AS "own_runners_only!"
        FROM repositories r WHERE r.id = ANY($1)
        "#,
        repository_ids
    )
    .fetch_all(pool)
    .await
    .map_err(infra)?;
    Ok(rows
        .into_iter()
        .map(|row| RunnerAudience {
            repository_id: row.id,
            owner_id: row.owner_id,
            group_ids: row.group_ids,
            own_runners_only: row.own_runners_only,
        })
        .collect())
}

#[async_trait]
impl RunnerRepositoryPort for PostgresRunnerRepository {
    async fn create(&self, new_runner: NewRunner) -> Result<Runner, DomainError> {
        let (group_id, repository_id, user_id) = scope_columns(new_runner.scope);
        sqlx::query_as!(
            Row,
            "INSERT INTO runners (name, token_hash, tags, group_id, repository_id, user_id) VALUES ($1, $2, $3, $4, $5, $6) RETURNING *",
            new_runner.name,
            new_runner.token_hash,
            &new_runner.tags,
            group_id,
            repository_id,
            user_id
        )
        .fetch_one(&self.pool)
        .await
        .map(Runner::from)
        .map_err(infra)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Runner>, DomainError> {
        sqlx::query_as!(Row, "SELECT * FROM runners WHERE id = $1", id)
            .fetch_optional(&self.pool)
            .await
            .map(|row| row.map(Runner::from))
            .map_err(infra)
    }

    async fn find_by_token_hash(&self, token_hash: &str) -> Result<Option<Runner>, DomainError> {
        sqlx::query_as!(
            Row,
            "SELECT * FROM runners WHERE token_hash = $1",
            token_hash
        )
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(Runner::from))
        .map_err(infra)
    }

    async fn list(&self) -> Result<Vec<Runner>, DomainError> {
        sqlx::query_as!(Row, "SELECT * FROM runners ORDER BY created_at DESC")
            .fetch_all(&self.pool)
            .await
            .map(|rows| rows.into_iter().map(Runner::from).collect())
            .map_err(infra)
    }

    async fn list_in(&self, scope: RunnerScope) -> Result<Vec<Runner>, DomainError> {
        let (group_id, repository_id, user_id) = scope_columns(scope);
        sqlx::query_as!(
            Row,
            "SELECT * FROM runners \
             WHERE group_id IS NOT DISTINCT FROM $1 AND repository_id IS NOT DISTINCT FROM $2 AND user_id IS NOT DISTINCT FROM $3 \
             ORDER BY created_at DESC",
            group_id,
            repository_id,
            user_id
        )
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(Runner::from).collect())
        .map_err(infra)
    }

    async fn update(
        &self,
        id: Uuid,
        changes: &RunnerChanges,
    ) -> Result<Option<Runner>, DomainError> {
        sqlx::query_as!(
            Row,
            "UPDATE runners SET name = COALESCE($2, name), tags = COALESCE($3, tags) WHERE id = $1 RETURNING *",
            id,
            changes.name.as_deref(),
            changes.tags.as_deref()
        )
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(Runner::from))
        .map_err(infra)
    }

    async fn touch_heartbeat(&self, id: Uuid) -> Result<(), DomainError> {
        sqlx::query!(
            "UPDATE runners SET last_heartbeat_at = now() WHERE id = $1",
            id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn set_executor(&self, id: Uuid, executor: RunnerExecutor) -> Result<(), DomainError> {
        sqlx::query!(
            "UPDATE runners SET executor = $2 WHERE id = $1",
            id,
            executor.as_str()
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<(), DomainError> {
        sqlx::query!("DELETE FROM runners WHERE id = $1", id)
            .execute(&self.pool)
            .await
            .map_err(infra)?;
        Ok(())
    }

    async fn audience_of(
        &self,
        repository_id: Uuid,
    ) -> Result<Option<RunnerAudience>, DomainError> {
        Ok(runner_audiences(&self.pool, &[repository_id]).await?.pop())
    }
}

#[async_trait]
impl RunnerScopeSettingsPort for PostgresRunnerRepository {
    async fn has_registration_token(&self, scope: RunnerScope) -> Result<bool, DomainError> {
        let (group_id, repository_id, user_id) = scope_columns(scope);
        sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM runner_registration_tokens WHERE group_id = $1 OR repository_id = $2 OR user_id = $3) AS "exists!""#,
            group_id,
            repository_id,
            user_id
        )
        .fetch_one(&self.pool)
        .await
        .map_err(infra)
    }

    async fn set_registration_token(
        &self,
        scope: RunnerScope,
        token_hash: &str,
    ) -> Result<(), DomainError> {
        let (group_id, repository_id, user_id) = scope_columns(scope);
        let mut tx = self.pool.begin().await.map_err(infra)?;
        sqlx::query!(
            "DELETE FROM runner_registration_tokens WHERE group_id = $1 OR repository_id = $2 OR user_id = $3",
            group_id,
            repository_id,
            user_id
        )
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        sqlx::query!(
            "INSERT INTO runner_registration_tokens (group_id, repository_id, user_id, token_hash) VALUES ($1, $2, $3, $4)",
            group_id,
            repository_id,
            user_id,
            token_hash
        )
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        tx.commit().await.map_err(infra)
    }

    async fn remove_registration_token(&self, scope: RunnerScope) -> Result<(), DomainError> {
        let (group_id, repository_id, user_id) = scope_columns(scope);
        sqlx::query!(
            "DELETE FROM runner_registration_tokens WHERE group_id = $1 OR repository_id = $2 OR user_id = $3",
            group_id,
            repository_id,
            user_id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn scope_of_registration_token(
        &self,
        token_hash: &str,
    ) -> Result<Option<RunnerScope>, DomainError> {
        let row = sqlx::query!(
            "SELECT group_id, repository_id, user_id FROM runner_registration_tokens WHERE token_hash = $1",
            token_hash
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        Ok(row.map(|r| scope_from(r.group_id, r.repository_id, r.user_id)))
    }

    async fn set_own_runners_only(
        &self,
        repository_id: Uuid,
        own_runners_only: bool,
    ) -> Result<(), DomainError> {
        if own_runners_only {
            sqlx::query!(
                "INSERT INTO repositories_with_own_runners_only (repository_id) VALUES ($1) ON CONFLICT DO NOTHING",
                repository_id
            )
            .execute(&self.pool)
            .await
        } else {
            sqlx::query!(
                "DELETE FROM repositories_with_own_runners_only WHERE repository_id = $1",
                repository_id
            )
            .execute(&self.pool)
            .await
        }
        .map_err(infra)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrisgit_domain::job::JobStorePort;
    use ferrisgit_domain::pipeline::PipelineStorePort;
    use ferrisgit_domain::repository::RepositoryStorePort;
    use ferrisgit_domain::user::UserRepositoryPort;

    #[sqlx::test(migrations = "../../migrations")]
    async fn creating_then_finding_a_runner_by_token_hash_returns_it(pool: PgPool) {
        let repo = PostgresRunnerRepository::new(pool);
        let created = repo
            .create(NewRunner {
                name: "vps-1".to_string(),
                token_hash: "abchash".to_string(),
                tags: vec!["docker".to_string()],
                scope: RunnerScope::Instance,
            })
            .await
            .unwrap();

        let found = repo.find_by_token_hash("abchash").await.unwrap().unwrap();
        assert_eq!(found.id, created.id);
        assert_eq!(found.tags, vec!["docker".to_string()]);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn touch_heartbeat_sets_last_heartbeat_at(pool: PgPool) {
        let repo = PostgresRunnerRepository::new(pool);
        let created = repo
            .create(NewRunner {
                name: "vps-1".to_string(),
                token_hash: "h".to_string(),
                tags: vec![],
                scope: RunnerScope::Instance,
            })
            .await
            .unwrap();
        assert!(created.last_heartbeat_at.is_none());

        repo.touch_heartbeat(created.id).await.unwrap();

        let found = repo.find_by_token_hash("h").await.unwrap().unwrap();
        assert!(found.last_heartbeat_at.is_some());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_runner_revokes_its_token(pool: PgPool) {
        let repo = PostgresRunnerRepository::new(pool);
        let created = repo
            .create(NewRunner {
                name: "vps-1".to_string(),
                token_hash: "h".to_string(),
                tags: vec![],
                scope: RunnerScope::Instance,
            })
            .await
            .unwrap();

        repo.delete(created.id).await.unwrap();

        assert!(
            repo.find_by_token_hash("h").await.unwrap().is_none(),
            "a revoked runner's token must no longer authenticate"
        );
        assert!(repo.list().await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_runner_that_does_not_exist_is_not_an_error(pool: PgPool) {
        let repo = PostgresRunnerRepository::new(pool);
        repo.delete(Uuid::new_v4()).await.unwrap();
    }

    /// A job claimed by a deleted runner must survive (`jobs.runner_id` is ON DELETE SET NULL).
    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_runner_nulls_the_runner_id_of_its_jobs_instead_of_deleting_them(
        pool: PgPool,
    ) {
        let users = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone());
        let owner_id = users
            .create(ferrisgit_domain::user::NewUser {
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
                ferrisgit_domain::repository::NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: ferrisgit_domain::repository::RepositoryVisibility::Private,
                },
                "path".to_string(),
            )
            .await
            .unwrap()
            .id;
        let pipelines = crate::postgres::pipeline_store::PostgresPipelineStore::new(pool.clone());
        let pipeline_id = pipelines
            .create(ferrisgit_domain::pipeline::NewPipeline {
                workflow: Default::default(),
                repository_id,
                commit_sha: "abc".to_string(),
                execution_engine: ferrisgit_domain::settings::ExecutionEngine::DockerRunners,
                triggered_by: owner_id,
                merge_request: None,
                git_ref: None,
                rerun_of: None,
                source: Default::default(),
                variables: Default::default(),
            })
            .await
            .unwrap()
            .id;

        let jobs = crate::postgres::job_store::PostgresJobStore::new(pool.clone());
        jobs.create(ferrisgit_domain::job::NewJob {
            secrets: None,
            pipeline_id,
            stage: "build".to_string(),
            name: "compile".to_string(),
            image: Some("alpine".to_string()),
            script: vec!["echo hi".to_string()],
            variables: Default::default(),
            needs: vec![],
            tags: vec![],
            cache: vec![],
            artifacts: None,
            manual: false,
            started_by: None,
        })
        .await
        .unwrap();

        let repo = PostgresRunnerRepository::new(pool);
        let runner = repo
            .create(NewRunner {
                name: "vps-1".to_string(),
                token_hash: "h".to_string(),
                tags: vec![],
                scope: RunnerScope::Instance,
            })
            .await
            .unwrap();
        let claimed = jobs.claim_next(runner.id, &[]).await.unwrap().unwrap();
        assert_eq!(claimed.status, ferrisgit_domain::job::JobStatus::Running);
        assert_eq!(claimed.runner_id, Some(runner.id));

        // What the delete use case does first: release the claim, so the job is claimable again instead of
        // stranded running with a null runner.
        assert_eq!(jobs.release_jobs_claimed_by(runner.id).await.unwrap(), 1);
        repo.delete(runner.id).await.unwrap();

        let after = jobs
            .find_by_id(claimed.id)
            .await
            .unwrap()
            .expect("ON DELETE SET NULL must keep the job row, not cascade-delete it");
        assert_eq!(after.runner_id, None);
        assert_eq!(after.status, ferrisgit_domain::job::JobStatus::Pending);

        let other_runner = repo
            .create(NewRunner {
                name: "vps-2".to_string(),
                token_hash: "h2".to_string(),
                tags: vec![],
                scope: RunnerScope::Instance,
            })
            .await
            .unwrap();
        let reclaimed = jobs
            .claim_next(other_runner.id, &[])
            .await
            .unwrap()
            .expect("the released job must be claimable by another runner");
        assert_eq!(reclaimed.id, claimed.id);
    }

    /// Order matters: after the delete the FK has already nulled `runner_id`, so `release_jobs_claimed_by` would
    /// match nothing. That's why the use case releases first.
    #[sqlx::test(migrations = "../../migrations")]
    async fn release_jobs_claimed_by_only_touches_running_jobs_of_that_runner(pool: PgPool) {
        let jobs = crate::postgres::job_store::PostgresJobStore::new(pool.clone());
        let repo = PostgresRunnerRepository::new(pool);
        let runner = repo
            .create(NewRunner {
                name: "vps-1".to_string(),
                token_hash: "h".to_string(),
                tags: vec![],
                scope: RunnerScope::Instance,
            })
            .await
            .unwrap();

        assert_eq!(
            jobs.release_jobs_claimed_by(runner.id).await.unwrap(),
            0,
            "a runner with no claimed jobs releases nothing"
        );
    }

    /// `florian`, their group `acme`, its subgroup `acme/backend`, and the repository `acme/backend/hello`.
    async fn seed_group_repository(pool: &PgPool) -> (Uuid, Uuid, Uuid, Uuid) {
        use ferrisgit_domain::group::{GroupStorePort, NewGroup};
        let owner_id = crate::postgres::user_repository::PostgresUserRepository::new(pool.clone())
            .create(ferrisgit_domain::user::NewUser {
                username: "florian".to_string(),
                email: "f@example.com".to_string(),
                password_hash: "h".to_string(),
                is_admin: false,
            })
            .await
            .unwrap()
            .id;
        let groups = crate::postgres::group_store::PostgresGroupStore::new(pool.clone());
        let mut parent = None;
        let mut ids = Vec::new();
        for name in ["acme", "backend"] {
            let group = groups
                .create(NewGroup {
                    parent_group_id: parent,
                    name: name.to_string(),
                    description: String::new(),
                    created_by: owner_id,
                })
                .await
                .unwrap();
            parent = Some(group.id);
            ids.push(group.id);
        }
        let repository_id =
            crate::postgres::repository_store::PostgresRepositoryStore::new(pool.clone())
                .create(
                    ferrisgit_domain::repository::NewRepository {
                        owner_id,
                        name: "hello".to_string(),
                        group_id: parent,
                        description: String::new(),
                        visibility: ferrisgit_domain::repository::RepositoryVisibility::Private,
                    },
                    "path".to_string(),
                )
                .await
                .unwrap()
                .id;
        (owner_id, ids[0], ids[1], repository_id)
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_group_repositorys_audience_goes_up_its_groups_and_leaves_its_creator_out(
        pool: PgPool,
    ) {
        let (_, acme, backend, repository_id) = seed_group_repository(&pool).await;
        let repo = PostgresRunnerRepository::new(pool);

        let audience = repo.audience_of(repository_id).await.unwrap().unwrap();
        assert_eq!(audience.owner_id, None);
        assert_eq!(audience.group_ids, [backend, acme], "nearest first");
        assert!(!audience.own_runners_only);

        for only in [true, true, false, false] {
            repo.set_own_runners_only(repository_id, only)
                .await
                .unwrap();
            let audience = repo.audience_of(repository_id).await.unwrap().unwrap();
            assert_eq!(audience.own_runners_only, only);
        }
        assert!(repo.audience_of(Uuid::new_v4()).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn each_scope_has_its_own_runners_and_registration_token(pool: PgPool) {
        let (user, acme, backend, repository_id) = seed_group_repository(&pool).await;
        let repo = PostgresRunnerRepository::new(pool.clone());
        let scopes = [
            RunnerScope::User(user),
            RunnerScope::Group(acme),
            RunnerScope::Group(backend),
            RunnerScope::Repository(repository_id),
        ];
        for (index, scope) in scopes.into_iter().enumerate() {
            repo.create(NewRunner {
                name: format!("runner-{index}"),
                token_hash: format!("hash-{index}"),
                tags: vec![],
                scope,
            })
            .await
            .unwrap();
            assert!(!repo.has_registration_token(scope).await.unwrap());
            for hash in [format!("old-{index}"), format!("new-{index}")] {
                repo.set_registration_token(scope, &hash).await.unwrap();
            }
        }
        for (index, scope) in scopes.into_iter().enumerate() {
            let listed = repo.list_in(scope).await.unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].name, format!("runner-{index}"));
            assert_eq!(listed[0].scope, scope);
            let scope_of =
                async |hash: String| repo.scope_of_registration_token(&hash).await.unwrap();
            assert_eq!(scope_of(format!("old-{index}")).await, None);
            assert_eq!(scope_of(format!("new-{index}")).await, Some(scope));
        }
        assert!(
            repo.list_in(RunnerScope::Instance)
                .await
                .unwrap()
                .is_empty()
        );

        repo.remove_registration_token(scopes[0]).await.unwrap();
        assert!(!repo.has_registration_token(scopes[0]).await.unwrap());
        assert!(repo.has_registration_token(scopes[1]).await.unwrap());

        // Gone with its scope.
        sqlx::query("DELETE FROM repositories WHERE id = $1")
            .bind(repository_id)
            .execute(&pool)
            .await
            .unwrap();
        assert!(repo.list_in(scopes[3]).await.unwrap().is_empty());
        assert_eq!(
            repo.scope_of_registration_token("new-3").await.unwrap(),
            None
        );
    }
}
