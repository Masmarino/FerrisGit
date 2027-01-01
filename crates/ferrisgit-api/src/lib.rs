pub mod artifact_sweep;
pub mod auth_middleware;
pub mod authz;
pub mod client_ip;
pub mod config;
pub mod error;
pub mod finding_sweep;
pub mod first_setup_lock;
pub mod git_auth;
pub mod log_retention_sweep;
pub mod login_rate_limiter;
pub mod mfa_rate_limiter;
pub mod openapi;
pub mod pending_account_sweep;
pub mod pipeline_scheduler;
pub mod request_language;
pub mod routes;
pub mod state;
pub mod token_scopes;

use std::path::Path;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::language::Language;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::request_language::{RequestLanguage, localize_shell};
use crate::state::AppState;

/// The JWT lives in localStorage, so an XSS bug could read it; the CSP limits the damage by locking down
/// object-src, base-uri, form-action and frame-ancestors. script-src falls back to default-src 'self'. style-src needs
/// 'unsafe-inline' because Angular injects component styles as <style> tags. X-Frame-Options repeats
/// frame-ancestors for browsers without CSP.
fn security_headers() -> [(HeaderName, HeaderValue); 4] {
    [
        (
            HeaderName::from_static("content-security-policy"),
            HeaderValue::from_static(
                "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'",
            ),
        ),
        (
            HeaderName::from_static("x-frame-options"),
            HeaderValue::from_static("DENY"),
        ),
        (
            HeaderName::from_static("x-content-type-options"),
            HeaderValue::from_static("nosniff"),
        ),
        (
            HeaderName::from_static("referrer-policy"),
            HeaderValue::from_static("no-referrer"),
        ),
    ]
}

/// Git smart-HTTP and the SPA share the root URL space and only a `.git` path segment tells them apart. A wildcard
/// route would win over the SPA fallback and swallow its URLs, hence the manual dispatch in the fallback.
pub fn build_router(state: AppState, static_dir: &Path) -> Router {
    // No trailing-slash redirect: /docs and /docs/<section> are asset folders but also SPA routes, and with no
    // index.html in them they have to fall through to the shell.
    let spa_fallback = ServeDir::new(static_dir)
        .redirect_to_trailing_slash(false)
        .fallback(ServeFile::new(static_dir.join("index.html")));
    let static_dir = static_dir.to_path_buf();

    let mut router = Router::new()
        .route("/health", get(routes::health))
        .route("/robots.txt", get(routes::public::robots_txt))
        .nest(
            "/api",
            routes::api_router(state.clone()).fallback(unknown_api_route),
        )
        .fallback(move |State(state): State<AppState>, req: Request| {
            let spa_fallback = spa_fallback.clone();
            let static_dir = static_dir.clone();
            async move {
                if routes::git_http::is_git_request_path(req.uri().path()) {
                    routes::git_http::git_smart_http(state, req).await
                } else {
                    let keeps_its_name = keeps_its_name_when_it_changes(req.uri().path());
                    let names_a_file = names_a_static_file(&static_dir, req.uri().path());
                    let RequestLanguage(language) = RequestLanguage::of(req.headers());
                    match spa_fallback.oneshot(req).await {
                        Ok(mut res) => {
                            let is_html = res
                                .headers()
                                .get(axum::http::header::CONTENT_TYPE)
                                .is_some_and(|v| v.as_bytes().starts_with(b"text/html"));
                            if is_html && names_a_file {
                                *res.status_mut() = StatusCode::NOT_FOUND;
                            }
                            // Without Cache-Control, a browser may keep the file of a previous version for days: a shell
                            // that points at bundles that are gone, or translations without the new texts.
                            if is_html || keeps_its_name {
                                res.headers_mut().insert(
                                    axum::http::header::CACHE_CONTROL,
                                    HeaderValue::from_static("no-cache"),
                                );
                            }
                            let res = res.into_response();
                            if is_html {
                                localize_shell(res, language.unwrap_or(Language::FALLBACK)).await
                            } else {
                                res
                            }
                        }
                        Err(never) => match never {},
                    }
                }
            }
        })
        .layer(TraceLayer::new_for_http());
    for (name, value) in security_headers() {
        router = router.layer(SetResponseHeaderLayer::overriding(name, value));
    }
    router
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            routes::public::robots_tag,
        ))
        // Merged after the layer on purpose: robots_tag hits the database on every response, and liveness shouldn't
        // fail during a database outage.
        .merge(probe_routes())
        .with_state(state)
}

/// Without it an unknown API path would fall through to the pages and answer 200 with the shell.
async fn unknown_api_route() -> error::ApiError {
    DomainError::NotFound("no such API route".to_string()).into()
}

/// Whether the content behind a path can change from one version to the next. Not that of the bundles, which carry a hash
/// of it (`main-ZGK4OI5A.js`), nor in practice that of the fonts, which would delay the text at every visit.
fn keeps_its_name_when_it_changes(path: &str) -> bool {
    let path = path.trim_start_matches('/');
    let is_bundle = !path.contains('/')
        && path.contains('-')
        && (path.ends_with(".js") || path.ends_with(".css"));
    !is_bundle && !path.starts_with("fonts/")
}

/// Whether a path asks for a frontend file rather than a page: a name with an extension, at the root or in one of the
/// frontend's own folders. A missing one must stay a 404, or a tab left open over a deploy would take the shell for its
/// script. Elsewhere an extension proves nothing: `/repositories/a/b/-/blob/main/x.rs` is a page.
fn names_a_static_file(static_dir: &Path, path: &str) -> bool {
    let path = path.trim_start_matches('/');
    let name = path.rsplit('/').next().unwrap_or_default();
    // The shell itself is a page, whatever name it's asked by.
    if !name.contains('.') || path == "index.html" {
        return false;
    }
    match path.split_once('/') {
        None => true,
        Some((folder, _)) => static_dir.join(folder).is_dir(),
    }
}

/// Kubernetes probes: `/healthz` says the process runs, `/readyz` that the database answers.
fn probe_routes() -> Router<AppState> {
    Router::new()
        .route("/healthz", get(routes::health))
        .route("/readyz", get(routes::ready))
}
