use axum::Json;
use axum::extract::{Path, State};
use axum::response::NoContent;
use chrono::{DateTime, Utc};
use ferrisgit_application::use_cases::push_mirrors::MirrorInput;
use ferrisgit_domain::push_mirror::PushMirror;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::require_role_by_id;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, Created, get, post, put};
use crate::state::AppState;

/// A mirror as the API shows it: never its password, only whether it has one.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct MirrorResponse {
    id: Uuid,
    url: String,
    username: Option<String>,
    has_password: bool,
    branches: Vec<String>,
    tags: Vec<String>,
    releases_only: bool,
    force_push: bool,
    active: bool,
    last_run_at: Option<DateTime<Utc>>,
    last_success_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<PushMirror> for MirrorResponse {
    fn from(m: PushMirror) -> Self {
        Self {
            id: m.id,
            url: m.url,
            username: m.username,
            has_password: m.has_password,
            branches: m.branches,
            tags: m.tags,
            releases_only: m.releases_only,
            force_push: m.force_push,
            active: m.active,
            last_run_at: m.last_run_at,
            last_success_at: m.last_success_at,
            last_error: m.last_error,
            created_at: m.created_at,
            updated_at: m.updated_at,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MirrorRequest {
    url: String,
    #[serde(default)]
    username: Option<String>,
    /// Left out, the stored one stays; an empty text removes it.
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    branches: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    releases_only: bool,
    #[serde(default)]
    force_push: bool,
    #[serde(default = "active")]
    active: bool,
}

fn active() -> bool {
    true
}

impl From<MirrorRequest> for MirrorInput {
    fn from(req: MirrorRequest) -> Self {
        MirrorInput {
            url: req.url,
            username: req.username,
            password: req.password,
            branches: req.branches,
            tags: req.tags,
            releases_only: req.releases_only,
            force_push: req.force_push,
            active: req.active,
        }
    }
}

async fn list(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
) -> Result<Json<Vec<MirrorResponse>>, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let mirrors = state.push_mirrors_use_case().list(&repo).await?;
    Ok(Json(mirrors.into_iter().map(Into::into).collect()))
}

async fn create(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<MirrorRequest>,
) -> Result<Created<MirrorResponse>, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let mirror = state
        .push_mirrors_use_case()
        .create(&repo, req.into())
        .await?;
    Ok(Created(mirror.into()))
}

/// Replaces the whole mirror. The password stays unless the body gives one.
async fn update(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, id)): Path<(Uuid, Uuid)>,
    Json(req): Json<MirrorRequest>,
) -> Result<Json<MirrorResponse>, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let mirror = state
        .push_mirrors_use_case()
        .update(&repo, id, req.into())
        .await?;
    Ok(Json(mirror.into()))
}

async fn delete(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, id)): Path<(Uuid, Uuid)>,
) -> Result<NoContent, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    state.push_mirrors_use_case().delete(&repo, id).await?;
    Ok(NoContent)
}

/// Pushes now and answers once it is over, with the mirror and its result.
async fn sync(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<MirrorResponse>, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let mirror = state.push_mirrors_use_case().sync_now(&repo, id).await?;
    Ok(Json(mirror.into()))
}

/// Runs, in the background, the mirrors that follow one of `refs` (`refs/heads/…`, `refs/tags/…`), which a push or a
/// change made on the server just moved. Whoever moved them doesn't wait for the remote.
pub(crate) fn mirror_after_refs_moved(state: &AppState, repository_id: Uuid, refs: Vec<String>) {
    if refs.is_empty() {
        return;
    }
    let use_case = state.push_mirrors_use_case();
    tokio::spawn(async move {
        use_case.after_refs_moved(repository_id, &refs).await;
    });
}

/// Runs, in the background, the mirrors concerned by the release published with `tag_name`.
pub(crate) fn mirror_after_release(state: &AppState, repository_id: Uuid, tag_name: String) {
    let use_case = state.push_mirrors_use_case();
    tokio::spawn(async move {
        use_case.after_release(repository_id, &tag_name).await;
    });
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/repositories/{repository_id}/push-mirrors",
            get(list, "List the push mirrors of a repository").post(create, "Create a push mirror"),
        )
        .route(
            "/repositories/{repository_id}/push-mirrors/{id}",
            put(update, "Update a push mirror").delete(delete, "Delete a push mirror"),
        )
        .route(
            "/repositories/{repository_id}/push-mirrors/{id}/sync",
            post(sync, "Push to a mirror now"),
        )
}
