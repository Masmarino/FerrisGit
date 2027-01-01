use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use ferrisgit_application::use_cases::add_issue_comment::AddIssueCommentUseCase;
use ferrisgit_application::use_cases::assign_issue::AssignIssueUseCase;
use ferrisgit_application::use_cases::close_issue::{CloseIssueUseCase, ReopenIssueUseCase};
use ferrisgit_application::use_cases::create_issue::{CreateIssueUseCase, IssueDraft};
use ferrisgit_application::use_cases::mentions::MentionedIn;
use ferrisgit_application::use_cases::move_issue_status::MoveIssueStatusUseCase;
use ferrisgit_application::use_cases::set_issue_labels::SetIssueLabelsUseCase;
use ferrisgit_application::use_cases::set_issue_parent::SetIssueParentUseCase;
use ferrisgit_application::use_cases::update_issue::{IssueEdit, UpdateIssueUseCase};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue::{
    ChildProgress, Issue, IssueComment, IssueFilter, IssueReference, IssueStatus,
};
use ferrisgit_domain::issue_type::{IssueFieldValues, IssueTypes};
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_domain::text_limits::Page;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::require_role_by_id;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get, patch, post, put};
use crate::routes::issue_types::{IssueTypeRef, types_of_repository};
use crate::routes::labels::{LabelResponse, SetLabelsRequest, parse_label_ids};
use crate::routes::user_ref::{UserRef, load_user_refs};
use crate::state::AppState;

pub(super) async fn find_accessible_issue(
    state: &AppState,
    user_id: Uuid,
    repository_id: Uuid,
    number: i32,
    min_role: CollaboratorRole,
) -> Result<(Issue, Repository), DomainError> {
    let repo = require_role_by_id(state, user_id, repository_id, min_role).await?;
    let issue = state
        .issues
        .find_by_number(repo.id, number)
        .await?
        .ok_or_else(|| DomainError::NotFound("issue".to_string()))?;
    Ok((issue, repo))
}

/// The issue another one is part of.
#[derive(Serialize, JsonSchema, Clone)]
struct ParentRef {
    number: i32,
    title: String,
}

/// The issues directly under another one.
#[derive(Serialize, JsonSchema)]
struct ChildProgressResponse {
    total: i64,
    closed: i64,
}

impl From<ChildProgress> for ChildProgressResponse {
    fn from(progress: ChildProgress) -> Self {
        Self {
            total: progress.total,
            closed: progress.closed,
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct IssueResponse {
    id: Uuid,
    number: i32,
    author_id: Uuid,
    assignee_id: Option<Uuid>,
    milestone_id: Option<Uuid>,
    title: String,
    description: String,
    status: String,
    kind: String,
    #[serde(rename = "type")]
    issue_type: IssueTypeRef,
    parent_issue_id: Option<Uuid>,
    /// One level above: the epic of an issue, the issue of a sub-task.
    parent: Option<ParentRef>,
    /// `null` when no issue is under this one.
    child_progress: Option<ChildProgressResponse>,
    /// The values of the fields of its type, by field key. An empty field is left out.
    fields: IssueFieldValues,
    created_at: DateTime<Utc>,
    closed_at: Option<DateTime<Utc>>,
    labels: Vec<LabelResponse>,
    author: Option<UserRef>,
    assignee: Option<UserRef>,
    comment_count: i64,
}

impl IssueResponse {
    /// Every handler that returns issues builds them here, so the fields stay the same. `types` are those of their
    /// repository.
    async fn build_many(
        state: &AppState,
        types: &IssueTypes,
        issues: Vec<Issue>,
    ) -> Result<Vec<Self>, DomainError> {
        let ids: Vec<Uuid> = issues.iter().map(|i| i.id).collect();
        let labels_by_issue = state.labels.list_for_issues(&ids).await?;
        let comment_counts = state.issue_comments.comment_counts(&ids).await?;
        let parent_ids: Vec<Uuid> = issues.iter().filter_map(|i| i.parent_issue_id).collect();
        let parents: HashMap<Uuid, ParentRef> = state
            .issues
            .references(&parent_ids)
            .await?
            .into_iter()
            .map(|IssueReference { id, number, title }| (id, ParentRef { number, title }))
            .collect();
        let progress = state.issues.child_progress(&ids).await?;
        let users = load_user_refs(
            state,
            issues
                .iter()
                .flat_map(|i| std::iter::once(i.author_id).chain(i.assignee_id)),
        )
        .await;
        Ok(issues
            .into_iter()
            .map(|issue| IssueResponse {
                issue_type: IssueTypeRef::of(types, &issue.kind),
                parent: issue
                    .parent_issue_id
                    .and_then(|id| parents.get(&id).cloned()),
                child_progress: progress.get(&issue.id).copied().map(Into::into),
                fields: types.of_issue(&issue.kind).own_values(&issue.fields),
                labels: labels_by_issue
                    .iter()
                    .filter(|(id, _)| *id == issue.id)
                    .map(|(_, l)| l.clone().into())
                    .collect(),
                author: users.get(&issue.author_id).cloned(),
                assignee: issue.assignee_id.and_then(|id| users.get(&id).cloned()),
                comment_count: comment_counts.get(&issue.id).copied().unwrap_or(0),
                id: issue.id,
                number: issue.number,
                author_id: issue.author_id,
                assignee_id: issue.assignee_id,
                milestone_id: issue.milestone_id,
                title: issue.title,
                description: issue.description,
                status: issue.status.as_str().to_string(),
                kind: issue.kind,
                parent_issue_id: issue.parent_issue_id,
                created_at: issue.created_at,
                closed_at: issue.closed_at,
            })
            .collect())
    }

    async fn build(
        state: &AppState,
        repository: &Repository,
        issue: Issue,
    ) -> Result<Self, DomainError> {
        let types = types_of_repository(state, repository).await?;
        Self::build_with(state, &types, issue).await
    }

    async fn build_with(
        state: &AppState,
        types: &IssueTypes,
        issue: Issue,
    ) -> Result<Self, DomainError> {
        let mut built = Self::build_many(state, types, vec![issue]).await?;
        Ok(built.remove(0))
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "IssueCommentResponse")]
struct CommentResponse {
    id: Uuid,
    author_id: Uuid,
    author: Option<UserRef>,
    body: String,
    created_at: DateTime<Utc>,
}

impl CommentResponse {
    fn from_comment(c: IssueComment, author: Option<UserRef>) -> Self {
        CommentResponse {
            id: c.id,
            author_id: c.author_id,
            author,
            body: c.body,
            created_at: c.created_at,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct CreateIssueRequest {
    title: String,
    description: String,
    /// The key of a type of the repository. Its default one when left out.
    #[serde(default)]
    kind: Option<String>,
    /// The number of the issue it goes under. Required for a sub-task.
    #[serde(default)]
    parent_number: Option<i32>,
    /// The values of the fields of its type, by field key.
    #[serde(default)]
    fields: IssueFieldValues,
}

/// Query string of the list of issues.
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct IssueListQuery {
    /// Label ids, comma-separated.
    #[serde(default)]
    label_ids: Option<String>,
    #[serde(default)]
    milestone_id: Option<Uuid>,
    /// The key of a type.
    #[serde(default)]
    kind: Option<String>,
    /// The number of an issue: only those directly under it.
    #[serde(default)]
    parent: Option<i32>,
    /// From 1. A page has 500 entries, the last one fewer.
    #[serde(default)]
    page: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct SetParentRequest {
    /// `null` takes the issue out.
    parent_number: Option<i32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct UpdateIssueRequest {
    title: String,
    description: String,
    kind: String,
    // With a plain `Option`, leaving out `milestoneId` would silently clear the milestone.
    /// `null` clears it; left out, it stays.
    #[serde(default, deserialize_with = "crate::routes::deserialize_present")]
    milestone_id: Option<Option<Uuid>>,
    /// `null` takes the issue out of the one it is part of; left out, it stays there.
    #[serde(default, deserialize_with = "crate::routes::deserialize_present")]
    parent_number: Option<Option<i32>>,
    /// Replaces the values of the fields of the type; left out, they stay.
    #[serde(default)]
    fields: Option<IssueFieldValues>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct UpdateStatusRequest {
    status: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct AssignRequest {
    assignee_id: Option<Uuid>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "AddIssueCommentRequest")]
struct AddCommentRequest {
    body: String,
}

async fn list_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Query(query): Query<IssueListQuery>,
) -> Result<Json<Vec<IssueResponse>>, ApiError> {
    let repo = require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Reader).await?;
    let parent_issue_id = match query.parent {
        Some(number) => Some(
            state
                .issues
                .find_by_number(repo.id, number)
                .await?
                .ok_or_else(|| DomainError::NotFound("parent issue".to_string()))?
                .id,
        ),
        None => None,
    };
    let filter = IssueFilter {
        label_ids: parse_label_ids(query.label_ids.as_deref())?,
        milestone_id: query.milestone_id,
        kind: query.kind,
        parent_issue_id,
    };
    let types = types_of_repository(&state, &repo).await?;
    let issues = state
        .issues
        .list_for_repository_filtered(repo.id, filter, Page::number(query.page))
        .await?;
    Ok(Json(
        IssueResponse::build_many(&state, &types, issues).await?,
    ))
}

async fn create(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<CreateIssueRequest>,
) -> Result<Json<IssueResponse>, ApiError> {
    let repo = require_role_by_id(
        &state,
        user_id,
        repository_id,
        CollaboratorRole::Contributor,
    )
    .await?;
    let types = types_of_repository(&state, &repo).await?;
    let use_case = CreateIssueUseCase::new(state.issues.clone());
    let issue = use_case
        .execute(
            repo.id,
            user_id,
            &types,
            IssueDraft {
                title: req.title,
                description: req.description,
                kind: req.kind,
                parent_number: req.parent_number,
                fields: req.fields,
            },
        )
        .await?;
    state
        .mentions()
        .execute(user_id, MentionedIn::Issue(&issue), &issue.description, "")
        .await;
    Ok(Json(
        IssueResponse::build_with(&state, &types, issue).await?,
    ))
}

async fn detail(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
) -> Result<Json<IssueResponse>, ApiError> {
    let (issue, repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Reader,
    )
    .await?;
    Ok(Json(IssueResponse::build(&state, &repo, issue).await?))
}

async fn update(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
    Json(req): Json<UpdateIssueRequest>,
) -> Result<Json<IssueResponse>, ApiError> {
    let (issue, repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Contributor,
    )
    .await?;
    let milestone_id = req.milestone_id.ok_or_else(|| {
        DomainError::Validation(
            "milestoneId is required on an issue update; send null to clear it".to_string(),
        )
    })?;
    let types = types_of_repository(&state, &repo).await?;
    let use_case = UpdateIssueUseCase::new(
        state.issues.clone(),
        state.repositories.clone(),
        state.milestones.clone(),
        state.groups.clone(),
    );
    let updated = use_case
        .execute(
            issue.id,
            &types,
            IssueEdit {
                title: req.title,
                description: req.description,
                kind: req.kind,
                milestone_id,
                parent_number: req.parent_number,
                fields: req.fields,
            },
        )
        .await?;
    state
        .mentions()
        .execute(
            user_id,
            MentionedIn::Issue(&updated),
            &updated.description,
            &issue.description,
        )
        .await;
    Ok(Json(
        IssueResponse::build_with(&state, &types, updated).await?,
    ))
}

pub(super) fn close_issue(state: &AppState) -> CloseIssueUseCase {
    CloseIssueUseCase::new(
        state.issues.clone(),
        state.repositories.clone(),
        state.users.clone(),
        state.notifications.clone(),
        state.webhooks.clone(),
    )
}

async fn update_status(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
    Json(req): Json<UpdateStatusRequest>,
) -> Result<Json<IssueResponse>, ApiError> {
    let (issue, repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Contributor,
    )
    .await?;
    let status = IssueStatus::parse(&req.status)?;
    let use_case = MoveIssueStatusUseCase::new(state.issues.clone(), close_issue(&state));
    let moved = use_case.execute(issue.id, status, user_id).await?;
    Ok(Json(IssueResponse::build(&state, &repo, moved).await?))
}

async fn assign(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
    Json(req): Json<AssignRequest>,
) -> Result<Json<IssueResponse>, ApiError> {
    let (issue, repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Contributor,
    )
    .await?;
    let use_case = AssignIssueUseCase::new(
        state.issues.clone(),
        state.repositories.clone(),
        state.repository_collaborators.clone(),
        state.groups.clone(),
        state.group_membership.clone(),
        state.users.clone(),
        state.notifications.clone(),
        state.webhooks.clone(),
    );
    let assigned = use_case.execute(issue.id, user_id, req.assignee_id).await?;
    Ok(Json(IssueResponse::build(&state, &repo, assigned).await?))
}

async fn close(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
) -> Result<Json<IssueResponse>, ApiError> {
    let (issue, repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Contributor,
    )
    .await?;
    let closed = close_issue(&state).execute(issue.id, user_id).await?;
    Ok(Json(IssueResponse::build(&state, &repo, closed).await?))
}

async fn reopen(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
) -> Result<Json<IssueResponse>, ApiError> {
    let (issue, repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Contributor,
    )
    .await?;
    let use_case = ReopenIssueUseCase::new(state.issues.clone());
    let reopened = use_case.execute(issue.id).await?;
    Ok(Json(IssueResponse::build(&state, &repo, reopened).await?))
}

async fn set_parent(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
    Json(req): Json<SetParentRequest>,
) -> Result<Json<IssueResponse>, ApiError> {
    let (issue, repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Contributor,
    )
    .await?;
    let types = types_of_repository(&state, &repo).await?;
    let updated = SetIssueParentUseCase::new(state.issues.clone())
        .execute(issue, &types, req.parent_number)
        .await?;
    Ok(Json(
        IssueResponse::build_with(&state, &types, updated).await?,
    ))
}

async fn set_labels(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
    Json(req): Json<SetLabelsRequest>,
) -> Result<Json<Vec<LabelResponse>>, ApiError> {
    let (issue, repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Contributor,
    )
    .await?;
    let use_case = SetIssueLabelsUseCase::new(
        state.issues.clone(),
        state.labels.clone(),
        state.groups.clone(),
    );
    let labels = use_case.execute(issue.id, &repo, req.label_ids).await?;
    Ok(Json(labels.into_iter().map(Into::into).collect()))
}

async fn list_comments(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
) -> Result<Json<Vec<CommentResponse>>, ApiError> {
    let (issue, _repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Reader,
    )
    .await?;
    let comments = state.issue_comments.list_comments(issue.id).await?;
    let authors = load_user_refs(&state, comments.iter().map(|c| c.author_id)).await;
    Ok(Json(
        comments
            .into_iter()
            .map(|c| {
                let author = authors.get(&c.author_id).cloned();
                CommentResponse::from_comment(c, author)
            })
            .collect(),
    ))
}

async fn add_comment(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
    Json(req): Json<AddCommentRequest>,
) -> Result<Json<CommentResponse>, ApiError> {
    let (issue, _repo) = find_accessible_issue(
        &state,
        user_id,
        repository_id,
        number,
        CollaboratorRole::Contributor,
    )
    .await?;
    let use_case = AddIssueCommentUseCase::new(
        state.issues.clone(),
        state.issue_comments.clone(),
        state.repositories.clone(),
        state.users.clone(),
        state.notifications.clone(),
        state.webhooks.clone(),
    );
    let comment = use_case.execute(issue.id, user_id, req.body).await?;
    let author = load_user_refs(&state, [comment.author_id])
        .await
        .remove(&comment.author_id);
    Ok(Json(CommentResponse::from_comment(comment, author)))
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/repositories/{repository_id}/issues",
            get(list_for_repository, "List the issues of a repository")
                .post(create, "Create an issue"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}",
            get(detail, "Get an issue").patch(update, "Update an issue"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/status",
            patch(update_status, "Change the status of an issue"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/assign",
            post(assign, "Assign an issue"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/parent",
            put(set_parent, "Put an issue under another one, or take it out"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/labels",
            put(set_labels, "Replace the labels of an issue"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/close",
            post(close, "Close an issue"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/reopen",
            post(reopen, "Reopen an issue"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/comments",
            get(list_comments, "List the comments of an issue")
                .post(add_comment, "Comment on an issue"),
        )
}
