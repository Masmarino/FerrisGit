use crate::error::infra;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job_reports::{
    JobReport, JobReportStorePort, JobTokenPort, ReportEncoding, ReportFormat, SavedReport,
};
use sqlx::PgPool;
use uuid::Uuid;

pub struct PostgresJobReportStore {
    pool: PgPool,
}

impl PostgresJobReportStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// The columns of a report, in the order its row reads them. A macro, so that queries stay static strings.
macro_rules! columns {
    () => {
        "id, job_id, pipeline_id, repository_id, format, name, encoding, disk_path, size_bytes, created_at"
    };
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    job_id: Uuid,
    pipeline_id: Uuid,
    repository_id: Uuid,
    format: String,
    name: String,
    encoding: String,
    disk_path: String,
    size_bytes: i64,
    created_at: DateTime<Utc>,
}

impl TryFrom<Row> for JobReport {
    type Error = DomainError;

    fn try_from(row: Row) -> Result<Self, DomainError> {
        let encoding = ReportEncoding::parse(&row.encoding).ok_or_else(|| {
            DomainError::Infrastructure(format!("unknown report encoding '{}'", row.encoding))
        })?;
        Ok(Self {
            id: row.id,
            job_id: row.job_id,
            pipeline_id: row.pipeline_id,
            repository_id: row.repository_id,
            format: ReportFormat::parse(&row.format)?,
            name: row.name,
            encoding,
            disk_path: row.disk_path,
            size_bytes: row.size_bytes,
            created_at: row.created_at,
        })
    }
}

#[derive(sqlx::FromRow)]
struct SavedRow {
    #[sqlx(flatten)]
    row: Row,
    replaced_disk_path: Option<String>,
}

#[async_trait]
impl JobReportStorePort for PostgresJobReportStore {
    async fn save(&self, report: &JobReport) -> Result<SavedReport, DomainError> {
        // The earlier report of the same job, format and name keeps its id; its file is handed back to be deleted.
        let saved: SavedRow = sqlx::query_as(concat!(
            "WITH earlier AS ( \
                 SELECT disk_path FROM job_reports WHERE job_id = $2 AND format = $5 AND name = $6 \
             ) \
             INSERT INTO job_reports (",
            columns!(),
            ") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (job_id, format, name) DO UPDATE SET encoding = EXCLUDED.encoding, \
                 disk_path = EXCLUDED.disk_path, size_bytes = EXCLUDED.size_bytes, created_at = EXCLUDED.created_at \
             RETURNING ",
            columns!(),
            ", (SELECT disk_path FROM earlier) AS replaced_disk_path"
        ))
        .bind(report.id)
        .bind(report.job_id)
        .bind(report.pipeline_id)
        .bind(report.repository_id)
        .bind(report.format.as_str())
        .bind(&report.name)
        .bind(report.encoding.as_str())
        .bind(&report.disk_path)
        .bind(report.size_bytes)
        .bind(report.created_at)
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?;
        Ok(SavedReport {
            report: saved.row.try_into()?,
            replaced_disk_path: saved.replaced_disk_path,
        })
    }

    async fn find(&self, id: Uuid) -> Result<Option<JobReport>, DomainError> {
        let row: Option<Row> = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM job_reports WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        row.map(JobReport::try_from).transpose()
    }

    async fn list_for_pipeline(&self, pipeline_id: Uuid) -> Result<Vec<JobReport>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM job_reports WHERE pipeline_id = $1 ORDER BY created_at, format, name"
        ))
        .bind(pipeline_id)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(JobReport::try_from).collect()
    }

    async fn count_for_job(&self, job_id: Uuid) -> Result<usize, DomainError> {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM job_reports WHERE job_id = $1")
            .bind(job_id)
            .fetch_one(&self.pool)
            .await
            .map_err(infra)?;
        Ok(count as usize)
    }
}

pub struct PostgresJobTokenStore {
    pool: PgPool,
}

impl PostgresJobTokenStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl JobTokenPort for PostgresJobTokenStore {
    async fn issue(&self, job_id: Uuid, token_hash: &str) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO job_tokens (job_id, token_hash) VALUES ($1, $2) \
             ON CONFLICT (job_id) DO UPDATE SET token_hash = EXCLUDED.token_hash, created_at = now()",
        )
        .bind(job_id)
        .bind(token_hash)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn unfinished_job(&self, token_hash: &str) -> Result<Option<Uuid>, DomainError> {
        sqlx::query_scalar(
            "SELECT t.job_id FROM job_tokens t JOIN jobs j ON j.id = t.job_id \
             WHERE t.token_hash = $1 AND j.status IN ('pending', 'running')",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::test_support::seed_owned_repository;

    async fn seed_job(pool: &PgPool, status: &str) -> (Uuid, Uuid, Uuid) {
        let (owner_id, repository_id) = seed_owned_repository(pool, "alice").await;
        let pipeline_id: Uuid = sqlx::query_scalar(
            "INSERT INTO pipelines (repository_id, commit_sha, triggered_by) VALUES ($1, 'abc', $2) RETURNING id",
        )
        .bind(repository_id)
        .bind(owner_id)
        .fetch_one(pool)
        .await
        .unwrap();
        let job_id = sqlx::query_scalar(
            "INSERT INTO jobs (pipeline_id, stage, name, image, script, status) VALUES ($1, 'test', 'unit', 'alpine', '[]', $2) RETURNING id",
        )
        .bind(pipeline_id)
        .bind(status)
        .fetch_one(pool)
        .await
        .unwrap();
        (job_id, pipeline_id, repository_id)
    }

    fn report(job_id: Uuid, pipeline_id: Uuid, repository_id: Uuid, name: &str) -> JobReport {
        let id = Uuid::new_v4();
        JobReport {
            id,
            job_id,
            pipeline_id,
            repository_id,
            format: ReportFormat::Junit,
            name: name.to_string(),
            encoding: ReportEncoding::Xml,
            disk_path: format!("job-reports/{repository_id}/{id}.xml"),
            size_bytes: 10,
            created_at: Utc::now(),
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_report_of_the_same_format_and_name_replaces_the_earlier_one(pool: PgPool) {
        let store = PostgresJobReportStore::new(pool.clone());
        let (job, pipeline, repository) = seed_job(&pool, "running").await;

        let first = report(job, pipeline, repository, "unit");
        let saved = store.save(&first).await.unwrap();
        assert_eq!(saved.report, {
            let mut kept = first.clone();
            kept.created_at = saved.report.created_at;
            kept
        });
        assert_eq!(saved.replaced_disk_path, None);

        let mut second = report(job, pipeline, repository, "unit");
        second.size_bytes = 20;
        let replaced = store.save(&second).await.unwrap();
        assert_eq!(
            replaced.report.id, first.id,
            "the earlier report keeps its id"
        );
        assert_eq!(replaced.report.disk_path, second.disk_path);
        assert_eq!(replaced.report.size_bytes, 20);
        assert_eq!(replaced.replaced_disk_path, Some(first.disk_path.clone()));

        store
            .save(&report(job, pipeline, repository, "e2e"))
            .await
            .unwrap();
        assert_eq!(store.count_for_job(job).await.unwrap(), 2);
        let listed = store.list_for_pipeline(pipeline).await.unwrap();
        assert_eq!(
            listed.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["unit", "e2e"]
        );
        assert_eq!(store.find(first.id).await.unwrap().unwrap().size_bytes, 20);
        assert_eq!(store.find(Uuid::new_v4()).await.unwrap(), None);
        assert!(
            store
                .list_for_pipeline(Uuid::new_v4())
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_job_token_names_its_job_until_the_job_ends(pool: PgPool) {
        let store = PostgresJobTokenStore::new(pool.clone());
        let (job, _, _) = seed_job(&pool, "running").await;
        store.issue(job, "first").await.unwrap();
        store.issue(job, "second").await.unwrap();

        assert_eq!(store.unfinished_job("first").await.unwrap(), None);
        assert_eq!(store.unfinished_job("second").await.unwrap(), Some(job));

        sqlx::query("UPDATE jobs SET status = 'failed', finished_at = now() WHERE id = $1")
            .bind(job)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(store.unfinished_job("second").await.unwrap(), None);
    }
}
