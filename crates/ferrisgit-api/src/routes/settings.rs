use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::NoContent;
use ferrisgit_application::use_cases::update_system_settings::UpdateSystemSettingsUseCase;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job_artifacts::MAX_ARTIFACT_SIZE_MB_LIMIT;
use ferrisgit_domain::merge_executor::MergeMethod;
use ferrisgit_domain::public_pages::{PublicPagesSettings, PublicPagesSettingsUpdate};
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_domain::settings::{
    CiVariable, ExecutionEngine, NewCiVariable, RepositorySettings, RepositorySettingsUpdate,
    SystemSettings, SystemSettingsUpdate, is_env_name,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::{AdminUser, AuthUser, is_access_token};
use crate::authz::require_role_by_id;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, delete, get, put};
use crate::state::AppState;

fn deserialize_some<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct SystemSettingsResponse {
    execution_engine: String,
    k8s_namespace: Option<String>,
    k8s_cache_storage_class: Option<String>,
    // Only says whether a token is set. It's stored hashed and never sent back.
    runner_registration_token_configured: bool,
    log_retention_days: Option<i32>,
    max_concurrent_jobs: Option<i32>,
    jwt_ttl_hours: i32,
    max_push_size_mb: i32,
    max_artifact_size_mb: i32,
    max_repository_size_mb: Option<i32>,
    max_repositories_per_user: Option<i32>,
    registration_enabled: bool,
    public_pages_enabled: bool,
    seo_indexing_enabled: bool,
    docker_in_jobs: bool,
    // Not persisted, detected at boot so the admin UI can pre-fill the k8s settings.
    detected_k8s_namespace: Option<String>,
    detected_k8s_default_storage_class: Option<String>,
}

impl SystemSettingsResponse {
    fn from_settings(
        s: SystemSettings,
        registration_enabled: bool,
        docker_in_jobs: bool,
        public_pages: PublicPagesSettings,
        state: &AppState,
    ) -> Self {
        Self {
            execution_engine: s.execution_engine.as_str().to_string(),
            k8s_namespace: s.k8s_namespace,
            k8s_cache_storage_class: s.k8s_cache_storage_class,
            runner_registration_token_configured: s.runner_registration_token.is_some(),
            log_retention_days: s.log_retention_days,
            max_concurrent_jobs: s.max_concurrent_jobs,
            jwt_ttl_hours: s.jwt_ttl_hours,
            max_push_size_mb: s.max_push_size_mb,
            max_artifact_size_mb: s.max_artifact_size_mb,
            max_repository_size_mb: s.max_repository_size_mb,
            max_repositories_per_user: s.max_repositories_per_user,
            registration_enabled,
            public_pages_enabled: public_pages.public_pages_enabled,
            seo_indexing_enabled: public_pages.seo_indexing_enabled,
            docker_in_jobs,
            detected_k8s_namespace: state.detected_k8s_namespace.clone(),
            detected_k8s_default_storage_class: state.detected_k8s_default_storage_class.clone(),
        }
    }
}

#[derive(Deserialize, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct SystemSettingsUpdateRequest {
    #[serde(default)]
    execution_engine: Option<String>,
    #[serde(default, deserialize_with = "deserialize_some")]
    k8s_namespace: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    k8s_cache_storage_class: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    runner_registration_token: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    log_retention_days: Option<Option<i32>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    max_concurrent_jobs: Option<Option<i32>>,
    #[serde(default)]
    jwt_ttl_hours: Option<i32>,
    #[serde(default)]
    max_push_size_mb: Option<i32>,
    #[serde(default)]
    max_artifact_size_mb: Option<i32>,
    #[serde(default, deserialize_with = "deserialize_some")]
    max_repository_size_mb: Option<Option<i32>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    max_repositories_per_user: Option<Option<i32>>,
    #[serde(default)]
    registration_enabled: Option<bool>,
    #[serde(default)]
    public_pages_enabled: Option<bool>,
    #[serde(default)]
    seo_indexing_enabled: Option<bool>,
    #[serde(default)]
    docker_in_jobs: Option<bool>,
}

impl SystemSettingsUpdateRequest {
    fn into_domain(self) -> Result<SystemSettingsUpdate, DomainError> {
        Ok(SystemSettingsUpdate {
            execution_engine: self
                .execution_engine
                .map(|s| ExecutionEngine::parse(&s))
                .transpose()?,
            k8s_namespace: self.k8s_namespace,
            k8s_cache_storage_class: self.k8s_cache_storage_class,
            runner_registration_token: self.runner_registration_token,
            log_retention_days: self.log_retention_days,
            max_concurrent_jobs: self.max_concurrent_jobs,
            jwt_ttl_hours: self.jwt_ttl_hours,
            max_push_size_mb: self.max_push_size_mb,
            max_artifact_size_mb: self.max_artifact_size_mb,
            max_repository_size_mb: self.max_repository_size_mb,
            max_repositories_per_user: self.max_repositories_per_user,
        })
    }
}

async fn get_admin_settings(
    AdminUser(_admin_id): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<SystemSettingsResponse>, ApiError> {
    let settings = state.system_settings.get().await?;
    let registration_enabled = state.registration_settings.is_enabled().await?;
    let docker_in_jobs = state.docker_in_jobs.is_enabled().await?;
    let public_pages = state.public_pages_settings.get().await?;
    Ok(Json(SystemSettingsResponse::from_settings(
        settings,
        registration_enabled,
        docker_in_jobs,
        public_pages,
        &state,
    )))
}

async fn update_admin_settings(
    AdminUser(_admin_id): AdminUser,
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SystemSettingsUpdateRequest>,
) -> Result<Json<SystemSettingsResponse>, ApiError> {
    // It adds runners, which outlive the token.
    if matches!(req.runner_registration_token, Some(Some(_))) && is_access_token(&headers) {
        return Err(DomainError::Forbidden(
            "an API token can't set the registration token of runners".to_string(),
        )
        .into());
    }
    if let Some(hours) = req.jwt_ttl_hours
        && !(1..=720).contains(&hours)
    {
        return Err(
            DomainError::Validation("jwt_ttl_hours must be between 1 and 720".to_string()).into(),
        );
    }
    if let Some(size) = req.max_artifact_size_mb
        && !(1..=MAX_ARTIFACT_SIZE_MB_LIMIT).contains(&size)
    {
        return Err(DomainError::Validation(format!(
            "max_artifact_size_mb must be between 1 and {MAX_ARTIFACT_SIZE_MB_LIMIT}"
        ))
        .into());
    }
    if req
        .max_repository_size_mb
        .flatten()
        .is_some_and(|size| size < 1)
    {
        return Err(DomainError::Validation(
            "max_repository_size_mb must be at least 1".to_string(),
        )
        .into());
    }
    if req
        .max_repositories_per_user
        .flatten()
        .is_some_and(|count| count < 0)
    {
        return Err(DomainError::Validation(
            "max_repositories_per_user can't be negative".to_string(),
        )
        .into());
    }
    let registration_enabled = req.registration_enabled;
    let docker_in_jobs = req.docker_in_jobs;
    let public_pages_update = PublicPagesSettingsUpdate {
        public_pages_enabled: req.public_pages_enabled,
        seo_indexing_enabled: req.seo_indexing_enabled,
    };
    let update = req.into_domain()?;
    let use_case =
        UpdateSystemSettingsUseCase::new(state.system_settings.clone(), state.token_issuer.clone());
    let settings = use_case.execute(update).await?;
    if let Some(enabled) = registration_enabled {
        state.registration_settings.set_enabled(enabled).await?;
    }
    let registration_enabled = state.registration_settings.is_enabled().await?;
    if let Some(enabled) = docker_in_jobs {
        state.docker_in_jobs.set_enabled(enabled).await?;
    }
    let docker_in_jobs = state.docker_in_jobs.is_enabled().await?;
    let public_pages = state
        .public_pages_settings
        .update(public_pages_update)
        .await?;
    Ok(Json(SystemSettingsResponse::from_settings(
        settings,
        registration_enabled,
        docker_in_jobs,
        public_pages,
        &state,
    )))
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct PublicSettingsResponse {
    execution_engine: String,
    /// Whether jobs get a Docker daemon.
    docker_in_jobs: bool,
}

async fn get_public_settings(
    AuthUser(_user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<PublicSettingsResponse>, ApiError> {
    let settings = state.system_settings.get().await?;
    Ok(Json(PublicSettingsResponse {
        execution_engine: settings.execution_engine.as_str().to_string(),
        docker_in_jobs: state.docker_in_jobs.is_enabled().await?,
    }))
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct RepositorySettingsResponse {
    pipeline_file_path: String,
    ci_enabled: bool,
    required_approvals: i32,
    pipeline_must_succeed: bool,
    default_merge_method: &'static str,
}

impl From<RepositorySettings> for RepositorySettingsResponse {
    fn from(s: RepositorySettings) -> Self {
        Self {
            pipeline_file_path: s.pipeline_file_path,
            ci_enabled: s.ci_enabled,
            required_approvals: s.required_approvals,
            pipeline_must_succeed: s.pipeline_must_succeed,
            default_merge_method: s.default_merge_method.as_str(),
        }
    }
}

#[derive(Deserialize, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct RepositorySettingsUpdateRequest {
    #[serde(default)]
    pipeline_file_path: Option<String>,
    #[serde(default)]
    ci_enabled: Option<bool>,
    #[serde(default)]
    required_approvals: Option<i32>,
    #[serde(default)]
    pipeline_must_succeed: Option<bool>,
    default_merge_method: Option<String>,
}

async fn get_repository_settings(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
) -> Result<Json<RepositorySettingsResponse>, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    Ok(Json(
        state
            .repository_settings
            .get_or_create_default(repository_id)
            .await?
            .into(),
    ))
}

async fn update_repository_settings(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<RepositorySettingsUpdateRequest>,
) -> Result<Json<RepositorySettingsResponse>, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    if let Some(n) = req.required_approvals
        && n < 0
    {
        return Err(
            DomainError::Validation("required_approvals must not be negative".to_string()).into(),
        );
    }
    let update = RepositorySettingsUpdate {
        pipeline_file_path: req.pipeline_file_path,
        ci_enabled: req.ci_enabled,
        required_approvals: req.required_approvals,
        pipeline_must_succeed: req.pipeline_must_succeed,
        default_merge_method: req
            .default_merge_method
            .map(|method| MergeMethod::parse(&method))
            .transpose()?,
    };
    Ok(Json(
        state
            .repository_settings
            .update(repository_id, update)
            .await?
            .into(),
    ))
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct CiVariableResponse {
    id: Uuid,
    key: String,
    masked: bool,
    protected: bool,
}

impl From<CiVariable> for CiVariableResponse {
    fn from(v: CiVariable) -> Self {
        Self {
            id: v.id,
            key: v.key,
            masked: v.masked,
            protected: v.protected,
        }
    }
}

async fn list_ci_variables(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
) -> Result<Json<Vec<CiVariableResponse>>, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let vars = state
        .repository_settings
        .list_ci_variables(repository_id)
        .await?;
    Ok(Json(vars.into_iter().map(Into::into).collect()))
}

#[derive(Deserialize, JsonSchema)]
struct SetCiVariableRequest {
    key: String,
    value: String,
    #[serde(default = "default_masked")]
    masked: bool,
    /// Left out, a new variable is protected and an existing one stays as it is.
    protected: Option<bool>,
}

fn default_masked() -> bool {
    true
}

/// Every job receives them, and each masked one is looked for in every log.
const MAX_CI_VARIABLES: usize = 200;
const MAX_CI_VARIABLE_BYTES: usize = 64 * 1024;

/// What a variable and a secret have in common: they are the same rows.
async fn check_ci_variable(
    state: &AppState,
    repository_id: Uuid,
    key: &str,
    value: &str,
) -> Result<(), DomainError> {
    if value.len() > MAX_CI_VARIABLE_BYTES {
        return Err(DomainError::Validation(format!(
            "the value of a CI variable is {} KiB at most",
            MAX_CI_VARIABLE_BYTES / 1024
        )));
    }
    let variables = state
        .repository_settings
        .list_ci_variables(repository_id)
        .await?;
    if variables.len() >= MAX_CI_VARIABLES && !variables.iter().any(|v| v.key == key) {
        return Err(DomainError::Validation(format!(
            "a repository has {MAX_CI_VARIABLES} CI variables at most, secrets included"
        )));
    }
    Ok(())
}

async fn set_ci_variable(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<SetCiVariableRequest>,
) -> Result<Json<CiVariableResponse>, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    if !is_env_name(&req.key) {
        return Err(DomainError::Validation(
            "a CI variable name is letters, digits and _, not starting with a digit".to_string(),
        )
        .into());
    }
    check_ci_variable(&state, repository_id, &req.key, &req.value).await?;
    let variable = state
        .repository_settings
        .set_ci_variable(NewCiVariable {
            repository_id,
            key: req.key,
            plaintext_value: req.value,
            masked: req.masked,
            protected: req.protected,
        })
        .await?;
    Ok(Json(variable.into()))
}

#[derive(Deserialize, JsonSchema)]
struct SetCiVariableProtectionRequest {
    protected: bool,
}

async fn set_ci_variable_protection(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, id)): Path<(Uuid, Uuid)>,
    Json(req): Json<SetCiVariableProtectionRequest>,
) -> Result<Json<CiVariableResponse>, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let variable = state
        .repository_settings
        .set_ci_variable_protection(id, repository_id, req.protected)
        .await?;
    Ok(Json(variable.into()))
}

async fn delete_ci_variable(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, id)): Path<(Uuid, Uuid)>,
) -> Result<NoContent, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    state
        .repository_settings
        .delete_ci_variable(id, repository_id)
        .await?;
    Ok(NoContent)
}

#[derive(Serialize, JsonSchema)]
struct CiSecretResponse {
    id: Uuid,
    key: String,
    protected: bool,
}

impl From<CiVariable> for CiSecretResponse {
    fn from(v: CiVariable) -> Self {
        Self {
            id: v.id,
            key: v.key,
            protected: v.protected,
        }
    }
}

async fn list_ci_secrets(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
) -> Result<Json<Vec<CiSecretResponse>>, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let variables = state
        .repository_settings
        .list_ci_variables(repository_id)
        .await?;
    Ok(Json(
        variables
            .into_iter()
            .filter(|variable| variable.masked)
            .map(Into::into)
            .collect(),
    ))
}

#[derive(Deserialize, JsonSchema)]
struct SetCiSecretRequest {
    value: String,
    protected: Option<bool>,
}

async fn set_ci_secret(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, key)): Path<(Uuid, String)>,
    Json(req): Json<SetCiSecretRequest>,
) -> Result<Json<CiSecretResponse>, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    if !is_env_name(&key) {
        return Err(DomainError::Validation(
            "a CI secret name is letters, digits and _, not starting with a digit".to_string(),
        )
        .into());
    }
    // An empty value can't be masked in the logs, so it couldn't be what a secret promises.
    if req.value.is_empty() {
        return Err(DomainError::Validation("a CI secret can't be empty".to_string()).into());
    }
    check_ci_variable(&state, repository_id, &key, &req.value).await?;
    let secret = state
        .repository_settings
        .set_ci_secret(repository_id, &key, &req.value, req.protected)
        .await?;
    Ok(Json(secret.into()))
}

async fn delete_ci_secret(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, key)): Path<(Uuid, String)>,
) -> Result<NoContent, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    state
        .repository_settings
        .delete_ci_secret(repository_id, &key)
        .await?;
    Ok(NoContent)
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/admin/settings",
            get(get_admin_settings, "Get the settings of the instance")
                .put(update_admin_settings, "Change the settings of the instance"),
        )
        .route(
            "/settings/public",
            get(get_public_settings, "Get how the instance runs jobs"),
        )
        .route(
            "/repositories/{repository_id}/settings",
            get(get_repository_settings, "Get the settings of a repository").put(
                update_repository_settings,
                "Change the settings of a repository",
            ),
        )
        .route(
            "/repositories/{repository_id}/ci-variables",
            get(list_ci_variables, "List the CI variables of a repository")
                .post(set_ci_variable, "Create or replace a CI variable"),
        )
        .route(
            "/repositories/{repository_id}/ci-variables/{id}",
            delete(delete_ci_variable, "Delete a CI variable").patch(
                set_ci_variable_protection,
                "Change the protection of a CI variable",
            ),
        )
        .route(
            "/repositories/{repository_id}/ci-secrets",
            get(list_ci_secrets, "List the CI secrets of a repository"),
        )
        .route(
            "/repositories/{repository_id}/ci-secrets/{key}",
            put(set_ci_secret, "Create or replace a CI secret")
                .delete(delete_ci_secret, "Delete a CI secret"),
        )
}
