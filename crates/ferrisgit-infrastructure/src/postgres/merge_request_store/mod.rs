mod comments;
mod reviews;
#[cfg(test)]
mod tests;

use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::merge_request::{
    MergeRequest, MergeRequestStatus, MergeRequestStorePort, NewMergeRequest,
};
use ferrisgit_domain::text_limits::{PAGE_SIZE, Page};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::infra;

pub struct PostgresMergeRequestStore {
    pool: PgPool,
}

impl PostgresMergeRequestStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    repository_id: Uuid,
    author_id: Option<Uuid>,
    source_branch: String,
    target_branch: String,
    title: String,
    description: String,
    status: String,
    merge_commit_sha: Option<String>,
    milestone_id: Option<Uuid>,
    created_at: chrono::DateTime<chrono::Utc>,
    closed_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl TryFrom<Row> for MergeRequest {
    type Error = DomainError;

    fn try_from(row: Row) -> Result<Self, DomainError> {
        Ok(MergeRequest {
            id: row.id,
            repository_id: row.repository_id,
            author_id: row.author_id,
            source_branch: row.source_branch,
            target_branch: row.target_branch,
            title: row.title,
            description: row.description,
            status: MergeRequestStatus::parse(&row.status)?,
            merge_commit_sha: row.merge_commit_sha,
            milestone_id: row.milestone_id,
            created_at: row.created_at,
            closed_at: row.closed_at,
        })
    }
}

#[async_trait]
impl MergeRequestStorePort for PostgresMergeRequestStore {
    async fn create(&self, new_mr: NewMergeRequest) -> Result<MergeRequest, DomainError> {
        let row = sqlx::query_as!(
            Row,
            "INSERT INTO merge_requests (repository_id, author_id, source_branch, target_branch, title, description) VALUES ($1, $2, $3, $4, $5, $6) RETURNING id, repository_id, author_id, source_branch, target_branch, title, description, status, merge_commit_sha, milestone_id, created_at, closed_at",
            new_mr.repository_id,
            new_mr.author_id,
            new_mr.source_branch,
            new_mr.target_branch,
            new_mr.title,
            new_mr.description,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?;
        MergeRequest::try_from(row)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<MergeRequest>, DomainError> {
        let row = sqlx::query_as!(Row, "SELECT id, repository_id, author_id, source_branch, target_branch, title, description, status, merge_commit_sha, milestone_id, created_at, closed_at FROM merge_requests WHERE id = $1", id).fetch_optional(&self.pool).await.map_err(infra)?;
        row.map(MergeRequest::try_from).transpose()
    }

    async fn list_open(&self, repository_id: Uuid) -> Result<Vec<MergeRequest>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT * FROM merge_requests WHERE repository_id = $1 AND status = 'open' ORDER BY created_at DESC, id",
        )
        .bind(repository_id)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(MergeRequest::try_from).collect()
    }

    async fn list_for_repository_filtered(
        &self,
        repository_id: Uuid,
        label_ids: Option<Vec<Uuid>>,
        milestone_id: Option<Uuid>,
        page: Page,
    ) -> Result<Vec<MergeRequest>, DomainError> {
        let rows = sqlx::query_as!(
            Row,
            "SELECT DISTINCT mr.id, mr.repository_id, mr.author_id, mr.source_branch, mr.target_branch, mr.title, mr.description, mr.status, mr.merge_commit_sha, mr.milestone_id, mr.created_at, mr.closed_at \
             FROM merge_requests mr \
             LEFT JOIN merge_request_labels mrl ON mrl.merge_request_id = mr.id \
             WHERE mr.repository_id = $1 \
               AND ($2::uuid[] IS NULL OR mrl.label_id = ANY($2::uuid[])) \
               AND ($3::uuid IS NULL OR mr.milestone_id = $3) \
             ORDER BY mr.created_at DESC, mr.id LIMIT $4 OFFSET $5",
            repository_id,
            label_ids.as_deref(),
            milestone_id,
            PAGE_SIZE,
            page.offset(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(MergeRequest::try_from).collect()
    }

    async fn update_fields(
        &self,
        id: Uuid,
        title: String,
        description: String,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "UPDATE merge_requests SET title = $1, description = $2 WHERE id = $3",
            title,
            description,
            id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn set_milestone(&self, id: Uuid, milestone_id: Option<Uuid>) -> Result<(), DomainError> {
        sqlx::query!(
            "UPDATE merge_requests SET milestone_id = $1 WHERE id = $2",
            milestone_id,
            id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn mark_merged(&self, id: Uuid, merge_commit_sha: &str) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "UPDATE merge_requests SET status = 'merged', merge_commit_sha = $1, closed_at = now() WHERE id = $2 AND status = 'open'",
            merge_commit_sha,
            id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::Conflict(
                "merge request is no longer open".to_string(),
            ));
        }
        Ok(())
    }

    async fn mark_closed(&self, id: Uuid) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "UPDATE merge_requests SET status = 'closed', closed_at = now() WHERE id = $1 AND status = 'open'",
            id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::Conflict(
                "merge request is no longer open".to_string(),
            ));
        }
        Ok(())
    }

    /// Same search semantics as `PostgresRepositoryStore::search`.
    async fn search(
        &self,
        repository_ids: &[Uuid],
        query: &str,
        limit: i64,
    ) -> Result<Vec<MergeRequest>, DomainError> {
        let rows = sqlx::query_as!(
            Row,
            "SELECT id, repository_id, author_id, source_branch, target_branch, title, description, status, merge_commit_sha, milestone_id, created_at, closed_at FROM merge_requests \
             WHERE repository_id = ANY($1::uuid[]) AND search_vector @@ websearch_to_tsquery('simple', $2) \
             ORDER BY ts_rank_cd(search_vector, websearch_to_tsquery('simple', $2)) DESC, id \
             LIMIT $3",
            repository_ids,
            query,
            limit,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(MergeRequest::try_from).collect()
    }

    async fn list_authored_by(
        &self,
        user_id: Uuid,
        repository_ids: &[Uuid],
        limit: i64,
    ) -> Result<Vec<MergeRequest>, DomainError> {
        let rows = sqlx::query_as!(
            Row,
            "SELECT id, repository_id, author_id, source_branch, target_branch, title, description, status, merge_commit_sha, milestone_id, created_at, closed_at FROM merge_requests \
             WHERE repository_id = ANY($1::uuid[]) AND author_id = $2 AND status = 'open' \
             ORDER BY created_at DESC, id LIMIT $3",
            repository_ids,
            user_id,
            limit,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(MergeRequest::try_from).collect()
    }

    /// `IS DISTINCT FROM`, not `!=`: an MR whose author's account was deleted (`author_id` NULL) still awaits
    /// everyone's review, and `NULL != $2` would silently drop it.
    async fn list_awaiting_review_by(
        &self,
        user_id: Uuid,
        repository_ids: &[Uuid],
        limit: i64,
    ) -> Result<Vec<MergeRequest>, DomainError> {
        let rows = sqlx::query_as!(
            Row,
            "SELECT id, repository_id, author_id, source_branch, target_branch, title, description, status, merge_commit_sha, milestone_id, created_at, closed_at FROM merge_requests \
             WHERE repository_id = ANY($1::uuid[]) AND status = 'open' AND author_id IS DISTINCT FROM $2 \
             AND NOT EXISTS (SELECT 1 FROM merge_request_reviews r WHERE r.merge_request_id = merge_requests.id AND r.user_id = $2) \
             ORDER BY created_at DESC, id LIMIT $3",
            repository_ids,
            user_id,
            limit,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(MergeRequest::try_from).collect()
    }
}
