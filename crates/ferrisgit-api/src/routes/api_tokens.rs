use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use ferrisgit_application::email_templates::{self, LastingAccess};
use ferrisgit_application::use_cases::create_api_token::CreateApiTokenUseCase;
use ferrisgit_domain::audit::SecurityEvent;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, delete, post};
use crate::request_language::RequestLanguage;
use crate::routes::mfa::{confirm_password, notify};
use crate::state::AppState;

#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "CreateGitTokenRequest")]
#[serde(rename_all = "camelCase")]
struct CreateTokenRequest {
    name: String,
    current_password: Option<String>,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "CreatedGitTokenResponse")]
struct CreateTokenResponse {
    id: Uuid,
    name: String,
    token: String,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "GitTokenResponse")]
struct TokenSummary {
    id: Uuid,
    name: String,
    created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
}

async fn create(
    AuthUser(user_id): AuthUser,
    RequestLanguage(requested): RequestLanguage,
    State(state): State<AppState>,
    Json(req): Json<CreateTokenRequest>,
) -> Result<Json<CreateTokenResponse>, ApiError> {
    confirm_password(&state, user_id, req.current_password.as_deref()).await?;
    let use_case = CreateApiTokenUseCase::new(state.api_tokens.clone());
    let (token, plain) = use_case.execute(user_id, req.name).await?;
    let event = SecurityEvent::GitTokenCreated {
        user_id,
        token_id: token.id,
    };
    state
        .events
        .publish_security_event(event, Some(user_id))
        .await
        .ok();
    notify(&state, user_id, requested, |language, username| {
        email_templates::access_added(language, username, LastingAccess::GitToken, &token.name)
    })
    .await;
    Ok(Json(CreateTokenResponse {
        id: token.id,
        name: token.name,
        token: plain,
    }))
}

async fn list(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<TokenSummary>>, ApiError> {
    let tokens = state.api_tokens.list_for_user(user_id).await?;
    Ok(Json(
        tokens
            .into_iter()
            .map(|t| TokenSummary {
                id: t.id,
                name: t.name,
                created_at: t.created_at,
                last_used_at: t.last_used_at,
            })
            .collect(),
    ))
}

async fn revoke(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<(), ApiError> {
    state.api_tokens.revoke(id, user_id).await?;
    let event = SecurityEvent::GitTokenRevoked {
        user_id,
        token_id: id,
    };
    state
        .events
        .publish_security_event(event, Some(user_id))
        .await
        .ok();
    Ok(())
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/tokens",
            post(create, "Create a Git token").get(list, "List your Git tokens"),
        )
        .route("/tokens/{id}", delete(revoke, "Revoke a Git token"))
}
