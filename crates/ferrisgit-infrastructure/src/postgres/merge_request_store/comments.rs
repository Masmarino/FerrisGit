use std::collections::HashMap;

use async_trait::async_trait;
use ferrisgit_domain::diff::DiffSide;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::merge_request_comment::{
    MergeRequestComment, MergeRequestCommentPort, NewMergeRequestComment,
};
use uuid::Uuid;

use super::PostgresMergeRequestStore;
use crate::error::infra;

struct CommentRow {
    id: Uuid,
    merge_request_id: Uuid,
    author_id: Option<Uuid>,
    body: String,
    created_at: chrono::DateTime<chrono::Utc>,
    reply_to_id: Option<Uuid>,
    file_path: Option<String>,
    line_number: Option<i32>,
    side: Option<String>,
    anchor_content: Option<String>,
    resolved: bool,
    end_line: Option<i32>,
    suggested_content: Option<String>,
    applied_at: Option<chrono::DateTime<chrono::Utc>>,
    applied_commit_sha: Option<String>,
}

impl TryFrom<CommentRow> for MergeRequestComment {
    type Error = DomainError;

    fn try_from(row: CommentRow) -> Result<Self, DomainError> {
        Ok(MergeRequestComment {
            id: row.id,
            merge_request_id: row.merge_request_id,
            author_id: row.author_id,
            body: row.body,
            created_at: row.created_at,
            reply_to_id: row.reply_to_id,
            file_path: row.file_path,
            line_number: row.line_number,
            side: row.side.map(|s| DiffSide::parse(&s)).transpose()?,
            anchor_content: row.anchor_content,
            resolved: row.resolved,
            end_line: row.end_line,
            suggested_content: row.suggested_content,
            applied_at: row.applied_at,
            applied_commit_sha: row.applied_commit_sha,
        })
    }
}

#[async_trait]
impl MergeRequestCommentPort for PostgresMergeRequestStore {
    async fn add_comment(
        &self,
        new_comment: NewMergeRequestComment,
    ) -> Result<MergeRequestComment, DomainError> {
        let (file_path, line_number, end_line, side, anchor_content) = match new_comment.anchor {
            Some(a) => (
                Some(a.file_path),
                Some(a.line_number),
                a.end_line,
                Some(a.side.as_str().to_string()),
                Some(a.anchor_content),
            ),
            None => (None, None, None, None, None),
        };
        let row = sqlx::query_as!(
            CommentRow,
            "INSERT INTO merge_request_comments (merge_request_id, author_id, body, reply_to_id, file_path, line_number, end_line, side, anchor_content, suggested_content) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING *",
            new_comment.merge_request_id,
            new_comment.author_id,
            new_comment.body,
            new_comment.reply_to_id,
            file_path,
            line_number,
            end_line,
            side,
            anchor_content,
            new_comment.suggested_content,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?;
        MergeRequestComment::try_from(row)
    }

    async fn count_comments(&self, merge_request_id: Uuid) -> Result<i64, DomainError> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM merge_request_comments WHERE merge_request_id = $1",
        )
        .bind(merge_request_id)
        .fetch_one(&self.pool)
        .await
        .map_err(infra)
    }

    async fn list_comments(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<MergeRequestComment>, DomainError> {
        let rows = sqlx::query_as!(CommentRow, "SELECT * FROM merge_request_comments WHERE merge_request_id = $1 ORDER BY created_at ASC", merge_request_id)
            .fetch_all(&self.pool)
            .await
            .map_err(infra)?;
        rows.into_iter()
            .map(MergeRequestComment::try_from)
            .collect()
    }

    async fn set_comment_resolved(
        &self,
        comment_id: Uuid,
        resolved: bool,
    ) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "UPDATE merge_request_comments SET resolved = $1 WHERE id = $2",
            resolved,
            comment_id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("comment".to_string()));
        }
        Ok(())
    }

    async fn mark_comment_applied(
        &self,
        comment_id: Uuid,
        commit_sha: &str,
    ) -> Result<MergeRequestComment, DomainError> {
        let row = sqlx::query_as!(
            CommentRow,
            "UPDATE merge_request_comments SET applied_at = now(), applied_commit_sha = $1 WHERE id = $2 RETURNING *",
            commit_sha,
            comment_id,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        MergeRequestComment::try_from(
            row.ok_or_else(|| DomainError::NotFound("comment".to_string()))?,
        )
    }

    async fn comment_counts(
        &self,
        merge_request_ids: &[Uuid],
    ) -> Result<HashMap<Uuid, i64>, DomainError> {
        if merge_request_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query_as::<_, (Uuid, i64)>("SELECT merge_request_id, COUNT(*)::bigint FROM merge_request_comments WHERE merge_request_id = ANY($1) GROUP BY merge_request_id")
            .bind(merge_request_ids)
            .fetch_all(&self.pool)
            .await
            .map_err(infra)?;
        Ok(rows.into_iter().collect())
    }
}
