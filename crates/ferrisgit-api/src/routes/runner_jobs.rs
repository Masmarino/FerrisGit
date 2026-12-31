use axum::Json;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, NoContent, Response};
use ferrisgit_application::token_hash::hash_token;
use ferrisgit_application::use_cases::claim_next_job::ClaimNextJobUseCase;
use ferrisgit_application::use_cases::job_artifacts::ArtifactUpload;
use ferrisgit_application::use_cases::job_environment::JobEnvironmentSource;
use ferrisgit_application::use_cases::report_job_result::{
    AppendJobLogsUseCase, ReportJobResultUseCase,
};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{Job, JobStatus};
use ferrisgit_domain::job_artifacts::{ArtifactsWhen, JobArtifact};
use ferrisgit_domain::job_containers::DOCKER_DAEMON_IMAGE;
use ferrisgit_domain::runner::RunnerExecutor;
use futures_util::StreamExt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::auth_middleware::RunnerAuth;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get, post};
use crate::routes::git_http::REPOSITORY_FULL;
use crate::state::AppState;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ClaimedJobResponse {
    id: Uuid,
    stage: String,
    name: String,
    /// Absent for a job that runs on the machine of a host runner.
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    script: Vec<String>,
    variables: BTreeMap<String, String>,
    /// What comes before the name in the clone URL: the owner, or the group's path (`acme/team`).
    repository_owner: String,
    repository_name: String,
    commit_sha: String,
    ci_variables: BTreeMap<String, String>,
    // The runner redacts these from every log line.
    masked_values: Vec<String>,
    /// The Docker daemon to start beside the job, when the admin gives jobs Docker. A runner too old to know it ignores
    /// it, and the job runs without.
    #[serde(skip_serializing_if = "Option::is_none")]
    docker_image: Option<&'static str>,
    /// What to upload once the script is over, when the job declares `artifacts`. A runner too old to know it uploads
    /// nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    artifacts: Option<ClaimedArtifacts>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ClaimedArtifacts {
    paths: Vec<String>,
    when: ArtifactsWhen,
}

/// What the runner says of itself when it asks for a job. Its tags are those it was registered with, not these.
#[derive(Deserialize, JsonSchema)]
struct ClaimRequest {
    /// A runner too old to say runs containers.
    executor: Option<RunnerExecutor>,
}

async fn claim(
    RunnerAuth {
        runner_id,
        scope,
        tags,
        executor: known_executor,
    }: RunnerAuth,
    State(state): State<AppState>,
    request: Option<Json<ClaimRequest>>,
) -> Result<Response, ApiError> {
    let executor = request
        .and_then(|Json(request)| request.executor)
        .unwrap_or(RunnerExecutor::Docker);
    // Before looking for a job: what it may take depends on it.
    if known_executor != Some(executor) {
        state.runners.set_executor(runner_id, executor).await?;
    }
    let use_case = ClaimNextJobUseCase::new(
        state.jobs.clone(),
        state.pipelines.clone(),
        state.pipeline_events.clone(),
        state.system_settings.clone(),
    );
    let Some(job) = use_case.execute(runner_id, scope, &tags).await? else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };

    let mut environment = state.job_environments.environment(&job).await?;
    // The script's own credentials: it attaches reports to this job, and to no other. The runner masks it in the log.
    let job_token = state.job_environments.issue_job_token(job.id).await?;
    environment.masked_values.push(job_token.clone());
    environment
        .ci_variables
        .insert("CI_JOB_TOKEN".to_string(), job_token);
    let (repository_owner, repository_name) = environment
        .repository_path
        .rsplit_once('/')
        .map(|(owner, name)| (owner.to_string(), name.to_string()))
        .ok_or_else(|| DomainError::Infrastructure("repository path without owner".to_string()))?;

    // A runner has no use for the value of a variable its job doesn't get, but masks each line of one it does.
    let is_given = |masked: &String| {
        let mut values = environment.ci_variables.values();
        values.any(|value| value == masked || value.lines().any(|line| line.trim() == masked))
    };
    let masked_values = environment
        .masked_values
        .into_iter()
        .filter(is_given)
        .collect();
    let in_a_container = job.image.is_some();
    Ok(Json(ClaimedJobResponse {
        id: job.id,
        stage: job.stage,
        name: job.name,
        image: job.image,
        script: job.script,
        variables: job.variables,
        repository_owner,
        repository_name,
        commit_sha: environment.commit_sha,
        ci_variables: environment.ci_variables,
        masked_values,
        docker_image: (environment.docker && in_a_container).then_some(DOCKER_DAEMON_IMAGE),
        artifacts: job.artifacts.map(|spec| ClaimedArtifacts {
            paths: spec.paths,
            when: spec.when,
        }),
    })
    .into_response())
}

#[derive(Serialize, JsonSchema)]
struct JobStatusResponse {
    status: JobStatus,
}

/// Where the job stands, for the runner that claimed it: anything but `running` tells it to stop.
async fn status(
    RunnerAuth { runner_id, .. }: RunnerAuth,
    State(state): State<AppState>,
    Path(job_id): Path<Uuid>,
) -> Result<Json<JobStatusResponse>, ApiError> {
    let job = ensure_job_is_claimed_by(&state, runner_id, job_id).await?;
    Ok(Json(JobStatusResponse { status: job.status }))
}

#[derive(Deserialize, JsonSchema)]
struct AppendLogsRequest {
    chunk: String,
}

/// A runner token opens every job route, so only the runner that claimed a job may append logs or report a result. Any
/// other runner gets the same `NotFound` as for a missing job, so job ids can't be probed.
async fn ensure_job_is_claimed_by(
    state: &AppState,
    runner_id: Uuid,
    job_id: Uuid,
) -> Result<Job, ApiError> {
    let job = state
        .jobs
        .find_without_logs(job_id)
        .await?
        .ok_or_else(|| ApiError(DomainError::NotFound("job".to_string())))?;
    if job.runner_id != Some(runner_id) {
        return Err(ApiError(DomainError::NotFound("job".to_string())));
    }
    Ok(job)
}

async fn append_logs(
    RunnerAuth { runner_id, .. }: RunnerAuth,
    State(state): State<AppState>,
    Path(job_id): Path<Uuid>,
    Json(req): Json<AppendLogsRequest>,
) -> Result<NoContent, ApiError> {
    let job = ensure_job_is_claimed_by(&state, runner_id, job_id).await?;
    // A canceled job still gets its last lines: the runner learns that it is a moment later.
    if job.status.is_terminal() && job.status != JobStatus::Canceled {
        return Err(DomainError::Conflict("the job is over".to_string()).into());
    }
    let use_case = AppendJobLogsUseCase::new(state.jobs.clone());
    use_case.execute(job_id, &req.chunk).await?;
    Ok(NoContent)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum ReportedStatus {
    Success,
    Failed,
    Canceled,
}

impl From<ReportedStatus> for JobStatus {
    fn from(value: ReportedStatus) -> Self {
        match value {
            ReportedStatus::Success => JobStatus::Success,
            ReportedStatus::Failed => JobStatus::Failed,
            ReportedStatus::Canceled => JobStatus::Canceled,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct ReportResultRequest {
    status: ReportedStatus,
}

async fn report_result(
    RunnerAuth { runner_id, .. }: RunnerAuth,
    State(state): State<AppState>,
    Path(job_id): Path<Uuid>,
    Json(req): Json<ReportResultRequest>,
) -> Result<NoContent, ApiError> {
    let job = ensure_job_is_claimed_by(&state, runner_id, job_id).await?;
    // In a task of its own, that goes on when the runner leaves: a job that is over takes no second report, so a pipeline
    // left unfinished or a failure left unsaid would stay so.
    tokio::spawn(settle_job(state, job, req.status.into()))
        .await
        .map_err(|err| {
            ApiError(DomainError::Infrastructure(format!(
                "a job's result was not recorded: {err}"
            )))
        })??;
    Ok(NoContent)
}

/// Records how a job ended, and tells who should know when that fails its pipeline.
async fn settle_job(state: AppState, job: Job, status: JobStatus) -> Result<(), ApiError> {
    let use_case = ReportJobResultUseCase::new(
        state.jobs.clone(),
        state.pipelines.clone(),
        state.pipeline_events.clone(),
        state.job_execution.clone(),
    );
    let notify = use_case.execute(job.id, status).await?;
    ferrisgit_application::use_cases::report_job_result::notify_pipeline_failure(
        notify,
        job.pipeline_id,
        &state.pipelines,
        &state.repositories,
        &state.users,
        &state.notifications,
        &state.webhooks,
    )
    .await;
    Ok(())
}

#[derive(Serialize, Clone, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ArtifactResponse {
    size_bytes: i64,
    created_at: chrono::DateTime<chrono::Utc>,
    expires_at: chrono::DateTime<chrono::Utc>,
}

impl From<&JobArtifact> for ArtifactResponse {
    fn from(artifact: &JobArtifact) -> Self {
        Self {
            size_bytes: artifact.size_bytes,
            created_at: artifact.created_at,
            expires_at: artifact.expires_at,
        }
    }
}

/// The two magic bytes every gzip stream starts with.
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// The archive of a job's artifacts, a `.tar.gz`, sent once its script is over: by the runner that claimed it, or from
/// its Kubernetes Pod with the job's own token. Sent again, it replaces the first.
async fn upload_artifacts(
    State(state): State<AppState>,
    Path(job_id): Path<Uuid>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| DomainError::Unauthorized("expected Bearer token".to_string()))?;
    let token_hash = hash_token(token);
    let job = state
        .jobs
        .find_without_logs(job_id)
        .await?
        .ok_or_else(|| DomainError::NotFound("job".to_string()))?;
    let allowed = if let Some(runner) = state.runners.find_by_token_hash(&token_hash).await? {
        state.runners.touch_heartbeat(runner.id).await.ok();
        job.runner_id == Some(runner.id)
    } else if let Some(token_job) = state.job_clone_tokens.unfinished_job(&token_hash).await? {
        token_job == job_id
    } else {
        return Err(DomainError::Unauthorized("invalid token".to_string()).into());
    };
    if !allowed {
        return Err(DomainError::NotFound("job".to_string()).into());
    }

    if state.storage_health.check().await.is_nearly_full() {
        return Err(DomainError::ServiceUnavailable(
            "the disk of the server is nearly full, the artifacts can't be kept".to_string(),
        )
        .into());
    }
    let pipeline = state.pipelines.find_by_id(job.pipeline_id).await?;
    let repository = match &pipeline {
        Some(pipeline) => {
            state
                .repositories
                .find_by_id(pipeline.repository_id)
                .await?
        }
        None => None,
    };
    if let Some(repository) = &repository
        && state.is_repository_full(repository).await?
    {
        return Err(DomainError::Conflict(REPOSITORY_FULL.to_string()).into());
    }
    let artifacts = state.job_artifacts_use_case();
    let upload = artifacts.start_upload(&job).await?;
    let size = match receive(&upload, body).await {
        Ok(size) => size,
        Err(refusal) => return Ok(refusal),
    };
    let artifact = artifacts
        .finish_upload(&upload, size, chrono::Utc::now())
        .await?;
    Ok((StatusCode::CREATED, Json(ArtifactResponse::from(&artifact))).into_response())
}

/// Writes `body` beside `upload.file`, then puts it in place. A body that isn't gzip, or grows past the limit, leaves
/// nothing behind and gets its answer back as the error.
async fn receive(upload: &ArtifactUpload, body: Body) -> Result<u64, Response> {
    let failed = |e: std::io::Error| {
        tracing::warn!(job_id = %upload.job_id, "failed to store artifacts: {e}");
        ApiError(DomainError::Infrastructure(
            "failed to store the artifacts".to_string(),
        ))
        .into_response()
    };
    let part = upload
        .file
        .with_extension(format!("{}.part", Uuid::new_v4()));
    if let Some(folder) = part.parent() {
        tokio::fs::create_dir_all(folder).await.map_err(failed)?;
    }
    let mut file = tokio::fs::File::create(&part).await.map_err(failed)?;
    let _cleanup = RemovedOnDrop(&part);
    let mut stream = body.into_data_stream();
    let mut size: u64 = 0;
    let mut head: Vec<u8> = Vec::with_capacity(2);
    let outcome: Result<(), Response> = async {
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| {
                ApiError(DomainError::Validation(format!("the upload broke off: {e}")))
                    .into_response()
            })?;
            if head.len() < 2 {
                head.extend(chunk.iter().take(2 - head.len()));
                if head.len() == 2 && head != GZIP_MAGIC {
                    return Err(not_gzip());
                }
            }
            size += chunk.len() as u64;
            if size > upload.max_bytes {
                let limit_mb = upload.max_bytes / (1024 * 1024);
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    Json(serde_json::json!({
                        "error": format!("the artifacts are larger than the {limit_mb} MiB this instance accepts")
                    })),
                )
                    .into_response());
            }
            file.write_all(&chunk).await.map_err(failed)?;
        }
        if head != GZIP_MAGIC {
            return Err(not_gzip());
        }
        file.flush().await.map_err(failed)?;
        file.sync_all().await.map_err(failed)?;
        Ok(())
    }
    .await;
    drop(file);
    outcome?;
    tokio::fs::rename(&part, &upload.file)
        .await
        .map_err(failed)?;
    Ok(size)
}

/// An upload that is refused, or whose client goes away, leaves no file. Once in place, there is nothing left to remove.
struct RemovedOnDrop<'a>(&'a std::path::Path);

impl Drop for RemovedOnDrop<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

fn not_gzip() -> Response {
    ApiError(DomainError::Validation(
        "the artifacts must be a .tar.gz archive".to_string(),
    ))
    .into_response()
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/runner/jobs/claim",
            post(claim, "Take the next job")
                .answers_json::<ClaimedJobResponse>(200)
                .answers_nothing(),
        )
        .route("/runner/jobs/{id}", get(status, "Get the status of a job"))
        .route(
            "/runner/jobs/{id}/logs",
            post(append_logs, "Append to the log of a job"),
        )
        .route(
            "/runner/jobs/{id}/result",
            post(report_result, "Report the result of a job"),
        )
        // Its own limit applies, the admin's, as the archive streams to disk.
        .route(
            "/runner/jobs/{id}/artifacts",
            post(upload_artifacts, "Upload the artifacts of a job")
                .with_runner_token()
                .with_job_token()
                .takes_file("application/gzip")
                .answers_json::<ArtifactResponse>(201)
                .layer(DefaultBodyLimit::disable()),
        )
}
