use std::collections::HashMap;

use crate::text_limits::Page;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::error::DomainError;
use crate::issue_type::IssueFieldValues;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    Todo,
    InProgress,
    InReview,
    Done,
}

impl IssueStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            IssueStatus::Todo => "todo",
            IssueStatus::InProgress => "in_progress",
            IssueStatus::InReview => "in_review",
            IssueStatus::Done => "done",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "todo" => Ok(IssueStatus::Todo),
            "in_progress" => Ok(IssueStatus::InProgress),
            "in_review" => Ok(IssueStatus::InReview),
            "done" => Ok(IssueStatus::Done),
            other => Err(DomainError::Validation(format!(
                "unknown issue status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    pub id: Uuid,
    pub repository_id: Uuid,
    pub number: i32,
    pub author_id: Uuid,
    pub assignee_id: Option<Uuid>,
    pub milestone_id: Option<Uuid>,
    pub title: String,
    pub description: String,
    pub status: IssueStatus,
    /// The key of its type.
    pub kind: String,
    /// One level above it: the epic of an issue, the issue of a sub-task.
    pub parent_issue_id: Option<Uuid>,
    /// Those of its type, and those of the types it had before.
    pub fields: IssueFieldValues,
    pub created_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
}

pub struct NewIssue {
    pub repository_id: Uuid,
    pub author_id: Uuid,
    pub title: String,
    pub description: String,
    pub kind: String,
    pub parent_issue_id: Option<Uuid>,
    pub fields: IssueFieldValues,
}

/// What an edit replaces, all at once.
pub struct IssueChanges {
    pub title: String,
    pub description: String,
    pub kind: String,
    pub parent_issue_id: Option<Uuid>,
    pub fields: IssueFieldValues,
}

/// What a list of issues is narrowed to. `None` skips that filter.
#[derive(Debug, Clone, Default)]
pub struct IssueFilter {
    /// Carrying at least one of these.
    pub label_ids: Option<Vec<Uuid>>,
    pub milestone_id: Option<Uuid>,
    pub kind: Option<String>,
    /// Directly under this issue.
    pub parent_issue_id: Option<Uuid>,
}

/// Enough of an issue to link to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueReference {
    pub id: Uuid,
    pub number: i32,
    pub title: String,
}

/// How many issues are directly under one, and how many of them are closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChildProgress {
    pub total: i64,
    pub closed: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct IssueComment {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub author_id: Uuid,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

pub struct NewIssueComment {
    pub issue_id: Uuid,
    pub author_id: Uuid,
    pub body: String,
}

#[async_trait]
pub trait IssueStorePort: Send + Sync {
    /// Allocates the next sequential `number` for the repository and creates the issue. Callers never pick the number.
    async fn create(&self, new_issue: NewIssue) -> Result<Issue, DomainError>;
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Issue>, DomainError>;
    async fn find_by_number(
        &self,
        repository_id: Uuid,
        number: i32,
    ) -> Result<Option<Issue>, DomainError>;
    async fn list_for_repository(&self, repository_id: Uuid) -> Result<Vec<Issue>, DomainError>;
    async fn list_for_repository_filtered(
        &self,
        repository_id: Uuid,
        filter: IssueFilter,
        page: Page,
    ) -> Result<Vec<Issue>, DomainError>;
    /// An unknown id is left out.
    async fn references(&self, ids: &[Uuid]) -> Result<Vec<IssueReference>, DomainError>;
    /// An id without any issue under it is left out.
    async fn child_progress(
        &self,
        ids: &[Uuid],
    ) -> Result<HashMap<Uuid, ChildProgress>, DomainError>;
    async fn set_parent(&self, id: Uuid, parent_issue_id: Option<Uuid>) -> Result<(), DomainError>;
    async fn update_fields(&self, id: Uuid, changes: IssueChanges) -> Result<(), DomainError>;
    async fn update_status(&self, id: Uuid, status: IssueStatus) -> Result<(), DomainError>;
    async fn assign(&self, id: Uuid, assignee_id: Option<Uuid>) -> Result<(), DomainError>;
    async fn set_milestone(&self, id: Uuid, milestone_id: Option<Uuid>) -> Result<(), DomainError>;
    async fn close(&self, id: Uuid) -> Result<(), DomainError>;
    async fn reopen(&self, id: Uuid) -> Result<(), DomainError>;
    async fn search(
        &self,
        repository_ids: &[Uuid],
        query: &str,
        limit: i64,
    ) -> Result<Vec<Issue>, DomainError>;

    /// Open issues assigned to the user, most recent first.
    async fn list_assigned_to(
        &self,
        user_id: Uuid,
        repository_ids: &[Uuid],
        limit: i64,
    ) -> Result<Vec<Issue>, DomainError>;

    /// Open issues authored by the user, most recent first.
    async fn list_authored_by(
        &self,
        user_id: Uuid,
        repository_ids: &[Uuid],
        limit: i64,
    ) -> Result<Vec<Issue>, DomainError>;
}
