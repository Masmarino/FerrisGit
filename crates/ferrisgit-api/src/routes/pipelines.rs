use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use crate::routes::labels::PageQuery;
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, NoContent, Response};
use chrono::{DateTime, Utc};
use ferrisgit_application::use_cases::cancel_pipeline::CancelPipelineUseCase;
use ferrisgit_application::use_cases::play_job::PlayJobUseCase;
use ferrisgit_application::use_cases::rerun_pipeline::RerunPipelineUseCase;
use ferrisgit_application::use_cases::run_pipeline::RunPipelineUseCase;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{Job, JobStatus};
use ferrisgit_domain::pipeline::{Pipeline, PipelineRef};
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_domain::runner::jobs_without_runner;
use ferrisgit_domain::text_limits::Page;
use ferrisgit_domain::workflow::{InputType, Trigger};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::require_role_by_id;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, Created, get, post};
use crate::routes::runner_jobs::ArtifactResponse;
use crate::routes::user_ref::{UserRef, load_user_refs};
use crate::state::AppState;

/// Commit messages are read from git for only this many (the newest) pipelines, since each opens the repository
/// and the cost would grow with history. Older ones get `null`.
const COMMIT_MESSAGE_LIST_LIMIT: usize = 50;

pub(crate) async fn find_accessible_pipeline(
    state: &AppState,
    user_id: Uuid,
    pipeline_id: Uuid,
    min_role: CollaboratorRole,
) -> Result<(Pipeline, Repository), DomainError> {
    let pipeline = state
        .pipelines
        .find_by_id(pipeline_id)
        .await?
        .ok_or_else(|| DomainError::NotFound("pipeline".to_string()))?;
    let repo = require_role_by_id(state, user_id, pipeline.repository_id, min_role).await?;
    Ok((pipeline, repo))
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PipelineResponse {
    id: Uuid,
    commit_sha: String,
    /// What was pushed: a branch, or a tag. Neither on a merge request pipeline, nor on one older than this field.
    branch: Option<String>,
    tag: Option<String>,
    status: String,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    triggered_by: Option<UserRef>,
    commit_message: Option<String>,
    /// Why the pipeline file couldn't be used. Only set on a failed pipeline with no jobs.
    error: Option<String>,
    /// Set on a merge request pipeline, whose `commitSha` is the merge of the source branch into the target one.
    merge_request_id: Option<Uuid>,
    /// The source branch commit a merge request pipeline was made from.
    source_sha: Option<String>,
    /// The pipeline this one runs again.
    rerun_of: Option<Uuid>,
    /// What started it: `push`, `merge_request_event`, `web` when someone did by hand, or `schedule`.
    source: &'static str,
    /// The schedule that started it, while it exists.
    schedule: Option<ScheduleRef>,
    /// The workflow it ran, `null` for the main pipeline file.
    workflow: Option<WorkflowRef>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkflowRef {
    key: String,
    /// The `name` its file gave it, if any.
    name: Option<String>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScheduleRef {
    id: Uuid,
    description: String,
}

impl PipelineResponse {
    /// Every handler that returns pipelines builds them here, so the fields stay the same. A commit we can't
    /// resolve doesn't fail the request.
    async fn build_many(
        state: &AppState,
        disk_path: &str,
        pipelines: Vec<Pipeline>,
        resolve_limit: usize,
    ) -> Vec<Self> {
        let users = load_user_refs(state, pipelines.iter().map(|p| p.triggered_by)).await;
        let schedule_ids: Vec<Uuid> = pipelines
            .iter()
            .filter_map(|p| p.source.schedule_id())
            .collect();
        let schedules = state
            .pipeline_schedules
            .descriptions(&schedule_ids)
            .await
            .unwrap_or_default();

        let shas: Vec<String> = pipelines
            .iter()
            .take(resolve_limit)
            .map(|p| p.commit_sha.clone())
            .collect();
        let full_path = PathBuf::from(&state.config.storage_root).join(disk_path);
        let git_reader = state.git_reader.clone();
        let messages: HashMap<String, String> = tokio::task::spawn_blocking(move || {
            let mut messages = HashMap::new();
            for sha in shas {
                if messages.contains_key(&sha) {
                    continue;
                }
                if let Ok(commits) = git_reader.list_commits_at(&full_path, &sha, 1)
                    && let Some(commit) = commits.into_iter().next()
                {
                    messages.insert(sha, commit.message);
                }
            }
            messages
        })
        .await
        .unwrap_or_default();

        pipelines
            .into_iter()
            .enumerate()
            .map(|(index, p)| {
                let commit_message = if index < resolve_limit {
                    messages.get(&p.commit_sha).cloned()
                } else {
                    None
                };
                let (branch, tag) = match p.git_ref {
                    Some(PipelineRef::Branch(name)) => (Some(name), None),
                    Some(PipelineRef::Tag(name)) => (None, Some(name)),
                    None => (None, None),
                };
                PipelineResponse {
                    id: p.id,
                    branch,
                    tag,
                    triggered_by: users.get(&p.triggered_by).cloned(),
                    commit_message,
                    commit_sha: p.commit_sha,
                    status: p.status.as_str().to_string(),
                    created_at: p.created_at,
                    finished_at: p.finished_at,
                    error: p.error,
                    merge_request_id: p.merge_request.as_ref().map(|mr| mr.merge_request_id),
                    source_sha: p.merge_request.map(|mr| mr.source_sha),
                    rerun_of: p.rerun_of,
                    source: p.source.as_str(),
                    schedule: p.source.schedule_id().and_then(|id| {
                        schedules.get(&id).map(|description| ScheduleRef {
                            id,
                            description: description.clone(),
                        })
                    }),
                    workflow: p.workflow.key.map(|key| WorkflowRef {
                        key,
                        name: p.workflow.name,
                    }),
                }
            })
            .collect()
    }

    pub(crate) async fn build(state: &AppState, disk_path: &str, pipeline: Pipeline) -> Self {
        Self::build_many(state, disk_path, vec![pipeline], 1)
            .await
            .remove(0)
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct JobResponse {
    id: Uuid,
    stage: String,
    name: String,
    status: String,
    needs: Vec<String>,
    tags: Vec<String>,
    logs: String,
    /// Set when the log retention emptied this log.
    logs_purged_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    started_at: Option<DateTime<Utc>>,
    finished_at: Option<DateTime<Utc>>,
    /// Declared with `rules: { manual: true }`. Its `status` is `manual` while it waits for someone to start it.
    manual: bool,
    /// Who started it, for a manual job.
    started_by: Option<UserRef>,
    /// What its file's `artifacts` keep, when it has some.
    artifact_paths: Vec<String>,
    /// The archive it uploaded, until it expires.
    artifacts: Option<ArtifactResponse>,
    /// It waits for a runner, and none that serves the repository has all its tags.
    no_matching_runner: bool,
    /// `null` for a job that runs directly on the machine of a host runner.
    image: Option<String>,
}

impl JobResponse {
    fn build(
        job: Job,
        logs_purged_at: Option<DateTime<Utc>>,
        users: &HashMap<Uuid, UserRef>,
        artifacts: &HashMap<Uuid, ArtifactResponse>,
        without_runner: &HashSet<Uuid>,
    ) -> Self {
        Self {
            no_matching_runner: without_runner.contains(&job.id),
            image: job.image,
            artifacts: artifacts.get(&job.id).cloned(),
            artifact_paths: job.artifacts.map(|spec| spec.paths).unwrap_or_default(),
            logs_purged_at,
            started_by: job.started_by.and_then(|id| users.get(&id).cloned()),
            id: job.id,
            stage: job.stage,
            name: job.name,
            status: job.status.as_str().to_string(),
            needs: job.needs,
            tags: job.tags,
            logs: job.logs,
            created_at: job.created_at,
            started_at: job.started_at,
            finished_at: job.finished_at,
            manual: job.manual,
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct PipelineDetailResponse {
    #[serde(flatten)]
    pipeline: PipelineResponse,
    jobs: Vec<JobResponse>,
    /// What it was started with by hand. Not secret: whoever reads the pipeline reads them.
    variables: BTreeMap<String, String>,
}

/// The `.tar.gz` of a job's artifacts, until they expire. Read like the pipeline.
async fn download_artifacts(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((pipeline_id, job_id)): Path<(Uuid, Uuid)>,
) -> Result<Response, ApiError> {
    let (pipeline, repo) =
        find_accessible_pipeline(&state, user_id, pipeline_id, CollaboratorRole::Reader).await?;
    let job = state
        .jobs
        .find_by_id(job_id)
        .await?
        .filter(|job| job.pipeline_id == pipeline.id)
        .ok_or_else(|| DomainError::NotFound("job".to_string()))?;
    let (artifact, path) = state
        .job_artifacts_use_case()
        .find(job.id, Utc::now())
        .await?
        .ok_or_else(|| DomainError::NotFound("artifacts".to_string()))?;
    let file = tokio::fs::File::open(&path).await.map_err(|e| {
        tracing::warn!(%job_id, "failed to open artifacts: {e}");
        DomainError::NotFound("artifacts".to_string())
    })?;
    let name = artifact_file_name(&repo.name, &job.name, pipeline.id);
    Ok((
        [
            (header::CONTENT_TYPE, "application/gzip".to_string()),
            (header::CONTENT_LENGTH, artifact.size_bytes.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        Body::from_stream(tokio_util::io::ReaderStream::new(file)),
    )
        .into_response())
}

/// `<repository>-<job>-<pipeline's first 8>-artifacts.tar.gz`, with only the characters a file name and a header take.
fn artifact_file_name(repository: &str, job: &str, pipeline_id: Uuid) -> String {
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim_matches(['-', '.'])
            .to_string()
    };
    let pipeline = pipeline_id.simple().to_string();
    format!(
        "{}-{}-{}-artifacts.tar.gz",
        clean(repository),
        clean(job),
        &pipeline[..8]
    )
}

async fn list_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Vec<PipelineResponse>>, ApiError> {
    let repo = require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Reader).await?;
    let pipelines = state
        .pipelines
        .list_for_repository(repo.id, Page::number(query.page))
        .await?;
    Ok(Json(
        PipelineResponse::build_many(
            &state,
            &repo.disk_path,
            pipelines,
            COMMIT_MESSAGE_LIST_LIMIT,
        )
        .await,
    ))
}

/// Those of the pipeline's `jobs` that no registered runner can take.
async fn without_runner(
    state: &AppState,
    pipeline: &Pipeline,
    jobs: &[Job],
) -> Result<HashSet<Uuid>, DomainError> {
    let waits_for_one = |job: &Job| {
        job.status == JobStatus::Pending && pipeline.execution_engine.gives_to_runners(&job.tags)
    };
    if !jobs.iter().any(waits_for_one) {
        return Ok(HashSet::new());
    }
    let Some(audience) = state.runners.audience_of(pipeline.repository_id).await? else {
        return Ok(HashSet::new());
    };
    let runners = state.runners.list().await?;
    Ok(jobs_without_runner(
        pipeline.execution_engine,
        jobs,
        &audience,
        &runners,
    ))
}

async fn detail(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(pipeline_id): Path<Uuid>,
) -> Result<Json<PipelineDetailResponse>, ApiError> {
    let (pipeline, repo) =
        find_accessible_pipeline(&state, user_id, pipeline_id, CollaboratorRole::Reader).await?;
    let mut jobs = state.jobs.list_for_pipeline(pipeline.id).await?;
    let mut logs = state.jobs.logs_of_pipeline(pipeline.id).await?;
    for job in &mut jobs {
        job.logs = logs.remove(&job.id).unwrap_or_default();
    }
    let logs_purged_at = state.job_log_retention.logs_purged_at(pipeline.id).await?;
    let users = load_user_refs(&state, jobs.iter().filter_map(|j| j.started_by)).await;
    let variables = state.pipelines.variables(pipeline.id).await?;
    let without_runner = without_runner(&state, &pipeline, &jobs).await?;
    let job_ids: Vec<Uuid> = jobs.iter().map(|job| job.id).collect();
    let artifacts: HashMap<Uuid, ArtifactResponse> = state
        .job_artifacts_use_case()
        .list_for_jobs(&job_ids, Utc::now())
        .await?
        .iter()
        .map(|artifact| (artifact.job_id, ArtifactResponse::from(artifact)))
        .collect();
    Ok(Json(PipelineDetailResponse {
        pipeline: PipelineResponse::build(&state, &repo.disk_path, pipeline).await,
        jobs: jobs
            .into_iter()
            .map(|j| {
                let purged = logs_purged_at.get(&j.id).copied();
                JobResponse::build(j, purged, &users, &artifacts, &without_runner)
            })
            .collect(),
        variables,
    }))
}

/// Exactly one of `branch`, `tag` and `ref`, which is a branch, or a tag when no branch has that name.
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunPipelineRequest {
    branch: Option<String>,
    tag: Option<String>,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
    /// The workflow to run, by key. Left out, the main pipeline file.
    workflow: Option<String>,
    /// The inputs of a workflow that declares some; otherwise variables for its jobs.
    #[serde(default)]
    variables: BTreeMap<String, String>,
}

async fn run(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<RunPipelineRequest>,
) -> Result<Created<PipelineResponse>, ApiError> {
    let repo = require_role_by_id(
        &state,
        user_id,
        repository_id,
        CollaboratorRole::Contributor,
    )
    .await?;
    let use_case = run_pipeline_use_case(&state);
    let git_ref = match (req.branch, req.tag, req.git_ref) {
        (Some(branch), None, None) => PipelineRef::Branch(branch),
        (None, Some(tag), None) => PipelineRef::Tag(tag),
        (None, None, Some(name)) => use_case.ref_named(&repo, Some(&name)).await?,
        _ => {
            return Err(DomainError::Validation(
                "give one of a branch, a tag or a ref to run the pipeline on".to_string(),
            )
            .into());
        }
    };
    let pipeline = use_case
        .execute(
            &repo,
            git_ref,
            req.workflow.as_deref(),
            req.variables,
            user_id,
        )
        .await?;
    let response = PipelineResponse::build(&state, &repo.disk_path, pipeline).await;
    Ok(Created(response))
}

async fn play_job(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((pipeline_id, job_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<JobResponse>, ApiError> {
    let (pipeline, repo) =
        find_accessible_pipeline(&state, user_id, pipeline_id, CollaboratorRole::Contributor)
            .await?;
    let use_case = PlayJobUseCase::new(
        state.pipelines.clone(),
        state.jobs.clone(),
        state.pipeline_events.clone(),
        state.protected_branches.clone(),
        state.create_pipeline(),
    );
    let job = use_case.execute(&pipeline, &repo, job_id, user_id).await?;
    let users = load_user_refs(&state, job.started_by).await;
    let without_runner = without_runner(&state, &pipeline, std::slice::from_ref(&job)).await?;
    let mut job = JobResponse::build(job, None, &users, &HashMap::new(), &without_runner);
    // The list of the pipeline page carries the logs; this answer only says what changed.
    job.logs = String::new();
    Ok(Json(job))
}

async fn cancel(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(pipeline_id): Path<Uuid>,
) -> Result<NoContent, ApiError> {
    find_accessible_pipeline(&state, user_id, pipeline_id, CollaboratorRole::Contributor).await?;
    let use_case = CancelPipelineUseCase::new(
        state.pipelines.clone(),
        state.jobs.clone(),
        state.job_execution.clone(),
        state.pipeline_events.clone(),
    );
    use_case.execute(pipeline_id).await?;
    Ok(NoContent)
}

async fn rerun(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(pipeline_id): Path<Uuid>,
) -> Result<Created<PipelineResponse>, ApiError> {
    run_again(&state, user_id, pipeline_id, None).await
}

async fn rerun_job(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((pipeline_id, job_id)): Path<(Uuid, Uuid)>,
) -> Result<Created<PipelineResponse>, ApiError> {
    run_again(&state, user_id, pipeline_id, Some(job_id)).await
}

async fn run_again(
    state: &AppState,
    user_id: Uuid,
    pipeline_id: Uuid,
    job_id: Option<Uuid>,
) -> Result<Created<PipelineResponse>, ApiError> {
    let (original, repo) =
        find_accessible_pipeline(state, user_id, pipeline_id, CollaboratorRole::Contributor)
            .await?;
    let use_case = RerunPipelineUseCase::new(
        state.pipelines.clone(),
        state.jobs.clone(),
        state.merge_requests.clone(),
        state.branch_reader.clone(),
        state.protected_branches.clone(),
        state.create_pipeline(),
    );
    let pipeline = use_case.execute(&original, &repo, job_id, user_id).await?;
    let response = PipelineResponse::build(state, &repo.disk_path, pipeline).await;
    Ok(Created(response))
}

fn run_pipeline_use_case(state: &AppState) -> RunPipelineUseCase {
    RunPipelineUseCase::new(
        state.branch_reader.clone(),
        state.tags.clone(),
        state.repository_settings.clone(),
        state.protected_branches.clone(),
        state.create_pipeline(),
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkflowsQuery {
    /// A branch, or a tag when no branch has that name. Left out, the default branch.
    #[serde(rename = "ref")]
    git_ref: Option<String>,
}

/// A pipeline file of a branch or a tag: the main one, `key` null, or a workflow.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WorkflowResponse {
    key: Option<String>,
    path: String,
    name: Option<String>,
    /// What starts it: `push`, `tag`, `merge_request`, `schedule`, `manual`. Empty when the file is invalid.
    on: Vec<Trigger>,
    /// What to fill in to start it by hand. Empty when it takes free variables instead.
    inputs: BTreeMap<String, InputResponse>,
    /// Why the file can't be used, as the parser says.
    error: Option<String>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "WorkflowInputResponse")]
struct InputResponse {
    #[serde(rename = "type")]
    kind: InputType,
    description: Option<String>,
    required: bool,
    /// As text, as it is given to the jobs.
    default: Option<String>,
    options: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WorkflowsResponse {
    #[serde(rename = "ref")]
    git_ref: String,
    workflows: Vec<WorkflowResponse>,
}

/// What can be started on a branch or a tag, and with which inputs. Any reader may see it, as they can read the files.
async fn list_workflows(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Query(query): Query<WorkflowsQuery>,
) -> Result<Json<WorkflowsResponse>, ApiError> {
    let repo = require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Reader).await?;
    let use_case = run_pipeline_use_case(&state);
    let git_ref = use_case.ref_named(&repo, query.git_ref.as_deref()).await?;
    let name = git_ref.name().to_string();
    let files = use_case.files(&repo, git_ref).await?;
    let workflows = files
        .into_iter()
        .map(|file| match file.definition {
            Ok(definition) => WorkflowResponse {
                on: definition.triggers(),
                inputs: definition
                    .inputs
                    .iter()
                    .map(|(name, input)| {
                        (
                            name.clone(),
                            InputResponse {
                                kind: input.kind,
                                description: input.description.clone(),
                                required: input.required,
                                default: input.default_text(),
                                options: input.options.clone(),
                            },
                        )
                    })
                    .collect(),
                name: definition.name,
                key: file.key,
                path: file.path,
                error: None,
            },
            Err(error) => WorkflowResponse {
                key: file.key,
                path: file.path,
                name: None,
                on: Vec::new(),
                inputs: BTreeMap::new(),
                error: Some(error),
            },
        })
        .collect();
    Ok(Json(WorkflowsResponse {
        git_ref: name,
        workflows,
    }))
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/repositories/{repository_id}/pipelines",
            get(list_for_repository, "List the pipelines of a repository")
                .post(run, "Run a pipeline"),
        )
        .route(
            "/repositories/{repository_id}/workflows",
            get(
                list_workflows,
                "List the pipeline files of a branch or a tag",
            ),
        )
        .route(
            "/pipelines/{id}",
            get(detail, "Get a pipeline with its jobs"),
        )
        .route("/pipelines/{id}/cancel", post(cancel, "Cancel a pipeline"))
        .route(
            "/pipelines/{id}/rerun",
            post(rerun, "Run a finished pipeline again"),
        )
        .route(
            "/pipelines/{id}/jobs/{job_id}/rerun",
            post(rerun_job, "Run a failed job again"),
        )
        .route(
            "/pipelines/{id}/jobs/{job_id}/play",
            post(play_job, "Start a manual job"),
        )
        .route(
            "/pipelines/{id}/jobs/{job_id}/artifacts",
            get(download_artifacts, "Download the artifacts of a job")
                .answers_file("application/gzip"),
        )
}
