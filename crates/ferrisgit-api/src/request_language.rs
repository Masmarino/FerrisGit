use std::convert::Infallible;

use axum::body::to_bytes;
use axum::extract::FromRequestParts;
use axum::http::header::ACCEPT_LANGUAGE;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use ferrisgit_domain::language::Language;

/// The language of whoever sends the request, from `Accept-Language`: the interface sends the one it is shown in, a
/// browser that opens a page the ones it is set to. `None` when the header is missing or names no translated language.
#[derive(Debug, Clone, Copy)]
pub struct RequestLanguage(pub Option<Language>);

impl RequestLanguage {
    pub fn of(headers: &HeaderMap) -> Self {
        let accepted = headers
            .get_all(ACCEPT_LANGUAGE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect::<Vec<_>>()
            .join(",");
        Self(Language::negotiate(&accepted))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for RequestLanguage {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self::of(&parts.headers))
    }
}

/// How `frontend/src/index.html` starts. The code it is replaced with has two letters too, so `Content-Length` holds.
const SHELL_LANGUAGE: &[u8] = b"<html lang=\"en\"";

/// Announces the reader's language in the application shell, for whoever reads the page before its scripts run or
/// without running them. The interface chooses its own language once it has started.
pub async fn localize_shell(response: Response, language: Language) -> Response {
    let (mut parts, body) = response.into_parts();
    parts
        .headers
        .append(header::VARY, HeaderValue::from_static("accept-language"));
    parts.headers.insert(
        header::CONTENT_LANGUAGE,
        HeaderValue::from_static(language.code()),
    );
    let mut page = match to_bytes(body, usize::MAX).await {
        Ok(page) => page.to_vec(),
        Err(error) => {
            tracing::error!(%error, "could not read the application shell");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    if let Some(start) = page
        .windows(SHELL_LANGUAGE.len())
        .position(|window| window == SHELL_LANGUAGE)
    {
        let code = start + SHELL_LANGUAGE.len() - 3;
        page[code..code + 2].copy_from_slice(language.code().as_bytes());
    }
    Response::from_parts(parts, page.into())
}
