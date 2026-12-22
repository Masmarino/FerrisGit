use crate::error::infra;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job_artifacts::{JobArtifact, JobArtifactStorePort};
use sqlx::PgPool;
use uuid::Uuid;

pub struct PostgresJobArtifactStore {
    pool: PgPool,
}

impl PostgresJobArtifactStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    job_id: Uuid,
    repository_id: Uuid,
    disk_path: String,
    size_bytes: i64,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

impl From<Row> for JobArtifact {
    fn from(row: Row) -> Self {
        Self {
            job_id: row.job_id,
            repository_id: row.repository_id,
            disk_path: row.disk_path,
            size_bytes: row.size_bytes,
            created_at: row.created_at,
            expires_at: row.expires_at,
        }
    }
}

#[async_trait]
impl JobArtifactStorePort for PostgresJobArtifactStore {
    async fn save(&self, artifact: &JobArtifact) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO job_artifacts (job_id, repository_id, disk_path, size_bytes, created_at, expires_at) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (job_id) DO UPDATE SET disk_path = EXCLUDED.disk_path, size_bytes = EXCLUDED.size_bytes, \
             created_at = EXCLUDED.created_at, expires_at = EXCLUDED.expires_at",
        )
        .bind(artifact.job_id)
        .bind(artifact.repository_id)
        .bind(&artifact.disk_path)
        .bind(artifact.size_bytes)
        .bind(artifact.created_at)
        .bind(artifact.expires_at)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn find(&self, job_id: Uuid) -> Result<Option<JobArtifact>, DomainError> {
        let row: Option<Row> = sqlx::query_as("SELECT * FROM job_artifacts WHERE job_id = $1")
            .bind(job_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?;
        Ok(row.map(JobArtifact::from))
    }

    async fn list_for_jobs(&self, job_ids: &[Uuid]) -> Result<Vec<JobArtifact>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as("SELECT * FROM job_artifacts WHERE job_id = ANY($1)")
            .bind(job_ids)
            .fetch_all(&self.pool)
            .await
            .map_err(infra)?;
        Ok(rows.into_iter().map(JobArtifact::from).collect())
    }

    async fn take_expired(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<JobArtifact>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(
            "DELETE FROM job_artifacts WHERE job_id IN \
             (SELECT job_id FROM job_artifacts WHERE expires_at <= $1 ORDER BY expires_at LIMIT $2 FOR UPDATE SKIP LOCKED) \
             RETURNING *",
        )
        .bind(now)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(rows.into_iter().map(JobArtifact::from).collect())
    }
}
