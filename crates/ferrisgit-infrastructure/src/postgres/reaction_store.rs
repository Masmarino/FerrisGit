use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::reaction::{Reaction, ReactionKind, ReactionStorePort, ReactionSubject};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::infra;

pub struct PostgresReactionStore {
    pool: PgPool,
}

impl PostgresReactionStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// The issue and the merge request, one of them null.
fn columns(subject: ReactionSubject) -> (Option<Uuid>, Option<Uuid>) {
    match subject {
        ReactionSubject::Issue(id) => (Some(id), None),
        ReactionSubject::MergeRequest(id) => (None, Some(id)),
    }
}

#[async_trait]
impl ReactionStorePort for PostgresReactionStore {
    async fn list(&self, subject: ReactionSubject) -> Result<Vec<Reaction>, DomainError> {
        let (issue_id, merge_request_id) = columns(subject);
        sqlx::query!(
            "SELECT COALESCE(r.issue_comment_id, r.merge_request_comment_id) AS comment_id, r.name, r.user_id, u.username \
             FROM reactions r JOIN users u ON u.id = r.user_id \
             WHERE r.issue_id = $1 OR r.merge_request_id = $2 ORDER BY r.id",
            issue_id,
            merge_request_id,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?
        .into_iter()
        .map(|row| {
            Ok(Reaction {
                comment_id: row.comment_id,
                kind: ReactionKind::parse(&row.name)?,
                user_id: row.user_id,
                username: row.username,
            })
        })
        .collect()
    }

    async fn add(
        &self,
        subject: ReactionSubject,
        comment_id: Option<Uuid>,
        user_id: Uuid,
        kind: ReactionKind,
    ) -> Result<(), DomainError> {
        let (issue_id, merge_request_id) = columns(subject);
        if let Some(comment_id) = comment_id {
            let known = sqlx::query_scalar!(
                "SELECT EXISTS (SELECT 1 FROM issue_comments WHERE id = $1 AND issue_id = $2 \
                 UNION ALL SELECT 1 FROM merge_request_comments WHERE id = $1 AND merge_request_id = $3) AS \"known!\"",
                comment_id,
                issue_id,
                merge_request_id,
            )
            .fetch_one(&self.pool)
            .await
            .map_err(infra)?;
            if !known {
                return Err(DomainError::NotFound("comment".to_string()));
            }
        }
        sqlx::query!(
            "INSERT INTO reactions (issue_id, merge_request_id, issue_comment_id, merge_request_comment_id, user_id, name) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
            issue_id,
            merge_request_id,
            issue_id.and(comment_id),
            merge_request_id.and(comment_id),
            user_id,
            kind.name(),
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn remove(
        &self,
        subject: ReactionSubject,
        comment_id: Option<Uuid>,
        user_id: Uuid,
        kind: ReactionKind,
    ) -> Result<(), DomainError> {
        let (issue_id, merge_request_id) = columns(subject);
        sqlx::query!(
            "DELETE FROM reactions WHERE (issue_id = $1 OR merge_request_id = $2) \
             AND COALESCE(issue_comment_id, merge_request_comment_id) IS NOT DISTINCT FROM $3 AND user_id = $4 AND name = $5",
            issue_id,
            merge_request_id,
            comment_id,
            user_id,
            kind.name(),
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }
}
