use axum::Json;
use axum::extract::{Path, Query, State};
use axum::response::NoContent;
use chrono::{DateTime, Utc};
use ferrisgit_application::use_cases::cancel_pipeline::CancelPipelineUseCase;
use ferrisgit_application::use_cases::close_merge_request::CloseMergeRequestUseCase;
use ferrisgit_application::use_cases::create_merge_request::CreateMergeRequestUseCase;
use ferrisgit_application::use_cases::mentions::MentionedIn;
use ferrisgit_application::use_cases::merge_merge_request::{
    MergeMergeRequestResult, MergeMergeRequestUseCase,
};
use ferrisgit_application::use_cases::merge_request_pipeline::RunMergeRequestPipelineUseCase;
use ferrisgit_application::use_cases::set_merge_request_labels::SetMergeRequestLabelsUseCase;
use ferrisgit_application::use_cases::update_merge_request::UpdateMergeRequestUseCase;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::merge_executor::MergeMethod;
use ferrisgit_domain::merge_request::MergeRequest;
use ferrisgit_domain::pipeline::Pipeline;
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_domain::text_limits::Page;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::require_role_by_id;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get, post, put};
use crate::routes::closing_references::{close_from_commits, default_branch};
use crate::routes::labels::{LabelFilterQuery, LabelResponse, SetLabelsRequest};
use crate::routes::user_ref::{UserRef, load_user_refs};
use crate::state::AppState;

mod comments;
mod commits;
mod diff;
mod mergeability;
mod reviews;
mod timeline;

/// Starts the pipeline of an open merge request for its current source commit, cancelling the ones it supersedes.
/// Failures are logged and swallowed: the change that triggered it (a push, a new merge request) already happened.
pub(crate) async fn run_merge_request_pipeline(
    state: &AppState,
    mr: &MergeRequest,
    repo: &Repository,
    triggered_by: Uuid,
) {
    let create_pipeline = state.create_pipeline();
    let cancel_pipeline = CancelPipelineUseCase::new(
        state.pipelines.clone(),
        state.jobs.clone(),
        state.job_execution.clone(),
        state.pipeline_events.clone(),
    );
    let use_case = RunMergeRequestPipelineUseCase::new(
        state.merge_executor.clone(),
        state.branch_reader.clone(),
        state.pipelines.clone(),
        create_pipeline,
        cancel_pipeline,
    );
    if let Err(err) = use_case.execute(mr, repo, triggered_by).await {
        tracing::error!(error = %err, merge_request_id = %mr.id, "failed to start a merge request pipeline");
    }
}

pub(super) async fn find_accessible_merge_request(
    state: &AppState,
    user_id: Uuid,
    merge_request_id: Uuid,
    min_role: CollaboratorRole,
) -> Result<(MergeRequest, Repository), DomainError> {
    let mr = state
        .merge_requests
        .find_by_id(merge_request_id)
        .await?
        .ok_or_else(|| DomainError::NotFound("merge request".to_string()))?;
    let repo = require_role_by_id(state, user_id, mr.repository_id, min_role).await?;
    Ok((mr, repo))
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BranchResponse {
    name: String,
    tip_sha: String,
    is_default: bool,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct MergeRequestResponse {
    id: Uuid,
    source_branch: String,
    target_branch: String,
    title: String,
    description: String,
    status: String,
    merge_commit_sha: Option<String>,
    milestone_id: Option<Uuid>,
    created_at: DateTime<Utc>,
    closed_at: Option<DateTime<Utc>>,
    labels: Vec<LabelResponse>,
    author: Option<UserRef>,
    comment_count: i64,
    /// The latest merge request pipeline, `null` before the first one.
    pipeline: Option<MergeRequestPipelineResponse>,
}

#[derive(Serialize, Clone, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MergeRequestPipelineResponse {
    id: Uuid,
    status: String,
    commit_sha: String,
    source_sha: String,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

impl MergeRequestPipelineResponse {
    pub(crate) fn from_pipeline(pipeline: Pipeline) -> Option<Self> {
        let run = pipeline.merge_request?;
        Some(Self {
            id: pipeline.id,
            status: pipeline.status.as_str().to_string(),
            commit_sha: pipeline.commit_sha,
            source_sha: run.source_sha,
            created_at: pipeline.created_at,
            finished_at: pipeline.finished_at,
        })
    }
}

impl From<MergeRequest> for MergeRequestResponse {
    fn from(mr: MergeRequest) -> Self {
        MergeRequestResponse {
            id: mr.id,
            source_branch: mr.source_branch,
            target_branch: mr.target_branch,
            title: mr.title,
            description: mr.description,
            status: mr.status.as_str().to_string(),
            merge_commit_sha: mr.merge_commit_sha,
            milestone_id: mr.milestone_id,
            created_at: mr.created_at,
            closed_at: mr.closed_at,
            labels: Vec::new(),
            author: None,
            comment_count: 0,
            pipeline: None,
        }
    }
}

impl MergeRequestResponse {
    /// Every handler that returns a merge request builds it here. The detail page swaps its state for the update and
    /// merge responses, so they all need the same fields.
    async fn build_many(
        state: &AppState,
        merge_requests: Vec<MergeRequest>,
    ) -> Result<Vec<Self>, DomainError> {
        let ids: Vec<Uuid> = merge_requests.iter().map(|mr| mr.id).collect();
        let labels_by_mr = state.labels.list_for_merge_requests(&ids).await?;
        let comment_counts = state.merge_request_comments.comment_counts(&ids).await?;
        let mut pipelines: HashMap<Uuid, MergeRequestPipelineResponse> = state
            .pipelines
            .latest_for_merge_requests(&ids)
            .await?
            .into_iter()
            .filter_map(|pipeline| {
                let merge_request_id = pipeline.merge_request.as_ref()?.merge_request_id;
                Some((
                    merge_request_id,
                    MergeRequestPipelineResponse::from_pipeline(pipeline)?,
                ))
            })
            .collect();
        let authors =
            load_user_refs(state, merge_requests.iter().filter_map(|mr| mr.author_id)).await;
        Ok(merge_requests
            .into_iter()
            .map(|mr| {
                let labels = labels_by_mr
                    .iter()
                    .filter(|(id, _)| *id == mr.id)
                    .map(|(_, l)| l.clone().into())
                    .collect();
                let author = mr.author_id.and_then(|id| authors.get(&id).cloned());
                let comment_count = comment_counts.get(&mr.id).copied().unwrap_or(0);
                let pipeline = pipelines.remove(&mr.id);
                MergeRequestResponse {
                    labels,
                    author,
                    comment_count,
                    pipeline,
                    ..mr.into()
                }
            })
            .collect())
    }

    async fn build(state: &AppState, mr: MergeRequest) -> Result<Self, DomainError> {
        let mut built = Self::build_many(state, vec![mr]).await?;
        Ok(built.remove(0))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct CreateMergeRequestRequest {
    source_branch: String,
    target_branch: String,
    title: String,
    description: String,
}

// Built once per merge attempt and serialized right away, so boxing the large variant would only add an allocation.
#[expect(clippy::large_enum_variant)]
#[derive(Serialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "camelCase")]
enum MergeAttemptResponse {
    #[serde(rename = "merged")]
    Merged {
        #[serde(flatten)]
        merge_request: MergeRequestResponse,
    },
    #[serde(rename = "conflicting")]
    Conflicting,
}

async fn list_branches(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
) -> Result<Json<Vec<BranchResponse>>, ApiError> {
    let repo = require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Reader).await?;
    branches_response(&state, &repo).await
}

pub(crate) async fn branches_response(
    state: &AppState,
    repo: &Repository,
) -> Result<Json<Vec<BranchResponse>>, ApiError> {
    let branches = state.branch_reader.list_branches(&repo.disk_path).await?;
    Ok(Json(
        branches
            .into_iter()
            .map(|b| BranchResponse {
                name: b.name,
                tip_sha: b.tip_sha,
                is_default: b.is_default,
            })
            .collect(),
    ))
}

async fn list_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Query(query): Query<LabelFilterQuery>,
) -> Result<Json<Vec<MergeRequestResponse>>, ApiError> {
    let repo = require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Reader).await?;
    let label_ids = query.label_ids()?;
    let merge_requests = state
        .merge_requests
        .list_for_repository_filtered(
            repo.id,
            label_ids,
            query.milestone_id,
            Page::number(query.page),
        )
        .await?;
    Ok(Json(
        MergeRequestResponse::build_many(&state, merge_requests).await?,
    ))
}

async fn detail(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(merge_request_id): Path<Uuid>,
) -> Result<Json<MergeRequestResponse>, ApiError> {
    let (mr, _repo) =
        find_accessible_merge_request(&state, user_id, merge_request_id, CollaboratorRole::Reader)
            .await?;
    Ok(Json(MergeRequestResponse::build(&state, mr).await?))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct UpdateMergeRequestRequest {
    title: String,
    description: String,
    // With a plain `Option`, leaving out `milestoneId` would silently clear the milestone.
    /// `null` clears it; left out, it stays.
    #[serde(default, deserialize_with = "crate::routes::deserialize_present")]
    milestone_id: Option<Option<Uuid>>,
}

/// A failed lookup is an error, not "no milestone", so the caller never journals a change it couldn't verify.
async fn milestone_title(
    state: &AppState,
    milestone_id: Option<Uuid>,
) -> Result<Option<String>, DomainError> {
    let Some(milestone_id) = milestone_id else {
        return Ok(None);
    };
    Ok(state
        .milestones
        .find_by_id(milestone_id)
        .await?
        .map(|milestone| milestone.title))
}

async fn update(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(merge_request_id): Path<Uuid>,
    Json(req): Json<UpdateMergeRequestRequest>,
) -> Result<Json<MergeRequestResponse>, ApiError> {
    let (mr, repo) = find_accessible_merge_request(
        &state,
        user_id,
        merge_request_id,
        CollaboratorRole::Contributor,
    )
    .await?;
    let milestone_id = req.milestone_id.ok_or_else(|| {
        DomainError::Validation(
            "milestoneId is required on a merge request update; send null to clear it".to_string(),
        )
    })?;
    let use_case = UpdateMergeRequestUseCase::new(
        state.merge_requests.clone(),
        state.milestones.clone(),
        state.groups.clone(),
    );
    let updated = use_case
        .execute(
            merge_request_id,
            &repo,
            req.title,
            req.description,
            milestone_id,
        )
        .await?;
    let milestones = match (
        milestone_title(&state, mr.milestone_id).await,
        milestone_title(&state, updated.milestone_id).await,
    ) {
        (Ok(before), Ok(after)) => Some((before, after)),
        (before, after) => {
            let err = before.err().or(after.err());
            tracing::warn!(error = ?err, merge_request_id = %merge_request_id, "milestone lookup failed; not recording a milestone change");
            None
        }
    };
    state
        .merge_request_activity
        .edited(merge_request_id, user_id, &mr, &updated, milestones)
        .await;
    state
        .mentions()
        .execute(
            user_id,
            MentionedIn::MergeRequest(&updated),
            &updated.description,
            &mr.description,
        )
        .await;
    Ok(Json(MergeRequestResponse::build(&state, updated).await?))
}

async fn set_labels(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(merge_request_id): Path<Uuid>,
    Json(req): Json<SetLabelsRequest>,
) -> Result<Json<Vec<LabelResponse>>, ApiError> {
    let (_mr, repo) = find_accessible_merge_request(
        &state,
        user_id,
        merge_request_id,
        CollaboratorRole::Contributor,
    )
    .await?;
    // Best effort, the journal shouldn't become a new way for a label update to fail.
    let before = match state.labels.list_for_merge_request(merge_request_id).await {
        Ok(before) => Some(before),
        Err(err) => {
            tracing::warn!(error = %err, merge_request_id = %merge_request_id, "could not read the labels before the update; not recording a label change");
            None
        }
    };
    let use_case = SetMergeRequestLabelsUseCase::new(state.labels.clone(), state.groups.clone());
    let labels = use_case
        .execute(merge_request_id, &repo, req.label_ids)
        .await?;
    if let Some(before) = before {
        state
            .merge_request_activity
            .labels_changed(merge_request_id, user_id, &before, &labels)
            .await;
    }
    Ok(Json(labels.into_iter().map(Into::into).collect()))
}

async fn create(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<CreateMergeRequestRequest>,
) -> Result<Json<MergeRequestResponse>, ApiError> {
    let repo = require_role_by_id(
        &state,
        user_id,
        repository_id,
        CollaboratorRole::Contributor,
    )
    .await?;
    let use_case =
        CreateMergeRequestUseCase::new(state.merge_requests.clone(), state.branch_reader.clone());
    let mr = use_case
        .execute(
            repo.id,
            &repo.disk_path,
            user_id,
            req.source_branch,
            req.target_branch,
            req.title,
            req.description,
        )
        .await?;
    // Best effort: remember the source branch tip, so a later push can be journaled as "commits pushed" from it.
    if let Ok(branches) = state.branch_reader.list_branches(&repo.disk_path).await
        && let Some(tip) = branches.iter().find(|b| b.name == mr.source_branch)
    {
        state
            .merge_request_events
            .set_head_sha(mr.id, &tip.tip_sha)
            .await
            .ok();
    }
    run_merge_request_pipeline(&state, &mr, &repo, user_id).await;
    state
        .mentions()
        .execute(user_id, MentionedIn::MergeRequest(&mr), &mr.description, "")
        .await;
    Ok(Json(MergeRequestResponse::build(&state, mr).await?))
}

/// The body of a merge is optional: without one, or without `method`, the repository's default method applies.
#[derive(Deserialize, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct MergeRequestBody {
    #[serde(default)]
    method: Option<String>,
    /// The source commit that was read, as the diff gives it: refused with a 409 when the branch has moved since.
    #[serde(default)]
    source_sha: Option<String>,
}

async fn merge(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(merge_request_id): Path<Uuid>,
    body: Option<Json<MergeRequestBody>>,
) -> Result<Json<MergeAttemptResponse>, ApiError> {
    let body = body.map(|Json(body)| body).unwrap_or_default();
    let method = body
        .method
        .map(|method| MergeMethod::parse(&method))
        .transpose()?;
    let (_, repo) = find_accessible_merge_request(
        &state,
        user_id,
        merge_request_id,
        CollaboratorRole::Maintainer,
    )
    .await?;
    // What the merge brings is told by where the branch was. Not worth failing a merge for.
    let default_branch = default_branch(&state, &repo).await.ok().flatten();
    let use_case = MergeMergeRequestUseCase::new(
        state.merge_requests.clone(),
        state.merge_request_reviews.clone(),
        state.merge_executor.clone(),
        state.repositories.clone(),
        state.repository_settings.clone(),
        state.system_settings.clone(),
        state.pipelines.clone(),
        state.jobs.clone(),
        state.pipeline_file_reader.clone(),
        state.pipeline_events.clone(),
        state.job_execution.clone(),
        state.branch_reader.clone(),
        state.users.clone(),
        state.notifications.clone(),
        state.webhooks.clone(),
        state.protected_branches.clone(),
    );
    match use_case
        .execute(
            merge_request_id,
            user_id,
            method,
            body.source_sha.as_deref(),
        )
        .await?
    {
        MergeMergeRequestResult::Merged(mr, method) => {
            crate::routes::push_mirrors::mirror_after_refs_moved(
                &state,
                mr.repository_id,
                vec![format!("refs/heads/{}", mr.target_branch)],
            );
            state
                .merge_request_activity
                .merged(mr.id, user_id, mr.merge_commit_sha.as_deref(), method)
                .await;
            if let Some(branch) = default_branch.filter(|branch| branch.name == mr.target_branch)
                && let Some(new) = mr.merge_commit_sha.clone()
            {
                let texts = vec![mr.title.clone(), mr.description.clone()];
                let old = branch.tip_sha;
                if let Err(err) = close_from_commits(&state, &repo, user_id, old, new, texts).await
                {
                    tracing::error!(error = %err, merge_request_id = %mr.id, "failed to close the issues a merge request names");
                }
            }
            Ok(Json(MergeAttemptResponse::Merged {
                merge_request: MergeRequestResponse::build(&state, *mr).await?,
            }))
        }
        MergeMergeRequestResult::Conflicting => Ok(Json(MergeAttemptResponse::Conflicting)),
    }
}

async fn close(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(merge_request_id): Path<Uuid>,
) -> Result<NoContent, ApiError> {
    find_accessible_merge_request(
        &state,
        user_id,
        merge_request_id,
        CollaboratorRole::Contributor,
    )
    .await?;
    let use_case = CloseMergeRequestUseCase::new(
        state.merge_requests.clone(),
        state.repositories.clone(),
        state.users.clone(),
        state.notifications.clone(),
        state.webhooks.clone(),
    );
    use_case.execute(merge_request_id, user_id).await?;
    state
        .merge_request_activity
        .closed(merge_request_id, user_id)
        .await;
    Ok(NoContent)
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/repositories/{repository_id}/branches",
            get(list_branches, "List the branches of a repository"),
        )
        .route(
            "/repositories/{repository_id}/merge-requests",
            get(
                list_for_repository,
                "List the merge requests of a repository",
            )
            .post(create, "Create a merge request"),
        )
        .route(
            "/merge-requests/{id}",
            get(detail, "Get a merge request").patch(update, "Update a merge request"),
        )
        .route(
            "/merge-requests/{id}/labels",
            put(set_labels, "Replace the labels of a merge request"),
        )
        .route(
            "/merge-requests/{id}/merge",
            post(merge, "Merge a merge request"),
        )
        .route(
            "/merge-requests/{id}/close",
            post(close, "Close a merge request without merging it"),
        )
        .merge(commits::router())
        .merge(diff::router())
        .merge(mergeability::router())
        .merge(comments::router())
        .merge(timeline::router())
        .merge(reviews::router())
}
