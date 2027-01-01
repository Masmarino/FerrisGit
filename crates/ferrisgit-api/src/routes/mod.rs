use std::sync::LazyLock;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use ferrisgit_domain::health::{ComponentHealth, HealthCheckPort};
use schemars::JsonSchema;
use tower_http::set_header::SetResponseHeaderLayer;

use crate::openapi::{self, ApiRouter, get};
use crate::state::AppState;

pub mod access_tokens;
pub mod api_tokens;
pub mod audit_log;
pub mod auth;
pub(crate) mod closing_references;
pub mod collaborators;
pub mod dashboard;
pub mod findings;
pub mod git_http;
pub mod groups;
pub mod issue_types;
pub mod issues;
pub mod job_reports;
pub mod labels;
pub mod merge_requests;
pub mod metrics;
pub mod mfa;
pub mod milestones;
pub mod notifications;
pub mod pipeline_definitions;
pub mod pipeline_schedules;
pub mod pipelines;
pub mod protected_branches;
pub mod public;
pub mod push_mirrors;
pub mod reactions;
pub mod releases;
pub mod repositories;
pub mod resolve;
pub mod runner_jobs;
pub mod runners;
pub mod search;
pub mod settings;
pub mod smtp_settings;
pub mod summaries;
pub mod user_ref;
pub mod users;
pub mod webhooks;
pub mod wikis;

/// Liveness, served on `/health` and `/healthz`. Never touches the database, so an outage doesn't get the pod
/// restarted.
pub async fn health() -> &'static str {
    "ok"
}

/// How long `/readyz` waits for the database before answering 503, so the probe doesn't hang with it.
pub const READINESS_TIMEOUT: Duration = Duration::from_secs(2);

/// True if the database answers a trivial query within `timeout`. Same check as Admin > Health.
pub async fn database_answers(check: &dyn HealthCheckPort, timeout: Duration) -> bool {
    tokio::time::timeout(timeout, check.check())
        .await
        .is_ok_and(|health| health.status == ComponentHealth::Up)
}

/// Readiness: the database answers. The 503 has no detail, that's for the Admin > Health page.
pub async fn ready(State(state): State<AppState>) -> (StatusCode, &'static str) {
    if database_answers(state.health_check.as_ref(), READINESS_TIMEOUT).await {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable")
    }
}

/// For `Option<Option<T>>` fields with `#[serde(default)]`: absent is `None`, `null` is `Some(None)`, a value is
/// `Some(Some(v))`. Plain serde treats absent and `null` alike, so a field left out of a full-replace PATCH would
/// silently clear stored data.
pub fn deserialize_present<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// The routes of a signed-in user, a runner or a job, and those that sign in.
fn own_routes() -> ApiRouter {
    ApiRouter::new()
        .merge(auth::router())
        .merge(mfa::router())
        .merge(api_tokens::router())
        .merge(access_tokens::router())
        .merge(repositories::router())
        .merge(collaborators::router())
        .merge(dashboard::router())
        .merge(groups::router())
        .merge(resolve::router())
        .merge(runners::router())
        .merge(runner_jobs::router())
        .merge(pipeline_definitions::router())
        .merge(pipelines::router())
        .merge(job_reports::router())
        .merge(findings::router())
        .merge(pipeline_schedules::router())
        .merge(push_mirrors::router())
        .merge(protected_branches::router())
        .merge(releases::router())
        .merge(merge_requests::router())
        .merge(audit_log::router())
        .merge(metrics::router())
        .merge(issues::router())
        .merge(issue_types::router())
        .merge(reactions::router())
        .merge(labels::router())
        .merge(milestones::router())
        .merge(notifications::router())
        .merge(settings::router())
        .merge(smtp_settings::router())
        .merge(users::router())
        .merge(search::router())
        .merge(webhooks::router())
        .merge(wikis::router())
        .route("/version", get(version, "Get the version of FerrisGit"))
        .route(
            "/openapi.json",
            get(openapi_document, "Get this description")
                .answers_json::<serde_json::Map<String, serde_json::Value>>(200),
        )
}

pub fn api_router(state: AppState) -> Router<AppState> {
    public::guarded(public::router(), state)
        .merge(own_routes())
        .into_router()
        // What someone reads must not stay on a shared computer. A route that knows better says so itself.
        .layer(SetResponseHeaderLayer::if_not_present(
            CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
}

/// The OpenAPI description of every route of [`api_router`].
pub fn api_description() -> serde_json::Value {
    openapi::document(&public::router().merge(own_routes()).into_routes())
}

/// Public, as `docs/api` is: it says nothing of this instance but its release.
async fn openapi_document() -> Response {
    static DOCUMENT: LazyLock<Bytes> = LazyLock::new(|| api_description().to_string().into());
    ([(CONTENT_TYPE, "application/json")], DOCUMENT.clone()).into_response()
}

#[derive(serde::Serialize, JsonSchema)]
pub struct VersionResponse {
    version: &'static str,
}

/// The running release, shown at the foot of the app's navigation. Public: it says no more than the release notes.
pub async fn version() -> Json<VersionResponse> {
    Json(VersionResponse {
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrisgit_domain::health::DatabaseHealth;

    struct FakeCheck {
        answer: ComponentHealth,
        delay: Duration,
    }

    #[async_trait::async_trait]
    impl HealthCheckPort for FakeCheck {
        async fn check(&self) -> DatabaseHealth {
            tokio::time::sleep(self.delay).await;
            DatabaseHealth {
                status: self.answer.clone(),
                response_time_ms: 0,
                active_connections: 0,
                max_connections: 10,
                server_version: None,
            }
        }
    }

    fn check(answer: ComponentHealth, delay_ms: u64) -> FakeCheck {
        FakeCheck {
            answer,
            delay: Duration::from_millis(delay_ms),
        }
    }

    #[tokio::test]
    async fn a_database_that_answers_up_in_time_is_ready() {
        let up = check(ComponentHealth::Up, 0);
        assert!(database_answers(&up, Duration::from_secs(1)).await);
    }

    #[tokio::test]
    async fn a_database_reporting_down_is_not_ready() {
        let down = check(ComponentHealth::Down("connection refused".into()), 0);
        assert!(!database_answers(&down, Duration::from_secs(1)).await);
    }

    #[tokio::test]
    async fn a_database_slower_than_the_timeout_is_not_ready() {
        let slow = check(ComponentHealth::Up, 500);
        assert!(!database_answers(&slow, Duration::from_millis(50)).await);
    }
}
