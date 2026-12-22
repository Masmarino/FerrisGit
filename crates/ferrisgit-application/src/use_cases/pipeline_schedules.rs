use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use ferrisgit_domain::branch::BranchReaderPort;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::pipeline::Pipeline;
use ferrisgit_domain::pipeline_schedule::{
    CronSchedule, MAX_DESCRIPTION_CHARS, MAX_SCHEDULES_PER_REPOSITORY, PipelineSchedule,
    PipelineScheduleFields, PipelineScheduleStorePort,
};
use ferrisgit_domain::repository::{Repository, RepositoryStorePort};
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_domain::settings::RepositorySettingsStorePort;
use ferrisgit_domain::workflow::Trigger;
use uuid::Uuid;

use crate::use_cases::create_pipeline::CreatePipelineUseCase;
use crate::use_cases::protected_branches::ProtectedBranches;
use crate::use_cases::run_pipeline::check_run_variables;
use crate::use_cases::source_branch_tip::source_branch_tip;

/// How many schedules one pass of the scheduler takes; the others wait for the next pass, seconds later.
pub const SCHEDULES_PER_PASS: i64 = 50;

/// What someone sets a schedule to.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleInput {
    pub description: String,
    pub cron: String,
    pub timezone: String,
    pub branch: String,
    /// The workflow to start, by key; `None` for the main pipeline file.
    pub workflow: Option<String>,
    pub variables: BTreeMap<String, String>,
    pub active: bool,
}

/// Creating, changing, deleting and running the schedules of a repository, and the scheduler's pass. The caller of
/// the first four has checked that the user is a Maintainer. Whoever saves a schedule becomes its owner: its pipelines
/// run with that person's rights, checked again at each run.
pub struct PipelineSchedulesUseCase {
    schedules: Arc<dyn PipelineScheduleStorePort>,
    repositories: Arc<dyn RepositoryStorePort>,
    branch_reader: Arc<dyn BranchReaderPort>,
    repository_settings: Arc<dyn RepositorySettingsStorePort>,
    protected_branches: Arc<ProtectedBranches>,
    create_pipeline: CreatePipelineUseCase,
}

impl PipelineSchedulesUseCase {
    pub fn new(
        schedules: Arc<dyn PipelineScheduleStorePort>,
        repositories: Arc<dyn RepositoryStorePort>,
        branch_reader: Arc<dyn BranchReaderPort>,
        repository_settings: Arc<dyn RepositorySettingsStorePort>,
        protected_branches: Arc<ProtectedBranches>,
        create_pipeline: CreatePipelineUseCase,
    ) -> Self {
        Self {
            schedules,
            repositories,
            branch_reader,
            repository_settings,
            protected_branches,
            create_pipeline,
        }
    }

    pub async fn create(
        &self,
        repo: &Repository,
        input: ScheduleInput,
        user_id: Uuid,
    ) -> Result<PipelineSchedule, DomainError> {
        if self.schedules.list(repo.id).await?.len() >= MAX_SCHEDULES_PER_REPOSITORY {
            return Err(DomainError::Validation(format!(
                "a repository has at most {MAX_SCHEDULES_PER_REPOSITORY} schedules"
            )));
        }
        let fields = self.fields(repo, input, user_id, Utc::now()).await?;
        self.schedules.create(repo.id, fields).await
    }

    pub async fn update(
        &self,
        repo: &Repository,
        id: Uuid,
        input: ScheduleInput,
        user_id: Uuid,
    ) -> Result<PipelineSchedule, DomainError> {
        self.find(repo, id).await?;
        let fields = self.fields(repo, input, user_id, Utc::now()).await?;
        self.schedules
            .update(id, fields)
            .await?
            .ok_or_else(|| DomainError::NotFound("schedule".to_string()))
    }

    pub async fn delete(&self, repo: &Repository, id: Uuid) -> Result<(), DomainError> {
        self.find(repo, id).await?;
        self.schedules.delete(id).await?;
        Ok(())
    }

    /// Starts the schedule's pipeline now, with the rights of `user_id`, without moving its next time.
    pub async fn run_now(
        &self,
        repo: &Repository,
        id: Uuid,
        user_id: Uuid,
    ) -> Result<Pipeline, DomainError> {
        let schedule = self.find(repo, id).await?;
        let outcome = self.start(repo, &schedule, user_id).await;
        let recorded = match &outcome {
            Ok(pipeline) => Ok(pipeline.id),
            Err(e) => Err(message(e)),
        };
        self.schedules
            .record_run(schedule.id, Utc::now(), recorded)
            .await?;
        outcome
    }

    /// The scheduler's pass: starts the pipelines of the schedules whose time has come, and records for each what it
    /// gave. Returns how many pipelines started. A schedule that can't start keeps its next time: the reason shows in
    /// the settings until a run succeeds.
    pub async fn run_due(&self, now: DateTime<Utc>) -> Result<usize, DomainError> {
        let mut started = 0;
        for schedule in self.schedules.claim_due(now, SCHEDULES_PER_PASS).await? {
            let Some(repo) = self.repositories.find_by_id(schedule.repository_id).await? else {
                continue;
            };
            let outcome = match schedule.owner_id {
                None => Err(
                    "its owner's account was deleted: save the schedule to take it over"
                        .to_string(),
                ),
                Some(owner_id) => self
                    .start(&repo, &schedule, owner_id)
                    .await
                    .map_err(|e| {
                        if let DomainError::Infrastructure(detail) = &e {
                            tracing::warn!(schedule = %schedule.id, "a scheduled pipeline failed to start: {detail}");
                        }
                        message(&e)
                    }),
            };
            match &outcome {
                Ok(pipeline) => {
                    started += 1;
                    tracing::info!(schedule = %schedule.id, pipeline = %pipeline.id, "started a scheduled pipeline");
                }
                Err(reason) => {
                    tracing::info!(schedule = %schedule.id, "a schedule started no pipeline: {reason}");
                }
            }
            self.schedules
                .record_run(schedule.id, now, outcome.map(|pipeline| pipeline.id))
                .await?;
        }
        Ok(started)
    }

    async fn find(&self, repo: &Repository, id: Uuid) -> Result<PipelineSchedule, DomainError> {
        self.schedules
            .find(id)
            .await?
            .filter(|schedule| schedule.repository_id == repo.id)
            .ok_or_else(|| DomainError::NotFound("schedule".to_string()))
    }

    /// The pipeline of `schedule`, started by `user_id` if that person still may.
    async fn start(
        &self,
        repo: &Repository,
        schedule: &PipelineSchedule,
        user_id: Uuid,
    ) -> Result<Pipeline, DomainError> {
        if self.protected_branches.role(repo, user_id).await? < Some(CollaboratorRole::Contributor)
        {
            return Err(DomainError::Forbidden(
                "its owner can no longer start pipelines in this repository: a Maintainer has to save the schedule to take it over".to_string(),
            ));
        }
        self.check_branch(repo, &schedule.branch, user_id).await?;
        check_run_variables(self.repository_settings.as_ref(), repo, &schedule.variables).await?;
        let tip = source_branch_tip(
            self.branch_reader.as_ref(),
            &repo.disk_path,
            &schedule.branch,
        )
        .await
        .map_err(|_| {
            DomainError::NotFound(format!("branch '{}' no longer exists", schedule.branch))
        })?;
        self.create_pipeline
            .run_on_schedule(
                repo.id,
                &repo.disk_path,
                &tip,
                user_id,
                schedule.branch.clone(),
                schedule.workflow.as_deref(),
                schedule.variables.clone(),
                schedule.id,
            )
            .await?
            .ok_or_else(|| {
                DomainError::Validation(
                    "the pipeline file has no job for scheduled pipelines of this branch"
                        .to_string(),
                )
            })
    }

    /// The file the schedule starts must be on its branch and let a schedule start it, with inputs it takes. An invalid
    /// file is let through: the schedule's runs will say why it can't start, and a fix may come before the first one.
    async fn check_workflow(
        &self,
        repo: &Repository,
        tip: &str,
        workflow: Option<&str>,
        variables: &BTreeMap<String, String>,
    ) -> Result<(), DomainError> {
        let files = self
            .create_pipeline
            .files_at(repo.id, &repo.disk_path, tip)
            .await?;
        let Some(file) = files.iter().find(|file| file.key.as_deref() == workflow) else {
            return match workflow {
                Some(key) => Err(DomainError::NotFound(format!(
                    "workflow '{key}' on this branch"
                ))),
                None => Ok(()),
            };
        };
        let Ok(definition) = &file.definition else {
            return Ok(());
        };
        if !definition.starts_on(Trigger::Schedule) {
            return Err(DomainError::Validation(
                "a schedule can't start this pipeline file: its `on` doesn't list schedule"
                    .to_string(),
            ));
        }
        definition
            .resolve_inputs(variables)
            .map(|_| ())
            .map_err(DomainError::Validation)
    }

    /// A protected branch gets the protected variables: its schedules are for whoever may start its pipelines.
    async fn check_branch(
        &self,
        repo: &Repository,
        branch: &str,
        user_id: Uuid,
    ) -> Result<(), DomainError> {
        if self
            .protected_branches
            .may_start_pipeline(repo, branch, user_id)
            .await?
        {
            return Ok(());
        }
        Err(DomainError::Forbidden(format!(
            "branch '{branch}' is protected: only a Maintainer can start its pipelines"
        )))
    }

    async fn fields(
        &self,
        repo: &Repository,
        input: ScheduleInput,
        user_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<PipelineScheduleFields, DomainError> {
        let description = input.description.trim().to_string();
        if description.is_empty() {
            return Err(DomainError::Validation(
                "a schedule needs a description".to_string(),
            ));
        }
        if description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(DomainError::Validation(format!(
                "a description is at most {MAX_DESCRIPTION_CHARS} characters"
            )));
        }
        let cron = input.cron.split_whitespace().collect::<Vec<_>>().join(" ");
        let timezone = input.timezone.trim().to_string();
        let schedule = CronSchedule::parse(&cron, &timezone).map_err(DomainError::Validation)?;
        let branch = input.branch.trim().to_string();
        let tip = source_branch_tip(self.branch_reader.as_ref(), &repo.disk_path, &branch)
            .await
            .map_err(|_| DomainError::NotFound(format!("branch '{branch}'")))?;
        self.check_branch(repo, &branch, user_id).await?;
        check_run_variables(self.repository_settings.as_ref(), repo, &input.variables).await?;
        let workflow = input
            .workflow
            .map(|key| key.trim().to_string())
            .filter(|key| !key.is_empty());
        self.check_workflow(repo, &tip, workflow.as_deref(), &input.variables)
            .await?;
        Ok(PipelineScheduleFields {
            description,
            cron,
            timezone,
            branch,
            workflow,
            variables: input.variables,
            active: input.active,
            owner_id: user_id,
            next_run_at: input.active.then(|| schedule.next_after(now)).flatten(),
        })
    }
}

/// The reason alone, for the settings: "branch 'x' no longer exists", not "not found: branch 'x' no longer exists".
fn message(error: &DomainError) -> String {
    match error {
        DomainError::NotFound(m)
        | DomainError::Conflict(m)
        | DomainError::Unauthorized(m)
        | DomainError::Forbidden(m)
        | DomainError::Validation(m)
        | DomainError::RateLimited(m)
        | DomainError::ServiceUnavailable(m) => m.clone(),
        DomainError::Infrastructure(_) => "the server could not start the pipeline".to_string(),
    }
}
