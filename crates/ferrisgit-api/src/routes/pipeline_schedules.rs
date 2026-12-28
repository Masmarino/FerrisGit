use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::{Path, State};
use axum::response::NoContent;
use chrono::{DateTime, Utc};
use ferrisgit_application::use_cases::pipeline_schedules::ScheduleInput;
use ferrisgit_domain::pipeline_schedule::PipelineSchedule;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::require_role_by_id;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, Created, get, post, put};
use crate::routes::pipelines::PipelineResponse;
use crate::routes::user_ref::{UserRef, load_user_refs};
use crate::state::AppState;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ScheduleResponse {
    id: Uuid,
    description: String,
    cron: String,
    timezone: String,
    branch: String,
    /// The workflow it starts, `null` for the main pipeline file.
    workflow: Option<String>,
    variables: BTreeMap<String, String>,
    active: bool,
    /// Whose rights its pipelines run with. `null` once that account is deleted: nothing runs until someone saves it.
    owner: Option<UserRef>,
    next_run_at: Option<DateTime<Utc>>,
    last_run_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    last_pipeline: Option<LastPipeline>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct LastPipeline {
    id: Uuid,
    status: String,
}

impl ScheduleResponse {
    async fn build_many(state: &AppState, schedules: Vec<PipelineSchedule>) -> Vec<Self> {
        let owners = load_user_refs(state, schedules.iter().filter_map(|s| s.owner_id)).await;
        let mut statuses = HashMap::new();
        for id in schedules.iter().filter_map(|s| s.last_pipeline_id) {
            if let Ok(Some(pipeline)) = state.pipelines.find_by_id(id).await {
                statuses.insert(id, pipeline.status.as_str().to_string());
            }
        }
        schedules
            .into_iter()
            .map(|s| Self {
                owner: s.owner_id.and_then(|id| owners.get(&id).cloned()),
                last_pipeline: s.last_pipeline_id.and_then(|id| {
                    statuses.get(&id).map(|status| LastPipeline {
                        id,
                        status: status.clone(),
                    })
                }),
                id: s.id,
                description: s.description,
                cron: s.cron,
                timezone: s.timezone,
                branch: s.branch,
                workflow: s.workflow,
                variables: s.variables,
                active: s.active,
                next_run_at: s.next_run_at,
                last_run_at: s.last_run_at,
                last_error: s.last_error,
                created_at: s.created_at,
                updated_at: s.updated_at,
            })
            .collect()
    }

    async fn build(state: &AppState, schedule: PipelineSchedule) -> Self {
        Self::build_many(state, vec![schedule]).await.remove(0)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScheduleRequest {
    description: String,
    cron: String,
    #[serde(default = "utc")]
    timezone: String,
    branch: String,
    /// The workflow to start, by key. Left out, the main pipeline file.
    #[serde(default)]
    workflow: Option<String>,
    #[serde(default)]
    variables: BTreeMap<String, String>,
    #[serde(default = "active")]
    active: bool,
}

fn utc() -> String {
    "UTC".to_string()
}

fn active() -> bool {
    true
}

impl From<ScheduleRequest> for ScheduleInput {
    fn from(req: ScheduleRequest) -> Self {
        ScheduleInput {
            description: req.description,
            cron: req.cron,
            timezone: req.timezone,
            branch: req.branch,
            workflow: req.workflow,
            variables: req.variables,
            active: req.active,
        }
    }
}

async fn list(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
) -> Result<Json<Vec<ScheduleResponse>>, ApiError> {
    require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let schedules = state.pipeline_schedules.list(repository_id).await?;
    Ok(Json(ScheduleResponse::build_many(&state, schedules).await))
}

async fn create(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<ScheduleRequest>,
) -> Result<Created<ScheduleResponse>, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let schedule = state
        .pipeline_schedules_use_case()
        .create(&repo, req.into(), user_id)
        .await?;
    Ok(Created(ScheduleResponse::build(&state, schedule).await))
}

/// Replaces the whole schedule, and makes the caller its owner.
async fn update(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, id)): Path<(Uuid, Uuid)>,
    Json(req): Json<ScheduleRequest>,
) -> Result<Json<ScheduleResponse>, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let schedule = state
        .pipeline_schedules_use_case()
        .update(&repo, id, req.into(), user_id)
        .await?;
    Ok(Json(ScheduleResponse::build(&state, schedule).await))
}

async fn delete(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, id)): Path<(Uuid, Uuid)>,
) -> Result<NoContent, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    state
        .pipeline_schedules_use_case()
        .delete(&repo, id)
        .await?;
    Ok(NoContent)
}

/// Starts the schedule's pipeline now, as the caller. The schedule's next time doesn't move.
async fn run(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Created<PipelineResponse>, ApiError> {
    let repo =
        require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Maintainer).await?;
    let pipeline = state
        .pipeline_schedules_use_case()
        .run_now(&repo, id, user_id)
        .await?;
    let response = PipelineResponse::build(&state, &repo.disk_path, pipeline).await;
    Ok(Created(response))
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/repositories/{repository_id}/pipeline-schedules",
            get(list, "List the pipeline schedules of a repository")
                .post(create, "Create a pipeline schedule"),
        )
        .route(
            "/repositories/{repository_id}/pipeline-schedules/{id}",
            put(update, "Replace a pipeline schedule").delete(delete, "Delete a pipeline schedule"),
        )
        .route(
            "/repositories/{repository_id}/pipeline-schedules/{id}/run",
            post(run, "Run a pipeline schedule now"),
        )
}
