use axum::Json;
use axum::extract::{Path, State};
use ferrisgit_domain::merge_request::MergeRequestStatus;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_infrastructure::gix_reader::BranchComparison;
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get};
use crate::routes::repositories::read_git;
use crate::state::AppState;

use super::find_accessible_merge_request;

/// Past this many commits, neither the list nor the delay goes on.
const MAX_COMMITS: usize = 250;

/// What the merge request brings. `null` once it is over or when one of its branches is gone.
async fn commits(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(merge_request_id): Path<Uuid>,
) -> Result<Json<Option<BranchComparison>>, ApiError> {
    let (mr, repo) =
        find_accessible_merge_request(&state, user_id, merge_request_id, CollaboratorRole::Reader)
            .await?;
    if mr.status != MergeRequestStatus::Open {
        return Ok(Json(None));
    }
    let comparison = read_git(&state, &repo.disk_path, move |git, path| {
        git.compare_branches(path, &mr.source_branch, &mr.target_branch, MAX_COMMITS)
    })
    .await?;
    Ok(Json(comparison))
}

pub(super) fn router() -> ApiRouter {
    ApiRouter::new().route(
        "/merge-requests/{id}/commits",
        get(commits, "List the commits of a merge request"),
    )
}
