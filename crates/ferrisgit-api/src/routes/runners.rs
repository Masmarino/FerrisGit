use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use ferrisgit_application::token_hash::hash_token;
use ferrisgit_application::use_cases::job_environment::repository_path;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_domain::runner::{Runner, RunnerExecutor, RunnerScope};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::{AdminUser, AuthUser};
use crate::authz::{require_group_role_by_id, require_role_by_id};
use crate::error::ApiError;
use crate::state::AppState;

/// Constant time, so comparing a caller-supplied hash can't leak how many leading bytes matched.
fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[derive(Deserialize)]
struct RegisterRunnerRequest {
    name: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegisterRunnerResponse {
    id: Uuid,
    name: String,
    tags: Vec<String>,
    token: String,
}

impl From<(Runner, String)> for RegisterRunnerResponse {
    fn from((runner, token): (Runner, String)) -> Self {
        Self {
            id: runner.id,
            name: runner.name,
            tags: runner.tags,
            token,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameRunnerRequest {
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RunnerSummary {
    id: Uuid,
    name: String,
    tags: Vec<String>,
    /// `docker` or `host`, `null` until the runner first asks for a job.
    executor: Option<RunnerExecutor>,
    last_heartbeat_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl From<Runner> for RunnerSummary {
    fn from(runner: Runner) -> Self {
        Self {
            id: runner.id,
            name: runner.name,
            tags: runner.tags,
            executor: runner.executor,
            last_heartbeat_at: runner.last_heartbeat_at,
            created_at: runner.created_at,
        }
    }
}

/// A runner on the instance's page, which lists those of every scope.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstanceRunnerSummary {
    #[serde(flatten)]
    runner: RunnerSummary,
    scope: ScopeSummary,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScopeSummary {
    kind: &'static str,
    /// The group's path, the repository's or the user's name. `null` for the instance.
    path: Option<String>,
}

/// `None` when what the scope names is gone since the runner was read.
async fn scope_path(state: &AppState, scope: RunnerScope) -> Result<Option<String>, DomainError> {
    Ok(match scope {
        RunnerScope::Instance => None,
        RunnerScope::Group(id) => {
            let names: Vec<String> = state
                .groups
                .ancestor_chain(id)
                .await?
                .into_iter()
                .map(|group| group.name)
                .collect();
            (!names.is_empty()).then(|| names.join("/"))
        }
        RunnerScope::Repository(id) => match state.repositories.find_by_id(id).await? {
            Some(repo) => {
                Some(repository_path(state.users.as_ref(), state.groups.as_ref(), &repo).await?)
            }
            None => None,
        },
        RunnerScope::User(id) => state.users.find_by_id(id).await?.map(|user| user.username),
    })
}

async fn instance_summary(
    state: &AppState,
    runner: Runner,
) -> Result<InstanceRunnerSummary, DomainError> {
    Ok(InstanceRunnerSummary {
        scope: ScopeSummary {
            kind: runner.scope.kind(),
            path: scope_path(state, runner.scope).await?,
        },
        runner: runner.into(),
    })
}

async fn register(
    AdminUser(_admin_id): AdminUser,
    State(state): State<AppState>,
    Json(req): Json<RegisterRunnerRequest>,
) -> Result<Json<RegisterRunnerResponse>, ApiError> {
    let registered = state
        .runners_use_case()
        .register(RunnerScope::Instance, &req.name, req.tags)
        .await?;
    Ok(Json(registered.into()))
}

async fn list(
    AdminUser(_admin_id): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<InstanceRunnerSummary>>, ApiError> {
    let mut summaries = Vec::new();
    for runner in state.runners.list().await? {
        summaries.push(instance_summary(&state, runner).await?);
    }
    Ok(Json(summaries))
}

async fn rename(
    AdminUser(_admin_id): AdminUser,
    State(state): State<AppState>,
    Path(runner_id): Path<Uuid>,
    Json(req): Json<RenameRunnerRequest>,
) -> Result<Json<InstanceRunnerSummary>, ApiError> {
    let runner = state
        .runners_use_case()
        .rename(runner_id, &req.name)
        .await?;
    Ok(Json(instance_summary(&state, runner).await?))
}

#[derive(Deserialize)]
struct SelfRegisterRunnerRequest {
    registration_token: String,
    name: String,
    #[serde(default)]
    tags: Vec<String>,
}

/// The registration token says where the runner goes: the instance, or the group, repository or user it belongs to.
async fn self_register(
    State(state): State<AppState>,
    Json(req): Json<SelfRegisterRunnerRequest>,
) -> Result<Json<RegisterRunnerResponse>, ApiError> {
    let settings = state.system_settings.get().await?;
    let of_the_instance = settings
        .runner_registration_token
        .is_some_and(|configured| {
            constant_time_eq(&hash_token(&req.registration_token), &configured)
        });
    let use_case = state.runners_use_case();
    let registered = if of_the_instance {
        use_case
            .register(RunnerScope::Instance, &req.name, req.tags)
            .await?
    } else {
        use_case
            .register_with_token(&req.registration_token, &req.name, req.tags)
            .await?
    };
    Ok(Json(registered.into()))
}

/// The only way to invalidate a runner token: they never expire, and read the code of everything their runner serves.
async fn revoke(
    AdminUser(_admin_id): AdminUser,
    State(state): State<AppState>,
    Path(runner_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    state.runners_use_case().revoke(runner_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The runners of one group, repository or user, with what its managers set about them.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScopedRunnersResponse {
    registration_token_configured: bool,
    /// Only for a repository: whether it refuses the instance's runners.
    #[serde(skip_serializing_if = "Option::is_none")]
    own_runners_only: Option<bool>,
    runners: Vec<RunnerSummary>,
}

#[derive(Serialize)]
struct RegistrationTokenResponse {
    token: String,
}

async fn scoped_list(
    state: &AppState,
    scope: RunnerScope,
) -> Result<Json<ScopedRunnersResponse>, ApiError> {
    let own_runners_only = match scope {
        RunnerScope::Repository(id) => state
            .runners
            .audience_of(id)
            .await?
            .map(|audience| audience.own_runners_only),
        _ => None,
    };
    Ok(Json(ScopedRunnersResponse {
        registration_token_configured: state
            .runner_scope_settings
            .has_registration_token(scope)
            .await?,
        own_runners_only,
        runners: state
            .runners
            .list_in(scope)
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    }))
}

/// Who manages the runners of a scope: a Maintainer of the group or of the repository, the user for their own.
async fn group_scope(
    state: &AppState,
    user_id: Uuid,
    group_id: Uuid,
) -> Result<RunnerScope, ApiError> {
    let group =
        require_group_role_by_id(state, user_id, group_id, CollaboratorRole::Maintainer).await?;
    Ok(RunnerScope::Group(group.id))
}

async fn repository_scope(
    state: &AppState,
    user_id: Uuid,
    repository_id: Uuid,
) -> Result<RunnerScope, ApiError> {
    let repo =
        require_role_by_id(state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    Ok(RunnerScope::Repository(repo.id))
}

/// The same six handlers for a scope named by an id in the path. `$scope` checks the caller and gives the scope.
macro_rules! scoped_handlers {
    ($module:ident, $scope:path) => {
        mod $module {
            use super::*;

            pub(super) async fn list(
                AuthUser(user_id): AuthUser,
                State(state): State<AppState>,
                Path(id): Path<Uuid>,
            ) -> Result<Json<ScopedRunnersResponse>, ApiError> {
                let scope = $scope(&state, user_id, id).await?;
                scoped_list(&state, scope).await
            }

            pub(super) async fn register(
                AuthUser(user_id): AuthUser,
                State(state): State<AppState>,
                Path(id): Path<Uuid>,
                Json(req): Json<RegisterRunnerRequest>,
            ) -> Result<(StatusCode, Json<RegisterRunnerResponse>), ApiError> {
                let scope = $scope(&state, user_id, id).await?;
                let registered = state
                    .runners_use_case()
                    .register(scope, &req.name, req.tags)
                    .await?;
                Ok((StatusCode::CREATED, Json(registered.into())))
            }

            pub(super) async fn rename(
                AuthUser(user_id): AuthUser,
                State(state): State<AppState>,
                Path((id, runner_id)): Path<(Uuid, Uuid)>,
                Json(req): Json<RenameRunnerRequest>,
            ) -> Result<Json<RunnerSummary>, ApiError> {
                let scope = $scope(&state, user_id, id).await?;
                let runner = state
                    .runners_use_case()
                    .rename_in(scope, runner_id, &req.name)
                    .await?;
                Ok(Json(runner.into()))
            }

            pub(super) async fn revoke(
                AuthUser(user_id): AuthUser,
                State(state): State<AppState>,
                Path((id, runner_id)): Path<(Uuid, Uuid)>,
            ) -> Result<StatusCode, ApiError> {
                let scope = $scope(&state, user_id, id).await?;
                state.runners_use_case().revoke_in(scope, runner_id).await?;
                Ok(StatusCode::NO_CONTENT)
            }

            pub(super) async fn new_token(
                AuthUser(user_id): AuthUser,
                State(state): State<AppState>,
                Path(id): Path<Uuid>,
            ) -> Result<(StatusCode, Json<RegistrationTokenResponse>), ApiError> {
                let scope = $scope(&state, user_id, id).await?;
                let token = state
                    .runners_use_case()
                    .new_registration_token(scope)
                    .await?;
                Ok((
                    StatusCode::CREATED,
                    Json(RegistrationTokenResponse { token }),
                ))
            }

            pub(super) async fn remove_token(
                AuthUser(user_id): AuthUser,
                State(state): State<AppState>,
                Path(id): Path<Uuid>,
            ) -> Result<StatusCode, ApiError> {
                let scope = $scope(&state, user_id, id).await?;
                state
                    .runner_scope_settings
                    .remove_registration_token(scope)
                    .await?;
                Ok(StatusCode::NO_CONTENT)
            }
        }
    };
}

scoped_handlers!(of_group, group_scope);
scoped_handlers!(of_repository, repository_scope);

async fn my_list(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<ScopedRunnersResponse>, ApiError> {
    scoped_list(&state, RunnerScope::User(user_id)).await
}

async fn my_register(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Json(req): Json<RegisterRunnerRequest>,
) -> Result<(StatusCode, Json<RegisterRunnerResponse>), ApiError> {
    let registered = state
        .runners_use_case()
        .register(RunnerScope::User(user_id), &req.name, req.tags)
        .await?;
    Ok((StatusCode::CREATED, Json(registered.into())))
}

async fn my_rename(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(runner_id): Path<Uuid>,
    Json(req): Json<RenameRunnerRequest>,
) -> Result<Json<RunnerSummary>, ApiError> {
    let runner = state
        .runners_use_case()
        .rename_in(RunnerScope::User(user_id), runner_id, &req.name)
        .await?;
    Ok(Json(runner.into()))
}

async fn my_revoke(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(runner_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    state
        .runners_use_case()
        .revoke_in(RunnerScope::User(user_id), runner_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn my_new_token(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<(StatusCode, Json<RegistrationTokenResponse>), ApiError> {
    let token = state
        .runners_use_case()
        .new_registration_token(RunnerScope::User(user_id))
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(RegistrationTokenResponse { token }),
    ))
}

async fn my_remove_token(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state
        .runner_scope_settings
        .remove_registration_token(RunnerScope::User(user_id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunnerSettingsRequest {
    own_runners_only: bool,
}

async fn update_repository_settings(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<RunnerSettingsRequest>,
) -> Result<StatusCode, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    state
        .runner_scope_settings
        .set_own_runners_only(repo.id, req.own_runners_only)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/admin/runners", post(register).get(list))
        .route("/admin/runners/{id}", patch(rename).delete(revoke))
        .route("/runner/register", post(self_register))
        .route(
            "/repositories/{repository_id}/runners",
            get(of_repository::list).post(of_repository::register),
        )
        .route(
            "/repositories/{repository_id}/runners/{id}",
            patch(of_repository::rename).delete(of_repository::revoke),
        )
        .route(
            "/repositories/{repository_id}/runner-registration-token",
            post(of_repository::new_token).delete(of_repository::remove_token),
        )
        .route(
            "/repositories/{repository_id}/runner-settings",
            put(update_repository_settings),
        )
        .route(
            "/groups/{id}/runners",
            get(of_group::list).post(of_group::register),
        )
        .route(
            "/groups/{id}/runners/{runner_id}",
            patch(of_group::rename).delete(of_group::revoke),
        )
        .route(
            "/groups/{id}/runner-registration-token",
            post(of_group::new_token).delete(of_group::remove_token),
        )
        .route("/me/runners", get(my_list).post(my_register))
        .route("/me/runners/{id}", patch(my_rename).delete(my_revoke))
        .route(
            "/me/runner-registration-token",
            post(my_new_token).delete(my_remove_token),
        )
}

#[cfg(test)]
mod constant_time_eq_tests {
    use super::constant_time_eq;

    #[test]
    fn equal_strings_are_equal() {
        assert!(constant_time_eq("abc123", "abc123"));
    }

    #[test]
    fn different_strings_of_the_same_length_are_not_equal() {
        assert!(!constant_time_eq("abc123", "abc124"));
    }

    #[test]
    fn strings_of_different_lengths_are_not_equal() {
        assert!(!constant_time_eq("abc", "abc123"));
    }
}
