use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Days, Utc};
use ferrisgit_application::access::member_repository_ids;
use ferrisgit_application::mergeability::MergeabilityChecker;
use ferrisgit_application::use_cases::dashboard::DashboardUseCase;
use ferrisgit_domain::diff::DiffLineKind;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue::Issue;
use ferrisgit_domain::job::WaitingJob;
use ferrisgit_domain::merge_request::{MergeRequest, MergeRequestStatus, ReviewDecision};
use ferrisgit_domain::pipeline::Pipeline;
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use futures_util::{StreamExt, TryStreamExt, stream};
use schemars::JsonSchema;
use serde::Serialize;
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::require_explicit_role_by_id;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get};
use crate::routes::notifications::NotificationResponse;
use crate::routes::repositories::read_git;
use crate::routes::summaries::{
    IssueSummary, MergeRequestSummary, RepositoryRef, RepositoryRefs, issue_summaries,
    merge_request_summaries, repository_ref,
};
use crate::routes::user_ref::{UserRef, load_user_refs};
use crate::state::AppState;

/// Merge requests, or repositories, whose git content is read at the same time.
const PARALLEL_READS: usize = 6;

/// A manual job left aside for longer is no longer waiting for anyone.
const WAITING_JOB_DAYS: u64 = 14;
const WAITING_JOB_LIMIT: i64 = 20;

const PROJECT_DAYS: u64 = 14;
const PROJECT_LIMIT: usize = 4;
/// Repositories looked at to find the most recently worked on.
const PROJECT_CANDIDATES: usize = 40;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct DashboardResponse {
    assigned_issues: Vec<DashboardIssue>,
    authored_issues: Vec<DashboardIssue>,
    authored_merge_requests: Vec<DashboardMergeRequest>,
    merge_requests_to_review: Vec<DashboardMergeRequest>,
    waiting_jobs: Vec<WaitingJobResponse>,
    activity: Vec<NotificationResponse>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct DashboardIssue {
    #[serde(flatten)]
    summary: IssueSummary,
    assignee: Option<UserRef>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct DashboardMergeRequest {
    #[serde(flatten)]
    summary: MergeRequestSummary,
    author: Option<UserRef>,
    /// The latest merge request pipeline, `null` before the first one.
    pipeline: Option<PipelineRef>,
    #[serde(flatten)]
    readiness: Readiness,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct PipelineRef {
    id: Uuid,
    status: &'static str,
}

/// How far a merge request is from being merged. Only the reviews of its current source commit count.
#[derive(Serialize, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Readiness {
    approved_by: Vec<String>,
    changes_requested_by: Vec<String>,
    /// Nothing the repository asks for is missing. A conflict only shows when merging.
    mergeable: bool,
    /// The caller's role lets them merge it.
    can_merge: bool,
    /// `null` when the changes could not be read.
    changes: Option<Changes>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Changes {
    files: usize,
    additions: usize,
    deletions: usize,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WaitingJobResponse {
    id: Uuid,
    name: String,
    pipeline_id: Uuid,
    ref_name: String,
    pipeline_finished_at: DateTime<Utc>,
    repository: RepositoryRef,
}

async fn issues(
    state: &AppState,
    issues: Vec<Issue>,
    refs: &mut RepositoryRefs,
) -> Result<Vec<DashboardIssue>, ApiError> {
    let users = load_user_refs(state, issues.iter().filter_map(|issue| issue.assignee_id)).await;
    let assignees: Vec<_> = issues
        .iter()
        .map(|issue| issue.assignee_id.and_then(|id| users.get(&id).cloned()))
        .collect();
    Ok(issue_summaries(state, issues, refs)
        .await?
        .into_iter()
        .zip(assignees)
        .map(|(summary, assignee)| DashboardIssue { summary, assignee })
        .collect())
}

async fn merge_requests(
    state: &AppState,
    user_id: Uuid,
    merge_requests: Vec<MergeRequest>,
    refs: &mut RepositoryRefs,
) -> Result<Vec<DashboardMergeRequest>, ApiError> {
    let ids: Vec<Uuid> = merge_requests.iter().map(|mr| mr.id).collect();
    let mut pipelines: HashMap<Uuid, Pipeline> = state
        .pipelines
        .latest_for_merge_requests(&ids)
        .await?
        .into_iter()
        .filter_map(|pipeline| {
            let id = pipeline.merge_request.as_ref()?.merge_request_id;
            Some((id, pipeline))
        })
        .collect();
    let users = load_user_refs(state, merge_requests.iter().filter_map(|mr| mr.author_id)).await;
    let details: Vec<_> = stream::iter(merge_requests.clone())
        .map(|mr| async move {
            readiness(state, user_id, &mr).await.unwrap_or_else(|error| {
                tracing::warn!(merge_request_id = %mr.id, %error, "could not tell how far a merge request is");
                Readiness::default()
            })
        })
        .buffered(PARALLEL_READS)
        .collect()
        .await;
    let heads: Vec<_> = merge_requests
        .iter()
        .map(|mr| {
            let author = mr.author_id.and_then(|id| users.get(&id).cloned());
            let pipeline = pipelines.remove(&mr.id).map(|pipeline| PipelineRef {
                id: pipeline.id,
                status: pipeline.status.as_str(),
            });
            (author, pipeline)
        })
        .collect();
    Ok(merge_request_summaries(state, merge_requests, refs)
        .await?
        .into_iter()
        .zip(heads)
        .zip(details)
        .map(
            |((summary, (author, pipeline)), readiness)| DashboardMergeRequest {
                summary,
                author,
                pipeline,
                readiness,
            },
        )
        .collect())
}

async fn readiness(
    state: &AppState,
    user_id: Uuid,
    mr: &MergeRequest,
) -> Result<Readiness, DomainError> {
    let repo = state
        .repositories
        .find_by_id(mr.repository_id)
        .await?
        .ok_or_else(|| DomainError::NotFound("repository".to_string()))?;
    let checker = MergeabilityChecker::new(
        state.repository_settings.clone(),
        state.protected_branches.clone(),
        state.merge_request_reviews.clone(),
        state.branch_reader.clone(),
        state.pipelines.clone(),
        state.jobs.clone(),
    );
    let mergeable = checker.evaluate(mr, &repo).await?.is_mergeable();
    let tip = state
        .branch_reader
        .list_branches(&repo.disk_path)
        .await?
        .into_iter()
        .find(|branch| branch.name == mr.source_branch)
        .map(|branch| branch.tip_sha);
    let (approved, refused): (Vec<_>, Vec<_>) = state
        .merge_request_reviews
        .list_reviews(mr.id)
        .await?
        .into_iter()
        .filter(|review| tip.as_ref() == Some(&review.source_sha))
        .partition(|review| review.decision == ReviewDecision::Approved);
    Ok(Readiness {
        approved_by: approved.into_iter().map(|review| review.username).collect(),
        changes_requested_by: refused.into_iter().map(|review| review.username).collect(),
        mergeable: mergeable && tip.is_some(),
        can_merge: require_explicit_role_by_id(
            state,
            user_id,
            repo.id,
            CollaboratorRole::Maintainer,
        )
        .await
        .is_ok(),
        changes: changes(state, mr, &repo).await,
    })
}

async fn changes(state: &AppState, mr: &MergeRequest, repo: &Repository) -> Option<Changes> {
    let files = state
        .diff_reader
        .diff_branches(&repo.disk_path, &mr.source_branch, &mr.target_branch)
        .await
        .ok()?;
    let count = |kind| {
        files
            .iter()
            .flat_map(|file| &file.hunks)
            .flat_map(|hunk| &hunk.lines)
            .filter(|line| line.kind == kind)
            .count()
    };
    Some(Changes {
        files: files.len(),
        additions: count(DiffLineKind::Added),
        deletions: count(DiffLineKind::Removed),
    })
}

/// The manual jobs of the repositories the caller maintains.
async fn waiting_jobs(
    state: &AppState,
    user_id: Uuid,
    refs: &mut RepositoryRefs,
) -> Result<Vec<WaitingJobResponse>, ApiError> {
    let mut maintained = Vec::new();
    for id in repositories_of_member(state, user_id).await? {
        if require_explicit_role_by_id(state, user_id, id, CollaboratorRole::Maintainer)
            .await
            .is_ok()
        {
            maintained.push(id);
        }
    }
    let jobs = state
        .jobs
        .list_waiting_manual(&maintained, days_ago(WAITING_JOB_DAYS), WAITING_JOB_LIMIT)
        .await?;
    let mut responses = Vec::with_capacity(jobs.len());
    for WaitingJob {
        id,
        name,
        pipeline_id,
        repository_id,
        ref_name,
        pipeline_finished_at,
    } in jobs
    {
        responses.push(WaitingJobResponse {
            id,
            name,
            pipeline_id,
            ref_name,
            pipeline_finished_at,
            repository: repository_ref(state, repository_id, refs).await?,
        });
    }
    Ok(responses)
}

async fn repositories_of_member(state: &AppState, user_id: Uuid) -> Result<Vec<Uuid>, DomainError> {
    member_repository_ids(
        &state.repositories,
        &state.repository_collaborators,
        &state.groups,
        user_id,
    )
    .await
}

fn days_ago(days: u64) -> DateTime<Utc> {
    Utc::now() - Days::new(days)
}

async fn dashboard(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<DashboardResponse>, ApiError> {
    let use_case = DashboardUseCase::new(
        state.repositories.clone(),
        state.repository_collaborators.clone(),
        state.groups.clone(),
        state.issues.clone(),
        state.merge_requests.clone(),
        state.notifications.clone(),
    );
    let results = use_case.execute(user_id).await?;

    let mut refs = RepositoryRefs::new();
    Ok(Json(DashboardResponse {
        assigned_issues: issues(&state, results.assigned_issues, &mut refs).await?,
        authored_issues: issues(&state, results.authored_issues, &mut refs).await?,
        authored_merge_requests: merge_requests(
            &state,
            user_id,
            results.authored_merge_requests,
            &mut refs,
        )
        .await?,
        merge_requests_to_review: merge_requests(
            &state,
            user_id,
            results.merge_requests_to_review,
            &mut refs,
        )
        .await?,
        waiting_jobs: waiting_jobs(&state, user_id, &mut refs).await?,
        activity: results
            .activity
            .into_iter()
            .map(NotificationResponse::from)
            .collect(),
    }))
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ProjectResponse {
    repository: RepositoryRef,
    starred: bool,
    /// One entry per day in UTC, oldest first and today last: whether someone committed that day, on any branch.
    days: Vec<bool>,
    last_commit_at: Option<DateTime<Utc>>,
    open_merge_requests: usize,
}

/// The caller's repositories to follow: those they starred, then those they are a member of, latest worked on first.
async fn projects(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<ProjectResponse>>, ApiError> {
    let members = repositories_of_member(&state, user_id).await?;
    let starred: HashSet<Uuid> = state
        .repository_stars
        .list_starred_for_user(user_id)
        .await?
        .into_iter()
        .collect();
    let mut candidates: Vec<Uuid> = starred.iter().copied().collect();
    candidates.extend(members.into_iter().filter(|id| !starred.contains(id)));
    candidates.truncate(PROJECT_CANDIDATES);

    let since = days_ago(PROJECT_DAYS - 1)
        .date_naive()
        .and_time(chrono::NaiveTime::MIN)
        .and_utc();
    let state = &state;
    let mut found: Vec<_> = stream::iter(candidates)
        .map(|id| async move {
            // A star stays on a repository its user can no longer read.
            let repo = match crate::authz::require_role_by_id(
                state,
                user_id,
                id,
                CollaboratorRole::Reader,
            )
            .await
            {
                Ok(repo) => repo,
                Err(DomainError::NotFound(_)) => return Ok(None),
                Err(error) => return Err(error),
            };
            let activity = read_git(state, &repo.disk_path, move |git, path| {
                git.activity_since(path, since)
            })
            .await
            .unwrap_or_default();
            Ok(Some((repo.id, activity)))
        })
        .buffer_unordered(PARALLEL_READS)
        .try_filter_map(|found| async move { Ok(found) })
        .try_collect()
        .await?;
    found.sort_by_key(|(id, activity)| {
        (
            !starred.contains(id),
            std::cmp::Reverse(activity.last_commit_at),
            *id,
        )
    });
    found.truncate(PROJECT_LIMIT);

    let mut refs = RepositoryRefs::new();
    let mut projects = Vec::with_capacity(found.len());
    for (id, activity) in found {
        let open_merge_requests = state
            .merge_requests
            .list_for_repository_filtered(id, None, None)
            .await?
            .iter()
            .filter(|mr| mr.status == MergeRequestStatus::Open)
            .count();
        projects.push(ProjectResponse {
            repository: repository_ref(state, id, &mut refs).await?,
            starred: starred.contains(&id),
            days: since
                .date_naive()
                .iter_days()
                .take(PROJECT_DAYS as usize)
                .map(|day| activity.days.contains(&day))
                .collect(),
            last_commit_at: activity.last_commit_at,
            open_merge_requests,
        });
    }
    Ok(Json(projects))
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route("/dashboard", get(dashboard, "Get your dashboard"))
        .route(
            "/dashboard/projects",
            get(
                projects,
                "List the repositories you follow, with their recent activity",
            ),
        )
}
