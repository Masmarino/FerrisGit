mod files;
mod start;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;

use ferrisgit_domain::branch::BranchInfo;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{JobStorePort, NewJob};
use ferrisgit_domain::notification::NotificationStorePort;
use ferrisgit_domain::pipeline::{
    MergeRequestPipeline, NewPipeline, Pipeline, PipelineRef, PipelineSource, PipelineStatus,
    PipelineStorePort, PipelineWorkflow,
};
use ferrisgit_domain::pipeline_definition::PipelineDefinition;
use ferrisgit_domain::pipeline_events::{PipelineEvent, PipelineEventPublisherPort};
use ferrisgit_domain::pipeline_file_reader::PipelineFileReaderPort;
use ferrisgit_domain::pipeline_rules::{JobRules, RuleEvent, reads_changed_paths, select_jobs};
use ferrisgit_domain::protected_branch::RefUpdate;
use ferrisgit_domain::repository::RepositoryStorePort;
use ferrisgit_domain::settings::{RepositorySettingsStorePort, SystemSettingsStorePort};
use ferrisgit_domain::tag::TagInfo;
use ferrisgit_domain::user::UserRepositoryPort;
use ferrisgit_domain::webhook_dispatcher::WebhookDispatcherPort;
use ferrisgit_domain::workflow::{
    CalledWorkflow, MAX_CALLED_WORKFLOWS, Trigger, calls_problem, expand_calls,
};
use uuid::Uuid;

use crate::job_execution_resolver::JobExecutionResolver;
use crate::use_cases::protected_branches::ProtectedBranches;
use crate::use_cases::report_job_result::notify_pipeline_failure;

pub use files::PipelineFile;
pub(crate) use start::PlannedJob;

/// What a pipeline is created for, which the `rules` of its jobs decide on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineTrigger {
    /// A branch moved, by a push or a merge. `previous_sha` is where it pointed, `None` for a new branch.
    Branch {
        name: String,
        previous_sha: Option<String>,
    },
    Tag {
        name: String,
    },
    /// The commit is the source branch merged into the target one, whose tip was `target_sha`.
    MergeRequest {
        run: MergeRequestPipeline,
        target_sha: String,
    },
}

impl PipelineTrigger {
    fn rule_event(&self) -> RuleEvent<'_> {
        match self {
            Self::Branch { name, .. } => RuleEvent::Branch(name),
            Self::Tag { name } => RuleEvent::Tag(name),
            Self::MergeRequest { .. } => RuleEvent::MergeRequest,
        }
    }

    /// What the pipeline records, for its jobs and for whoever looks at it. A merge request has two branches and no ref.
    fn git_ref(&self) -> Option<PipelineRef> {
        match self {
            Self::Branch { name, .. } => Some(PipelineRef::Branch(name.clone())),
            Self::Tag { name } => Some(PipelineRef::Tag(name.clone())),
            Self::MergeRequest { .. } => None,
        }
    }

    /// The commit to compare with to know what this pipeline brings. A new branch and a tag have none.
    fn base_sha(&self) -> Option<&str> {
        match self {
            Self::Branch { previous_sha, .. } => previous_sha.as_deref(),
            Self::Tag { .. } => None,
            Self::MergeRequest { target_sha, .. } => Some(target_sha),
        }
    }
}

/// A pipeline a push asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushedPipeline {
    pub commit_sha: String,
    pub trigger: PipelineTrigger,
}

/// One pipeline per branch or tag a push created or moved, read from the refs as they are once it is over: a command is
/// only a request, and git may have refused it. One that somebody else moved since is left to their push: its pipeline must
/// not run in the name of this one. A tag runs on the commit it peels to, not on its annotated tag object.
/// Other refs and deletions run nothing.
pub fn pipelines_of_push(
    updates: &[RefUpdate],
    branches: &[BranchInfo],
    tags: &[TagInfo],
) -> Vec<PushedPipeline> {
    updates
        .iter()
        .filter(|update| !update.is_deletion())
        .filter_map(|update| {
            if let Some(name) = update.branch() {
                let moved = branches
                    .iter()
                    .any(|branch| branch.name == name && branch.tip_sha == update.new_sha);
                return moved.then(|| PushedPipeline {
                    commit_sha: update.new_sha.clone(),
                    trigger: PipelineTrigger::Branch {
                        name: name.to_string(),
                        previous_sha: (!update.is_creation()).then(|| update.old_sha.clone()),
                    },
                });
            }
            let name = update.tag()?;
            let tag = tags
                .iter()
                .find(|tag| tag.name == name && tag.object_sha == update.new_sha)?;
            Some(PushedPipeline {
                commit_sha: tag.target_sha.clone(),
                trigger: PipelineTrigger::Tag {
                    name: name.to_string(),
                },
            })
        })
        .collect()
}

/// More files than that aren't compared with the patterns of `rules: changes`: the jobs run.
const MAX_CHANGED_PATHS: usize = 10_000;

/// The pipelines of a repository that can wait or run at once. Past it, the oldest ones have to end first: every job that
/// waits costs something to each runner that asks for one.
pub const MAX_ACTIVE_PIPELINES: i64 = 500;

fn too_many_active_pipelines() -> String {
    format!(
        "{MAX_ACTIVE_PIPELINES} pipelines of this repository are already waiting or running: cancel some, or wait for them to end"
    )
}

/// What a pipeline is being created for, whatever its file.
struct Run<'a> {
    repository_id: Uuid,
    repository_disk_path: &'a str,
    commit_sha: &'a str,
    triggered_by: Uuid,
    trigger: PipelineTrigger,
    source: PipelineSource,
    variables: BTreeMap<String, String>,
}

pub struct CreatePipelineUseCase {
    repository_settings: Arc<dyn RepositorySettingsStorePort>,
    system_settings: Arc<dyn SystemSettingsStorePort>,
    pipelines: Arc<dyn PipelineStorePort>,
    jobs: Arc<dyn JobStorePort>,
    file_reader: Arc<dyn PipelineFileReaderPort>,
    events: Arc<dyn PipelineEventPublisherPort>,
    job_execution: Arc<JobExecutionResolver>,
    repositories: Arc<dyn RepositoryStorePort>,
    users: Arc<dyn UserRepositoryPort>,
    notifications: Arc<dyn NotificationStorePort>,
    webhooks: Arc<dyn WebhookDispatcherPort>,
    protected_branches: Arc<ProtectedBranches>,
}

impl CreatePipelineUseCase {
    #[expect(clippy::too_many_arguments)]
    pub fn new(
        repository_settings: Arc<dyn RepositorySettingsStorePort>,
        system_settings: Arc<dyn SystemSettingsStorePort>,
        pipelines: Arc<dyn PipelineStorePort>,
        jobs: Arc<dyn JobStorePort>,
        file_reader: Arc<dyn PipelineFileReaderPort>,
        events: Arc<dyn PipelineEventPublisherPort>,
        job_execution: Arc<JobExecutionResolver>,
        repositories: Arc<dyn RepositoryStorePort>,
        users: Arc<dyn UserRepositoryPort>,
        notifications: Arc<dyn NotificationStorePort>,
        webhooks: Arc<dyn WebhookDispatcherPort>,
        protected_branches: Arc<ProtectedBranches>,
    ) -> Self {
        Self {
            repository_settings,
            system_settings,
            pipelines,
            jobs,
            file_reader,
            events,
            job_execution,
            repositories,
            users,
            notifications,
            webhooks,
            protected_branches,
        }
    }

    /// The pipelines a push, a merge, a tag or a merge request starts: one for each pipeline file, the main one and the
    /// workflows, whose `on` names that event. None when CI is off, or no file starts on it or keeps a job. An invalid
    /// file still gives a pipeline, failed from the start with the parser's message and no jobs, so the pusher sees why.
    /// `Err` is for real failures. The files that count are those in `commit_sha`.
    pub async fn execute(
        &self,
        repository_id: Uuid,
        repository_disk_path: &str,
        commit_sha: &str,
        triggered_by: Uuid,
        trigger: PipelineTrigger,
    ) -> Result<Vec<Pipeline>, DomainError> {
        let (source, event) = match trigger {
            PipelineTrigger::MergeRequest { .. } => {
                (PipelineSource::MergeRequest, Trigger::MergeRequest)
            }
            PipelineTrigger::Tag { .. } => (PipelineSource::Push, Trigger::Tag),
            PipelineTrigger::Branch { .. } => (PipelineSource::Push, Trigger::Push),
        };
        let settings = self
            .repository_settings
            .get_or_create_default(repository_id)
            .await?;
        if !settings.ci_enabled {
            return Ok(Vec::new());
        }
        let files = self
            .pipeline_files(
                repository_disk_path,
                commit_sha,
                &settings.pipeline_file_path,
            )
            .await?;
        let mut pipelines = Vec::new();
        for file in files {
            if file
                .definition
                .as_ref()
                .is_ok_and(|definition| !definition.starts_on(event))
            {
                continue;
            }
            // Nobody is there to fill in the inputs: they take their defaults.
            let variables = file
                .definition
                .as_ref()
                .map(PipelineDefinition::input_defaults)
                .unwrap_or_default();
            let run = Run {
                repository_id,
                repository_disk_path,
                commit_sha,
                triggered_by,
                trigger: trigger.clone(),
                source,
                variables,
            };
            if let Some(pipeline) = self.create(run, file).await? {
                pipelines.push(pipeline);
            }
        }
        Ok(pipelines)
    }

    /// A pipeline someone starts on a branch or a tag: of the main pipeline file, or of `workflow`, with `variables`,
    /// which are its inputs when it declares some. The caller has checked who may, and the variables' names. Unlike
    /// after a push, nothing to run is an error that says why.
    #[expect(clippy::too_many_arguments)]
    pub async fn run_by_hand(
        &self,
        repository_id: Uuid,
        repository_disk_path: &str,
        commit_sha: &str,
        triggered_by: Uuid,
        trigger: PipelineTrigger,
        workflow: Option<&str>,
        variables: BTreeMap<String, String>,
    ) -> Result<Pipeline, DomainError> {
        let run = Run {
            repository_id,
            repository_disk_path,
            commit_sha,
            triggered_by,
            trigger,
            source: PipelineSource::Web,
            variables,
        };
        self.create_for(run, workflow, Trigger::Manual)
            .await?
            .ok_or_else(|| {
                DomainError::Validation(
                    "the pipeline file has no job for this branch or tag".to_string(),
                )
            })
    }

    /// The pipeline a schedule starts on the tip of `branch`, of the main pipeline file or of `workflow`, with the rights
    /// of `triggered_by`. `None` when the file keeps no job for scheduled pipelines of this branch; an error says why
    /// nothing could start.
    #[expect(clippy::too_many_arguments)]
    pub async fn run_on_schedule(
        &self,
        repository_id: Uuid,
        repository_disk_path: &str,
        commit_sha: &str,
        triggered_by: Uuid,
        branch: String,
        workflow: Option<&str>,
        variables: BTreeMap<String, String>,
        schedule_id: Uuid,
    ) -> Result<Option<Pipeline>, DomainError> {
        let run = Run {
            repository_id,
            repository_disk_path,
            commit_sha,
            triggered_by,
            trigger: PipelineTrigger::Branch {
                name: branch,
                previous_sha: None,
            },
            source: PipelineSource::Schedule(Some(schedule_id)),
            variables,
        };
        self.create_for(run, workflow, Trigger::Schedule).await
    }

    /// A pipeline of one file, started on `event` rather than by what changed in the repository.
    async fn create_for(
        &self,
        run: Run<'_>,
        workflow: Option<&str>,
        event: Trigger,
    ) -> Result<Option<Pipeline>, DomainError> {
        let settings = self
            .repository_settings
            .get_or_create_default(run.repository_id)
            .await?;
        if !settings.ci_enabled {
            return Err(DomainError::Validation(
                "CI is turned off for this repository".to_string(),
            ));
        }
        let file = match workflow {
            None => self
                .read_file(
                    run.repository_disk_path,
                    run.commit_sha,
                    None,
                    &settings.pipeline_file_path,
                )
                .await?
                .ok_or_else(|| {
                    DomainError::Validation(format!(
                        "there is no pipeline file '{}' in this commit",
                        settings.pipeline_file_path
                    ))
                })?,
            Some(key) => self
                .read_workflow(run.repository_disk_path, run.commit_sha, key)
                .await?
                .ok_or_else(|| DomainError::NotFound(format!("workflow '{key}'")))?,
        };
        if let Ok(definition) = &file.definition {
            if !definition.starts_on(event) {
                return Err(DomainError::Validation(format!(
                    "{} can't be started this way: its `on` doesn't list {}",
                    file.describe(),
                    event.as_str()
                )));
            }
            let variables = definition
                .resolve_inputs(&run.variables)
                .map_err(DomainError::Validation)?;
            return self.create(Run { variables, ..run }, file).await;
        }
        self.create(run, file).await
    }

    async fn create(
        &self,
        run: Run<'_>,
        file: PipelineFile,
    ) -> Result<Option<Pipeline>, DomainError> {
        let merge_request = match &run.trigger {
            PipelineTrigger::MergeRequest { run, .. } => Some(run.clone()),
            _ => None,
        };
        let engine = self.system_settings.get().await?.execution_engine;
        let new_pipeline = NewPipeline {
            repository_id: run.repository_id,
            commit_sha: run.commit_sha.to_string(),
            execution_engine: engine,
            triggered_by: run.triggered_by,
            merge_request,
            git_ref: run.trigger.git_ref(),
            rerun_of: None,
            source: run.source,
            variables: run.variables,
            workflow: PipelineWorkflow {
                key: file.key.clone(),
                name: file
                    .definition
                    .as_ref()
                    .ok()
                    .and_then(|definition| definition.name.clone()),
            },
        };
        let definition = match file.definition {
            Ok(definition) => definition,
            Err(message) => return self.record_invalid_pipeline(new_pipeline, &message).await,
        };
        if self.pipelines.count_active(run.repository_id).await? >= MAX_ACTIVE_PIPELINES {
            let message = too_many_active_pipelines();
            return match run.source {
                PipelineSource::Web | PipelineSource::Schedule(_) => {
                    Err(DomainError::Conflict(message))
                }
                _ => self.record_invalid_pipeline(new_pipeline, &message).await,
            };
        }

        let event = match (&run.source, &run.trigger) {
            (PipelineSource::Schedule(_), PipelineTrigger::Branch { name, .. }) => {
                RuleEvent::Schedule(name)
            }
            _ => run.trigger.rule_event(),
        };
        // Each workflow is read once, however many jobs call it.
        let mut read: BTreeMap<&str, Option<Result<Arc<PipelineDefinition>, String>>> =
            BTreeMap::new();
        let mut calls: BTreeMap<String, (Arc<PipelineDefinition>, BTreeMap<String, String>)> =
            BTreeMap::new();
        for (name, job) in &definition.jobs {
            let Some(key) = &job.workflow else { continue };
            if !read.contains_key(key.as_str()) {
                if read.len() == MAX_CALLED_WORKFLOWS {
                    let message = format!(
                        "the pipeline calls more than {MAX_CALLED_WORKFLOWS} different workflows"
                    );
                    return self.record_invalid_pipeline(new_pipeline, &message).await;
                }
                let file = self
                    .read_workflow(run.repository_disk_path, run.commit_sha, key)
                    .await?;
                read.insert(key, file.map(|file| file.definition.map(Arc::new)));
            }
            let called = match read[key.as_str()].clone() {
                None => Err(format!("there is no workflow '{key}' in this commit")),
                Some(Err(message)) => Err(format!("workflow '{key}' is invalid: {message}")),
                Some(Ok(called)) if called.calls_workflows() => Err(format!(
                    "workflow '{key}' calls another workflow, and a called workflow can't"
                )),
                Some(Ok(called)) => called
                    .resolve_inputs(&job.with)
                    .map(|inputs| (called, inputs)),
            };
            match called {
                Ok(called) => {
                    calls.insert(name.clone(), called);
                }
                Err(reason) => {
                    let message = format!("job '{name}' can't call its workflow: {reason}");
                    return self.record_invalid_pipeline(new_pipeline, &message).await;
                }
            }
        }

        let problem = calls_problem(
            &definition,
            calls
                .iter()
                .map(|(name, (called, inputs))| (name.as_str(), called.as_ref(), inputs)),
        );
        if let Some(message) = problem {
            return self.record_invalid_pipeline(new_pipeline, &message).await;
        }

        let reads_changes = reads_changed_paths(&definition)
            || calls
                .values()
                .any(|(called, _)| reads_changed_paths(called));
        let changed_paths = match reads_changes {
            true => {
                self.changed_paths(run.repository_disk_path, run.commit_sha, &run.trigger)
                    .await
            }
            false => None,
        };
        let selected = select_jobs(&definition, event, changed_paths.as_deref());
        let called: BTreeMap<String, CalledWorkflow<'_>> = calls
            .iter()
            .map(|(name, (called, inputs))| {
                (
                    name.clone(),
                    CalledWorkflow {
                        definition: called,
                        jobs: select_jobs(called, event, changed_paths.as_deref()),
                        inputs: inputs.clone(),
                    },
                )
            })
            .collect();
        let planned = expand_calls(&definition, &selected, &called);
        if planned.is_empty() {
            return match new_pipeline.merge_request {
                Some(_) => self.record_pipeline_with_nothing_to_run(new_pipeline).await,
                None => Ok(None),
            };
        }

        if let Some(reason) = planned
            .iter()
            .find_map(|p| engine.refuses(&p.name, p.job.image.as_deref(), &p.job.tags))
        {
            return self.record_invalid_pipeline(new_pipeline, &reason).await;
        }

        // Jobs are listed by creation time, and that's the only place the pipeline page can read the stage order from:
        // `expand_calls` gives them in that order.
        let jobs = planned
            .into_iter()
            .map(|planned| {
                let job = planned.job;
                PlannedJob::Run(Box::new(NewJob {
                    pipeline_id: Uuid::nil(),
                    manual: job.rules.as_ref().is_some_and(JobRules::is_manual),
                    stage: job.stage,
                    name: planned.name,
                    image: job.image,
                    script: job.script,
                    variables: job.variables,
                    needs: job.needs,
                    tags: job.tags,
                    cache: job.cache,
                    artifacts: job.artifacts.as_ref().map(|artifacts| artifacts.spec()),
                    started_by: None,
                    secrets: planned.secrets,
                }))
            })
            .collect();
        self.start(new_pipeline, jobs).await.map(Some)
    }

    /// What this pipeline changes, when a job asks. `None` when it can't be told, which runs the job rather than skips it.
    async fn changed_paths(
        &self,
        repository_disk_path: &str,
        commit_sha: &str,
        trigger: &PipelineTrigger,
    ) -> Option<Vec<String>> {
        let base_sha = trigger.base_sha()?;
        self.file_reader
            .changed_paths(repository_disk_path, base_sha, commit_sha)
            .await
            .inspect_err(|err| {
                tracing::warn!(error = %err, base_sha, commit_sha, "failed to compare two commits for `rules: changes`");
            })
            .ok()
            .flatten()
            .filter(|paths| paths.len() <= MAX_CHANGED_PATHS)
    }

    /// A merge request whose `rules` leave no job still gets a pipeline, succeeded from the start: nothing had to be
    /// checked on this commit, and a merge that requires a successful pipeline must not wait for one that never comes.
    async fn record_pipeline_with_nothing_to_run(
        &self,
        new_pipeline: NewPipeline,
    ) -> Result<Option<Pipeline>, DomainError> {
        let pipeline = self.pipelines.create(new_pipeline).await?;
        self.pipelines
            .update_status(pipeline.id, PipelineStatus::Success)
            .await?;
        self.events
            .publish_pipeline_event(
                pipeline.id,
                PipelineEvent::StatusChanged {
                    status: PipelineStatus::Success,
                },
            )
            .await
            .ok();
        self.pipelines.find_by_id(pipeline.id).await
    }

    async fn record_invalid_pipeline(
        &self,
        new_pipeline: NewPipeline,
        message: &str,
    ) -> Result<Option<Pipeline>, DomainError> {
        let pipeline = self.pipelines.create_failed(new_pipeline, message).await?;
        self.events
            .publish_pipeline_event(
                pipeline.id,
                PipelineEvent::StatusChanged {
                    status: PipelineStatus::Failed,
                },
            )
            .await
            .ok();
        notify_pipeline_failure(
            Some(pipeline.triggered_by),
            pipeline.id,
            &self.pipelines,
            &self.repositories,
            &self.users,
            &self.notifications,
            &self.webhooks,
        )
        .await;
        Ok(Some(pipeline))
    }
}
