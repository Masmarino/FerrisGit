//! Reports a job attaches to its pipeline (#7): sent by the job's script with its `CI_JOB_TOKEN`, read by whoever can
//! read the pipeline.

use std::collections::HashMap;
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job_reports::{JobReport, MAX_REPORT_BYTES, ReportFormat};
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get, post};
use crate::routes::pipelines::find_accessible_pipeline;
use crate::state::AppState;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ReportResponse {
    id: Uuid,
    job_id: Uuid,
    /// `null` once the job is gone.
    job_name: Option<String>,
    format: ReportFormat,
    name: String,
    size_bytes: i64,
    created_at: DateTime<Utc>,
    /// What the download is saved as.
    file_name: String,
}

impl ReportResponse {
    fn new(report: JobReport, job_name: Option<String>) -> Self {
        Self {
            file_name: report_file_name(job_name.as_deref().unwrap_or_default(), &report),
            id: report.id,
            job_id: report.job_id,
            job_name,
            format: report.format,
            name: report.name,
            size_bytes: report.size_bytes,
            created_at: report.created_at,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct AttachQuery {
    name: Option<String>,
}

fn too_large() -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(serde_json::json!({
            "error": format!("the report is larger than {} MiB", MAX_REPORT_BYTES / (1024 * 1024))
        })),
    )
        .into_response()
}

/// A report is held in memory while it is checked.
static UPLOADS: Semaphore = Semaphore::const_new(8);
const PLACE_TIMEOUT: Duration = Duration::from_secs(60);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(2 * 60);

/// Of the places above, those one job may hold or wait for: eight slow uploads would keep every other job out.
const TURNS_PER_JOB: usize = 2;
static TURNS: Mutex<Vec<Uuid>> = Mutex::new(Vec::new());

struct JobTurn(Uuid);

impl JobTurn {
    fn take(job_id: Uuid) -> Option<Self> {
        let mut turns = TURNS.lock().unwrap_or_else(|e| e.into_inner());
        if turns.iter().filter(|id| **id == job_id).count() >= TURNS_PER_JOB {
            return None;
        }
        turns.push(job_id);
        Some(Self(job_id))
    }
}

impl Drop for JobTurn {
    fn drop(&mut self) {
        let mut turns = TURNS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = turns.iter().position(|id| *id == self.0) {
            turns.swap_remove(at);
        }
    }
}

async fn attach(
    State(state): State<AppState>,
    Path((job_id, format)): Path<(Uuid, String)>,
    Query(query): Query<AttachQuery>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| DomainError::Unauthorized("expected Bearer token".to_string()))?;
    let reports = state.job_reports_use_case();
    // A job's token attaches to that job only: another job of the same pipeline is out of its reach too.
    if reports.job_of_token(token).await? != job_id {
        return Err(DomainError::NotFound("job".to_string()).into());
    }
    let format = ReportFormat::parse(&format)?;
    let busy = || {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, "30")],
            Json(serde_json::json!({ "error": "too many reports at once, try again later" })),
        )
            .into_response()
    };
    let Some(_turn) = JobTurn::take(job_id) else {
        return Ok(busy());
    };
    let Ok(Ok(_place)) = tokio::time::timeout(PLACE_TIMEOUT, UPLOADS.acquire()).await else {
        return Ok(busy());
    };
    let read = axum::body::to_bytes(body, MAX_REPORT_BYTES);
    let content = match tokio::time::timeout(UPLOAD_TIMEOUT, read).await {
        Ok(Ok(content)) => content,
        Ok(Err(_)) => return Ok(too_large()),
        Err(_) => return Ok(StatusCode::REQUEST_TIMEOUT.into_response()),
    };
    let report = reports
        .attach(job_id, format, query.name.as_deref(), &content, Utc::now())
        .await?;
    let job_name = state.jobs.find_by_id(job_id).await?.map(|job| job.name);
    Ok((
        StatusCode::CREATED,
        Json(ReportResponse::new(report, job_name)),
    )
        .into_response())
}

async fn list(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(pipeline_id): Path<Uuid>,
) -> Result<Json<Vec<ReportResponse>>, ApiError> {
    let (pipeline, _) =
        find_accessible_pipeline(&state, user_id, pipeline_id, CollaboratorRole::Reader).await?;
    let job_names: HashMap<Uuid, String> = state
        .jobs
        .list_for_pipeline(pipeline.id)
        .await?
        .into_iter()
        .map(|job| (job.id, job.name))
        .collect();
    let reports = state.job_reports_use_case().list(pipeline.id).await?;
    Ok(Json(
        reports
            .into_iter()
            .map(|report| {
                let job_name = job_names.get(&report.job_id).cloned();
                ReportResponse::new(report, job_name)
            })
            .collect(),
    ))
}

async fn download(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((pipeline_id, report_id)): Path<(Uuid, Uuid)>,
) -> Result<Response, ApiError> {
    let (pipeline, _) =
        find_accessible_pipeline(&state, user_id, pipeline_id, CollaboratorRole::Reader).await?;
    let report = state
        .job_reports_use_case()
        .find(pipeline.id, report_id)
        .await?;
    let path = state.job_report_storage.absolute_path(&report.disk_path);
    let file = tokio::fs::File::open(&path).await.map_err(|e| {
        tracing::warn!(%report_id, "failed to open a report: {e}");
        DomainError::NotFound("report".to_string())
    })?;
    let job_name = state
        .jobs
        .find_by_id(report.job_id)
        .await?
        .map(|job| job.name)
        .unwrap_or_default();
    let file_name = report_file_name(&job_name, &report);
    // Always a download, never shown in the browser: a report is whatever the job wrote.
    Ok((
        [
            (
                header::CONTENT_TYPE,
                report.encoding.content_type().to_string(),
            ),
            (header::CONTENT_LENGTH, report.size_bytes.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        Body::from_stream(tokio_util::io::ReaderStream::new(file)),
    )
        .into_response())
}

/// `<job>-<name>.<format>.<extension>`, with only the characters a file name and a header take.
fn report_file_name(job_name: &str, report: &JobReport) -> String {
    let job: String = job_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches(['-', '.'])
        .to_string();
    let job = if job.is_empty() {
        "job".to_string()
    } else {
        job
    };
    format!(
        "{job}-{}.{}.{}",
        report.name,
        report.format.as_str(),
        report.encoding.extension()
    )
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        // Its own limit applies, as the body is read.
        .route(
            "/jobs/{job_id}/reports/{format}",
            post(attach, "Attach a report to a running job")
                .with_job_token()
                .takes_file("*/*")
                .answers_json::<ReportResponse>(201)
                .layer(DefaultBodyLimit::disable()),
        )
        .route(
            "/pipelines/{id}/reports",
            get(list, "List the reports of a pipeline"),
        )
        .route(
            "/pipelines/{id}/reports/{report_id}",
            get(download, "Download a report").answers_file("*/*"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrisgit_domain::job_reports::ReportEncoding;

    #[test]
    fn a_report_downloads_under_a_name_that_says_what_it_is() {
        let report = JobReport {
            id: Uuid::new_v4(),
            job_id: Uuid::new_v4(),
            pipeline_id: Uuid::new_v4(),
            repository_id: Uuid::new_v4(),
            format: ReportFormat::Lcov,
            name: "rust".to_string(),
            encoding: ReportEncoding::Text,
            disk_path: String::new(),
            size_bytes: 1,
            created_at: Utc::now(),
        };
        assert_eq!(
            report_file_name("test: unit", &report),
            "test--unit-rust.lcov.info"
        );
        assert_eq!(report_file_name("\"", &report), "job-rust.lcov.info");
    }

    #[test]
    fn a_job_sends_two_reports_at_once_and_others_keep_their_turn() {
        let (job, other) = (Uuid::new_v4(), Uuid::new_v4());
        let first = JobTurn::take(job).unwrap();
        let _second = JobTurn::take(job).unwrap();
        assert!(JobTurn::take(job).is_none());
        assert!(JobTurn::take(other).is_some());
        drop(first);
        assert!(JobTurn::take(job).is_some());
    }
}
