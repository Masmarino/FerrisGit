use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::merge_request::{MergeRequestReview, MergeRequestReviewPort, ReviewDecision};
use uuid::Uuid;

use super::PostgresMergeRequestStore;
use crate::error::infra;

struct ReviewRow {
    merge_request_id: Uuid,
    user_id: Uuid,
    username: String,
    decision: String,
    source_sha: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

impl TryFrom<ReviewRow> for MergeRequestReview {
    type Error = DomainError;

    fn try_from(row: ReviewRow) -> Result<Self, DomainError> {
        Ok(MergeRequestReview {
            merge_request_id: row.merge_request_id,
            user_id: row.user_id,
            username: row.username,
            decision: ReviewDecision::parse(&row.decision)?,
            source_sha: row.source_sha,
            created_at: row.created_at,
        })
    }
}

#[async_trait]
impl MergeRequestReviewPort for PostgresMergeRequestStore {
    async fn upsert_review(
        &self,
        merge_request_id: Uuid,
        user_id: Uuid,
        decision: ReviewDecision,
        source_sha: &str,
    ) -> Result<MergeRequestReview, DomainError> {
        let decision_str = decision.as_str().to_string();
        let row = sqlx::query_as!(
            ReviewRow,
            "INSERT INTO merge_request_reviews (merge_request_id, user_id, decision, source_sha) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (merge_request_id, user_id) DO UPDATE SET decision = $3, source_sha = $4, created_at = now() \
             RETURNING merge_request_id, user_id, decision, source_sha, created_at, \
             (SELECT username FROM users WHERE id = $2) AS \"username!\"",
            merge_request_id,
            user_id,
            decision_str,
            source_sha,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?;
        MergeRequestReview::try_from(row)
    }

    async fn list_reviews(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<MergeRequestReview>, DomainError> {
        let rows = sqlx::query_as!(
            ReviewRow,
            "SELECT mrr.merge_request_id, mrr.user_id, u.username, mrr.decision, mrr.source_sha, mrr.created_at \
             FROM merge_request_reviews mrr JOIN users u ON u.id = mrr.user_id \
             WHERE mrr.merge_request_id = $1 ORDER BY mrr.created_at ASC",
            merge_request_id
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(MergeRequestReview::try_from).collect()
    }

    async fn pushers(&self, merge_request_id: Uuid) -> Result<Vec<Uuid>, DomainError> {
        sqlx::query_scalar(
            "SELECT DISTINCT actor_id FROM merge_request_events \
             WHERE merge_request_id = $1 AND kind = 'commits_pushed' AND actor_id IS NOT NULL",
        )
        .bind(merge_request_id)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)
    }
}
