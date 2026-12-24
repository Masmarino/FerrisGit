use axum::Json;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use ferrisgit_application::use_cases::audit_log::{
    AuditLogUseCase, CSV_HEADER, RawAuditFilter, parse_filter,
};
use ferrisgit_domain::audit::{AuditEntry, AuditUser};
use futures_util::{StreamExt, stream};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AdminUser;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get};
use crate::state::AppState;

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct AuditLogQuery {
    /// Keeps the events whose username or repository contains this text.
    q: Option<String>,
    /// Event types, comma-separated.
    #[serde(rename = "type")]
    types: Option<String>,
    /// Included.
    #[schemars(with = "Option<DateTime<Utc>>")]
    from: Option<String>,
    /// Excluded.
    #[schemars(with = "Option<DateTime<Utc>>")]
    to: Option<String>,
    /// From 1.
    #[schemars(with = "Option<u32>")]
    page: Option<String>,
    /// 50 when left out, 100 at most.
    #[schemars(with = "Option<u32>")]
    per_page: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct AuditUserResponse {
    id: Uuid,
    username: Option<String>,
    deleted: bool,
}

impl From<AuditUser> for AuditUserResponse {
    fn from(user: AuditUser) -> Self {
        Self {
            id: user.id,
            username: user.username,
            deleted: user.deleted,
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct AuditEventResponse {
    id: i64,
    occurred_at: DateTime<Utc>,
    #[serde(rename = "type")]
    event_type: String,
    actor: Option<AuditUserResponse>,
    user: Option<AuditUserResponse>,
    typed_username: Option<String>,
    repositories: Vec<String>,
    token_id: Option<Uuid>,
}

impl From<AuditEntry> for AuditEventResponse {
    fn from(entry: AuditEntry) -> Self {
        Self {
            id: entry.id,
            occurred_at: entry.occurred_at,
            event_type: entry.event_type,
            actor: entry.actor.map(Into::into),
            user: entry.user.map(Into::into),
            typed_username: entry.typed_username,
            repositories: entry.repositories,
            token_id: entry.token_id,
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct AuditLogResponse {
    items: Vec<AuditEventResponse>,
    total: i64,
    page: u32,
    per_page: u32,
}

impl AuditLogQuery {
    fn split(self) -> (RawAuditFilter, Option<String>, Option<String>) {
        let filter = RawAuditFilter {
            q: self.q,
            types: self.types,
            from: self.from,
            to: self.to,
        };
        (filter, self.page, self.per_page)
    }
}

async fn list(
    AdminUser(_admin_id): AdminUser,
    State(state): State<AppState>,
    Query(query): Query<AuditLogQuery>,
) -> Result<Json<AuditLogResponse>, ApiError> {
    let (filter, page, per_page) = query.split();
    let log = AuditLogUseCase::new(state.audit_log.clone())
        .page(filter, page, per_page)
        .await?;
    Ok(Json(AuditLogResponse {
        items: log.entries.into_iter().map(Into::into).collect(),
        total: log.total,
        page: log.page,
        per_page: log.per_page,
    }))
}

/// Every matching event, sent as it is read. If the database fails on the way, the connection breaks instead of ending
/// normally, so that a shortened file never passes for a complete one.
async fn export(
    AdminUser(_admin_id): AdminUser,
    State(state): State<AppState>,
    Query(query): Query<AuditLogQuery>,
) -> Result<Response, ApiError> {
    let filter = parse_filter(query.split().0)?;
    let log = AuditLogUseCase::new(state.audit_log.clone());
    let lines = stream::try_unfold((log, filter, None), |(log, filter, before)| async move {
        let batch = log.csv_batch(&filter, before).await.map_err(|error| {
            tracing::error!(%error, "the export of the audit log stopped before its end");
            std::io::Error::other("the export failed")
        })?;
        Ok::<_, std::io::Error>(batch.map(|(lines, last)| (lines, (log, filter, Some(last)))))
    });
    let body = Body::from_stream(stream::iter([Ok(CSV_HEADER.to_string())]).chain(lines));
    let file_name = format!("audit-log-{}.csv", Utc::now().format("%Y-%m-%d"));
    let headers = [
        (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
        (
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{file_name}\""),
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
    ];
    Ok((headers, body).into_response())
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/admin/audit-log",
            get(list, "List the events of the audit log"),
        )
        .route(
            "/admin/audit-log/export",
            get(export, "Export the audit log as CSV").answers_file("text/csv"),
        )
}
