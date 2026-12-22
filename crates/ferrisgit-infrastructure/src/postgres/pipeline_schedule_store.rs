use std::collections::{BTreeMap, HashMap};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::pipeline_schedule::{
    CronSchedule, PipelineSchedule, PipelineScheduleFields, PipelineScheduleStorePort,
};
use sqlx::PgPool;
use sqlx::types::Json;
use uuid::Uuid;

use crate::error::infra;

pub struct PostgresPipelineScheduleStore {
    pool: PgPool,
}

impl PostgresPipelineScheduleStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

// Runtime queries, as for pipelines: the offline cache doesn't have to follow each new column.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    repository_id: Uuid,
    description: String,
    cron: String,
    timezone: String,
    branch: String,
    workflow: Option<String>,
    variables: Json<BTreeMap<String, String>>,
    active: bool,
    owner_id: Option<Uuid>,
    next_run_at: Option<DateTime<Utc>>,
    last_run_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    last_pipeline_id: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<Row> for PipelineSchedule {
    fn from(row: Row) -> Self {
        PipelineSchedule {
            id: row.id,
            repository_id: row.repository_id,
            description: row.description,
            cron: row.cron,
            timezone: row.timezone,
            branch: row.branch,
            workflow: row.workflow,
            variables: row.variables.0,
            active: row.active,
            owner_id: row.owner_id,
            next_run_at: row.next_run_at,
            last_run_at: row.last_run_at,
            last_error: row.last_error,
            last_pipeline_id: row.last_pipeline_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[async_trait]
impl PipelineScheduleStorePort for PostgresPipelineScheduleStore {
    async fn list(&self, repository_id: Uuid) -> Result<Vec<PipelineSchedule>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT * FROM pipeline_schedules WHERE repository_id = $1 ORDER BY created_at, id",
        )
        .bind(repository_id)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn find(&self, id: Uuid) -> Result<Option<PipelineSchedule>, DomainError> {
        let row: Option<Row> = sqlx::query_as("SELECT * FROM pipeline_schedules WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?;
        Ok(row.map(Into::into))
    }

    async fn create(
        &self,
        repository_id: Uuid,
        fields: PipelineScheduleFields,
    ) -> Result<PipelineSchedule, DomainError> {
        let row: Row = sqlx::query_as(
            "INSERT INTO pipeline_schedules (repository_id, description, cron, timezone, branch, variables, active, owner_id, next_run_at, workflow) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING *",
        )
        .bind(repository_id)
        .bind(fields.description)
        .bind(fields.cron)
        .bind(fields.timezone)
        .bind(fields.branch)
        .bind(Json(fields.variables))
        .bind(fields.active)
        .bind(fields.owner_id)
        .bind(fields.next_run_at)
        .bind(fields.workflow)
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?;
        Ok(row.into())
    }

    async fn update(
        &self,
        id: Uuid,
        fields: PipelineScheduleFields,
    ) -> Result<Option<PipelineSchedule>, DomainError> {
        let row: Option<Row> = sqlx::query_as(
            "UPDATE pipeline_schedules SET description = $2, cron = $3, timezone = $4, branch = $5, variables = $6, \
             active = $7, owner_id = $8, next_run_at = $9, workflow = $10, updated_at = now() WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(fields.description)
        .bind(fields.cron)
        .bind(fields.timezone)
        .bind(fields.branch)
        .bind(Json(fields.variables))
        .bind(fields.active)
        .bind(fields.owner_id)
        .bind(fields.next_run_at)
        .bind(fields.workflow)
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        Ok(row.map(Into::into))
    }

    async fn delete(&self, id: Uuid) -> Result<bool, DomainError> {
        let result = sqlx::query("DELETE FROM pipeline_schedules WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(infra)?;
        Ok(result.rows_affected() > 0)
    }

    async fn claim_due(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<PipelineSchedule>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT * FROM pipeline_schedules WHERE active AND next_run_at <= $1 \
             ORDER BY next_run_at, id LIMIT $2 FOR UPDATE SKIP LOCKED",
        )
        .bind(now)
        .bind(limit)
        .fetch_all(&mut *tx)
        .await
        .map_err(infra)?;
        for row in &rows {
            // An expression that can't be read any more (a time zone gone from the database) stops the schedule.
            let next = CronSchedule::parse(&row.cron, &row.timezone)
                .ok()
                .and_then(|schedule| schedule.next_after(now));
            sqlx::query("UPDATE pipeline_schedules SET next_run_at = $2 WHERE id = $1")
                .bind(row.id)
                .bind(next)
                .execute(&mut *tx)
                .await
                .map_err(infra)?;
        }
        tx.commit().await.map_err(infra)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn record_run(
        &self,
        id: Uuid,
        at: DateTime<Utc>,
        outcome: Result<Uuid, String>,
    ) -> Result<(), DomainError> {
        let (pipeline_id, error) = match outcome {
            Ok(pipeline_id) => (Some(pipeline_id), None),
            Err(error) => (None, Some(error)),
        };
        // A run that started nothing keeps the last pipeline it did start.
        sqlx::query(
            "UPDATE pipeline_schedules SET last_run_at = $2, last_error = $3, \
             last_pipeline_id = COALESCE($4, last_pipeline_id) WHERE id = $1",
        )
        .bind(id)
        .bind(at)
        .bind(error)
        .bind(pipeline_id)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn descriptions(&self, ids: &[Uuid]) -> Result<HashMap<Uuid, String>, DomainError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT id, description FROM pipeline_schedules WHERE id = ANY($1)")
                .bind(ids)
                .fetch_all(&self.pool)
                .await
                .map_err(infra)?;
        Ok(rows.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::test_support::{micros, seed_owned_repository};

    fn at(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339).unwrap().to_utc()
    }

    fn fields(owner_id: Uuid, next_run_at: Option<DateTime<Utc>>) -> PipelineScheduleFields {
        PipelineScheduleFields {
            workflow: Default::default(),
            description: "Nightly".to_string(),
            cron: "0 2 * * *".to_string(),
            timezone: "UTC".to_string(),
            branch: "main".to_string(),
            variables: BTreeMap::from([("SUITE".to_string(), "full".to_string())]),
            active: true,
            owner_id,
            next_run_at,
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_schedule_round_trips_and_is_listed_with_its_repository(pool: PgPool) {
        let (owner_id, repository_id) = seed_owned_repository(&pool, "florian").await;
        let store = PostgresPipelineScheduleStore::new(pool);
        let next = micros(at("2026-01-02T02:00:00Z"));

        let created = store
            .create(repository_id, fields(owner_id, Some(next)))
            .await
            .unwrap();
        assert_eq!(created.variables["SUITE"], "full");
        assert_eq!(created.next_run_at, Some(next));
        assert_eq!(created.owner_id, Some(owner_id));
        assert_eq!(store.find(created.id).await.unwrap(), Some(created.clone()));
        assert_eq!(
            store.list(repository_id).await.unwrap(),
            vec![created.clone()]
        );

        let paused = store
            .update(
                created.id,
                PipelineScheduleFields {
                    active: false,
                    next_run_at: None,
                    description: "Weekly".to_string(),
                    ..fields(owner_id, None)
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert!(!paused.active);
        assert_eq!(paused.description, "Weekly");
        assert_eq!(
            store
                .descriptions(&[created.id, Uuid::new_v4()])
                .await
                .unwrap(),
            HashMap::from([(created.id, "Weekly".to_string())])
        );

        assert!(store.delete(created.id).await.unwrap());
        assert!(!store.delete(created.id).await.unwrap());
        assert_eq!(
            store
                .update(created.id, fields(owner_id, None))
                .await
                .unwrap(),
            None
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_due_schedule_is_taken_once_and_moves_to_its_next_time(pool: PgPool) {
        let (owner_id, repository_id) = seed_owned_repository(&pool, "florian").await;
        let store = PostgresPipelineScheduleStore::new(pool);
        // Due since long ago, as after a server stopped for days.
        let due = store
            .create(
                repository_id,
                fields(owner_id, Some(at("2026-01-01T02:00:00Z"))),
            )
            .await
            .unwrap();
        let later = store
            .create(
                repository_id,
                fields(owner_id, Some(at("2026-03-01T02:00:00Z"))),
            )
            .await
            .unwrap();
        store
            .create(
                repository_id,
                PipelineScheduleFields {
                    active: false,
                    ..fields(owner_id, Some(at("2026-01-01T02:00:00Z")))
                },
            )
            .await
            .unwrap();
        let now = at("2026-02-10T12:00:00Z");

        let claimed = store.claim_due(now, 10).await.unwrap();
        assert_eq!(
            claimed.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![due.id]
        );
        assert_eq!(
            store.find(due.id).await.unwrap().unwrap().next_run_at,
            Some(at("2026-02-11T02:00:00Z")),
            "the next time after now, not the ones missed"
        );
        assert!(store.claim_due(now, 10).await.unwrap().is_empty());
        assert_eq!(
            store.find(later.id).await.unwrap().unwrap().next_run_at,
            Some(at("2026-03-01T02:00:00Z"))
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_run_records_its_pipeline_or_why_there_was_none(pool: PgPool) {
        let (owner_id, repository_id) = seed_owned_repository(&pool, "florian").await;
        let pipeline_id: Uuid = sqlx::query_scalar(
            "INSERT INTO pipelines (repository_id, commit_sha, execution_engine, triggered_by) VALUES ($1, 'abc', 'docker-runners', $2) RETURNING id",
        )
        .bind(repository_id)
        .bind(owner_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let store = PostgresPipelineScheduleStore::new(pool);
        let schedule = store
            .create(repository_id, fields(owner_id, None))
            .await
            .unwrap();
        let first = micros(at("2026-01-02T02:00:00Z"));
        let second = micros(at("2026-01-03T02:00:00Z"));

        store
            .record_run(schedule.id, first, Ok(pipeline_id))
            .await
            .unwrap();
        store
            .record_run(
                schedule.id,
                second,
                Err("branch 'main' no longer exists".into()),
            )
            .await
            .unwrap();

        let recorded = store.find(schedule.id).await.unwrap().unwrap();
        assert_eq!(recorded.last_run_at, Some(second));
        assert_eq!(
            recorded.last_error.as_deref(),
            Some("branch 'main' no longer exists")
        );
        assert_eq!(recorded.last_pipeline_id, Some(pipeline_id));
    }
}
