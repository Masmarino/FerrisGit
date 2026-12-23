use std::collections::BTreeMap;
use std::sync::Arc;

use ferrisgit_domain::branch::BranchInfo;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{JobStatus, JobStorePort, NewJob};
use ferrisgit_domain::notification::NotificationStorePort;
use ferrisgit_domain::pipeline::{
    MergeRequestPipeline, NewPipeline, Pipeline, PipelineRef, PipelineSource, PipelineStatus,
    PipelineStorePort, PipelineWorkflow,
};
use ferrisgit_domain::pipeline_definition::{PipelineDefinition, parse_pipeline_definition};
use ferrisgit_domain::pipeline_events::{JobEvent, PipelineEvent, PipelineEventPublisherPort};
use ferrisgit_domain::pipeline_file_reader::PipelineFileReaderPort;
use ferrisgit_domain::pipeline_rules::{JobRules, RuleEvent, reads_changed_paths, select_jobs};
use ferrisgit_domain::protected_branch::RefUpdate;
use ferrisgit_domain::repository::RepositoryStorePort;
use ferrisgit_domain::settings::{RepositorySettingsStorePort, SystemSettingsStorePort};
use ferrisgit_domain::tag::TagInfo;
use ferrisgit_domain::user::UserRepositoryPort;
use ferrisgit_domain::webhook_dispatcher::WebhookDispatcherPort;
use ferrisgit_domain::workflow::{
    CalledWorkflow, MAX_WORKFLOWS, Trigger, WORKFLOWS_DIR, expand_calls, is_workflow_key,
    workflow_key_of_file, workflow_paths,
};
use uuid::Uuid;

use crate::job_execution_resolver::JobExecutionResolver;
use crate::use_cases::report_job_result::{ReportJobResultUseCase, notify_pipeline_failure};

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
/// only a request, and git may have refused it. A tag runs on the commit it peels to, not on its annotated tag object.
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
            let tag = tags.iter().find(|tag| tag.name == name)?;
            Some(PushedPipeline {
                commit_sha: tag.target_sha.clone(),
                trigger: PipelineTrigger::Tag {
                    name: name.to_string(),
                },
            })
        })
        .collect()
}

/// A pipeline file at a commit: the main one, or a workflow.
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineFile {
    /// The workflow's key; `None` for the main pipeline file.
    pub key: Option<String>,
    pub path: String,
    /// What it says, or why it can't be read.
    pub definition: Result<PipelineDefinition, String>,
}

impl PipelineFile {
    fn describe(&self) -> String {
        match &self.key {
            Some(key) => format!("workflow '{key}'"),
            None => "the pipeline file".to_string(),
        }
    }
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

/// A job of a pipeline about to be created.
pub(crate) enum PlannedJob {
    /// To run. Its `pipeline_id` isn't known yet and is filled in with the pipeline's.
    Run(Box<NewJob>),
    /// The finished job of another pipeline, taken over with its result.
    Keep(Uuid),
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
}

impl CreatePipelineUseCase {
    #[allow(clippy::too_many_arguments)]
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
    #[allow(clippy::too_many_arguments)]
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
    #[allow(clippy::too_many_arguments)]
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

    /// The pipeline files of the repository at `commit_sha`, for a list of what can be started. Errors are what CI
    /// being off means: no file.
    pub async fn files_at(
        &self,
        repository_id: Uuid,
        repository_disk_path: &str,
        commit_sha: &str,
    ) -> Result<Vec<PipelineFile>, DomainError> {
        let settings = self
            .repository_settings
            .get_or_create_default(repository_id)
            .await?;
        self.pipeline_files(
            repository_disk_path,
            commit_sha,
            &settings.pipeline_file_path,
        )
        .await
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

    /// The main pipeline file, then the workflows, by key. At most `MAX_WORKFLOWS` workflows are read.
    async fn pipeline_files(
        &self,
        repository_disk_path: &str,
        commit_sha: &str,
        main_path: &str,
    ) -> Result<Vec<PipelineFile>, DomainError> {
        let mut files = Vec::new();
        if let Some(main) = self
            .read_file(repository_disk_path, commit_sha, None, main_path)
            .await?
        {
            files.push(main);
        }
        let names = self
            .file_reader
            .list_directory(repository_disk_path, commit_sha, WORKFLOWS_DIR)
            .await?;
        let mut keys: Vec<&str> = names
            .iter()
            .filter(|name| format!("{WORKFLOWS_DIR}/{name}") != main_path)
            .filter_map(|name| workflow_key_of_file(name))
            .collect();
        keys.dedup();
        for key in keys.into_iter().take(MAX_WORKFLOWS) {
            if let Some(file) = self
                .read_workflow(repository_disk_path, commit_sha, key)
                .await?
            {
                files.push(file);
            }
        }
        Ok(files)
    }

    async fn read_workflow(
        &self,
        repository_disk_path: &str,
        commit_sha: &str,
        key: &str,
    ) -> Result<Option<PipelineFile>, DomainError> {
        if !is_workflow_key(key) {
            return Ok(None);
        }
        for path in workflow_paths(key) {
            if let Some(file) = self
                .read_file(repository_disk_path, commit_sha, Some(key), &path)
                .await?
            {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    async fn read_file(
        &self,
        repository_disk_path: &str,
        commit_sha: &str,
        key: Option<&str>,
        path: &str,
    ) -> Result<Option<PipelineFile>, DomainError> {
        let Some(bytes) = self
            .file_reader
            .read_file_at_revision(repository_disk_path, commit_sha, path)
            .await?
        else {
            return Ok(None);
        };
        let definition = match String::from_utf8(bytes) {
            Ok(yaml) => parse_pipeline_definition(&yaml).map_err(|e| e.to_string()),
            Err(e) => Err(format!("pipeline file is not valid UTF-8: {e}")),
        };
        Ok(Some(PipelineFile {
            key: key.map(str::to_string),
            path: path.to_string(),
            definition,
        }))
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

        let event = match (&run.source, &run.trigger) {
            (PipelineSource::Schedule(_), PipelineTrigger::Branch { name, .. }) => {
                RuleEvent::Schedule(name)
            }
            _ => run.trigger.rule_event(),
        };
        let mut calls: BTreeMap<String, (PipelineDefinition, BTreeMap<String, String>)> =
            BTreeMap::new();
        for (name, job) in &definition.jobs {
            let Some(key) = &job.workflow else { continue };
            let called = match self
                .read_workflow(run.repository_disk_path, run.commit_sha, key)
                .await?
            {
                None => Err(format!("there is no workflow '{key}' in this commit")),
                Some(PipelineFile {
                    definition: Err(message),
                    ..
                }) => Err(format!("workflow '{key}' is invalid: {message}")),
                Some(PipelineFile {
                    definition: Ok(called),
                    ..
                }) if called.calls_workflows() => Err(format!(
                    "workflow '{key}' calls another workflow, and a called workflow can't"
                )),
                Some(PipelineFile {
                    definition: Ok(called),
                    ..
                }) => called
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

    /// Runs the commit of `original` again in a new pipeline, for `triggered_by`, on the engine the instance uses now.
    pub(crate) async fn run_again(
        &self,
        original: &Pipeline,
        jobs: Vec<PlannedJob>,
        triggered_by: Uuid,
    ) -> Result<Pipeline, DomainError> {
        let settings = self
            .repository_settings
            .get_or_create_default(original.repository_id)
            .await?;
        if !settings.ci_enabled {
            return Err(DomainError::Validation(
                "CI is turned off for this repository".to_string(),
            ));
        }
        let engine = self.system_settings.get().await?.execution_engine;
        let refusal = jobs.iter().find_map(|planned| match planned {
            PlannedJob::Run(job) => engine.refuses(&job.name, job.image.as_deref(), &job.tags),
            PlannedJob::Keep(_) => None,
        });
        if let Some(reason) = refusal {
            return Err(DomainError::Validation(reason));
        }
        self.start(
            NewPipeline {
                repository_id: original.repository_id,
                commit_sha: original.commit_sha.clone(),
                execution_engine: engine,
                triggered_by,
                merge_request: original.merge_request.clone(),
                git_ref: original.git_ref.clone(),
                rerun_of: Some(original.id),
                source: original.source,
                variables: self.pipelines.variables(original.id).await?,
                workflow: original.workflow.clone(),
            },
            jobs,
        )
        .await
    }

    /// Creates the pipeline and its jobs, which come in stage order, and starts those that wait on nothing.
    async fn start(
        &self,
        new_pipeline: NewPipeline,
        jobs: Vec<PlannedJob>,
    ) -> Result<Pipeline, DomainError> {
        let pipeline = self.pipelines.create(new_pipeline).await?;
        self.events
            .publish_pipeline_event(
                pipeline.id,
                PipelineEvent::StatusChanged {
                    status: PipelineStatus::Pending,
                },
            )
            .await
            .ok();

        for planned in jobs {
            let job = match planned {
                PlannedJob::Run(new_job) => {
                    self.jobs
                        .create(NewJob {
                            pipeline_id: pipeline.id,
                            ..*new_job
                        })
                        .await?
                }
                PlannedJob::Keep(id) => self.jobs.copy_finished(id, pipeline.id).await?,
            };
            self.events
                .publish_job_event(job.id, JobEvent::StatusChanged { status: job.status })
                .await
                .ok();
        }

        self.release(pipeline).await
    }

    /// Hands the jobs that can start to what runs them, then gives the pipeline its outcome if nothing is left to run without
    /// someone starting a manual job. After its creation, and after someone starts one of its manual jobs.
    pub(crate) async fn release(&self, pipeline: Pipeline) -> Result<Pipeline, DomainError> {
        let report = ReportJobResultUseCase::new(
            self.jobs.clone(),
            self.pipelines.clone(),
            self.events.clone(),
            self.job_execution.clone(),
        );
        // Same rule as for every later release: the report-result use case asks `list_runnable` again as jobs succeed.
        for job in self.jobs.list_runnable(pipeline.id).await? {
            let executor = self.job_execution.resolve(pipeline.execution_engine, &job);
            if let Err(err) = executor.submit(&job).await {
                tracing::error!(error = %err, job_id = %job.id, "failed to submit job to execution engine; marking it failed");
                let notify = report.execute(job.id, JobStatus::Failed).await?;
                notify_pipeline_failure(
                    notify,
                    pipeline.id,
                    &self.pipelines,
                    &self.repositories,
                    &self.users,
                    &self.notifications,
                    &self.webhooks,
                )
                .await;
            }
        }

        // A pipeline whose jobs all wait to be started, or that runs again a failed job something else still blocks, has
        // nothing to wait for.
        report.skip_unreachable_jobs(pipeline.id).await?;
        let notify = report.finish_if_settled(pipeline.id).await?;
        notify_pipeline_failure(
            notify,
            pipeline.id,
            &self.pipelines,
            &self.repositories,
            &self.users,
            &self.notifications,
            &self.webhooks,
        )
        .await;
        Ok(self
            .pipelines
            .find_by_id(pipeline.id)
            .await?
            .unwrap_or(pipeline))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        FakeEvents, FakeExecution, FakeFileReader, FakeJobs, FakeNotifications, FakePipelines,
        FakeRepositories, FakeRepositorySettings, FakeSystemSettings, FakeUsers, FakeWebhooks,
    };
    use crate::use_cases::fixtures::{repository, system_settings, user};
    use async_trait::async_trait;
    use ferrisgit_domain::job::Job;
    use ferrisgit_domain::job_execution::JobExecutionPort;
    use ferrisgit_domain::settings::{ExecutionEngine, RepositorySettings, SystemSettings};
    use ferrisgit_domain::user::User;

    const COMPILE_ONLY_YAML: &[u8] = b"stages: [build]\njobs:\n  compile:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo build\"]\n";

    /// What a test can change: the pipeline file in the commit, CI on or off, the active engine and, unless `executor`
    /// replaces it, a recording `FakeExecution` behind both engines.
    struct Config {
        file: Option<Vec<u8>>,
        ci_enabled: bool,
        engine: ExecutionEngine,
        executor: Option<Arc<dyn JobExecutionPort>>,
    }

    impl Config {
        fn with_file(file: &[u8]) -> Self {
            Self {
                file: Some(file.to_vec()),
                ci_enabled: true,
                engine: ExecutionEngine::DockerRunners,
                executor: None,
            }
        }
    }

    struct Setup {
        use_case: CreatePipelineUseCase,
        repository_id: Uuid,
        pipelines: Arc<FakePipelines>,
        jobs: Arc<FakeJobs>,
        events: Arc<FakeEvents>,
        execution: Arc<FakeExecution>,
        notifications: Arc<FakeNotifications>,
    }

    fn setup(config: Config) -> Setup {
        let repo = repository(Uuid::new_v4());
        let repository_id = repo.id;
        // The failure notification looks the owner up by `repo.owner_id`, so seed that exact id.
        let owner = User {
            id: repo.owner_id,
            ..user("florian")
        };
        let pipelines = Arc::new(FakePipelines::empty());
        let jobs = Arc::new(FakeJobs::empty());
        let events = Arc::new(FakeEvents::new());
        let execution = Arc::new(FakeExecution::new());
        let notifications = Arc::new(FakeNotifications::empty());
        let executor = config.executor.unwrap_or_else(|| execution.clone());
        let use_case = CreatePipelineUseCase::new(
            Arc::new(FakeRepositorySettings::new(RepositorySettings {
                repository_id,
                pipeline_file_path: ".ferrisgit-ci.yml".to_string(),
                ci_enabled: config.ci_enabled,
                required_approvals: 0,
                pipeline_must_succeed: false,
                default_merge_method: Default::default(),
            })),
            Arc::new(FakeSystemSettings::new(SystemSettings {
                execution_engine: config.engine,
                ..system_settings()
            })),
            pipelines.clone(),
            jobs.clone(),
            Arc::new(FakeFileReader::new(config.file)),
            events.clone(),
            Arc::new(JobExecutionResolver::new(executor.clone(), executor)),
            Arc::new(FakeRepositories::new(vec![repo])),
            Arc::new(FakeUsers::new(vec![owner])),
            notifications.clone(),
            Arc::new(FakeWebhooks::default()),
        );
        Setup {
            use_case,
            repository_id,
            pipelines,
            jobs,
            events,
            execution,
            notifications,
        }
    }

    fn setup_with_file(file: Option<Vec<u8>>) -> Setup {
        setup(Config {
            file,
            ..Config::with_file(b"")
        })
    }

    fn pushed_branch(name: &str) -> PipelineTrigger {
        PipelineTrigger::Branch {
            name: name.to_string(),
            previous_sha: Some("before".to_string()),
        }
    }

    async fn run(setup: &Setup, trigger: PipelineTrigger) -> Option<Pipeline> {
        setup
            .use_case
            .execute(
                setup.repository_id,
                "path",
                "abc123",
                Uuid::new_v4(),
                trigger,
            )
            .await
            .unwrap()
            .into_iter()
            .next()
    }

    async fn push(setup: &Setup) -> Option<Pipeline> {
        run(setup, pushed_branch("main")).await
    }

    fn merge_request_trigger() -> PipelineTrigger {
        PipelineTrigger::MergeRequest {
            run: MergeRequestPipeline {
                merge_request_id: Uuid::new_v4(),
                source_sha: "tip".to_string(),
            },
            target_sha: "base".to_string(),
        }
    }

    fn job_names(setup: &Setup) -> Vec<String> {
        setup.jobs.snapshot().into_iter().map(|j| j.name).collect()
    }

    /// `build` has the given rules, `deploy` needs it, and `always` has neither.
    fn file_with_rules(rules: &str) -> Vec<u8> {
        format!(
            "stages: [build, deploy]\njobs:\n  always:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n  build:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {rules}\n  deploy:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n    needs: [build]\n"
        )
        .into_bytes()
    }

    #[tokio::test]
    async fn the_rules_decide_which_jobs_each_kind_of_pipeline_gets() {
        let file = file_with_rules("{branches: ['release/*'], tags: ['v*']}");
        let with_build = vec!["always", "build", "deploy"];
        let without_build = vec!["always"];
        for (trigger, expected) in [
            (pushed_branch("release/1"), &with_build),
            (pushed_branch("main"), &without_build),
            (
                PipelineTrigger::Tag {
                    name: "v1".to_string(),
                },
                &with_build,
            ),
            (
                PipelineTrigger::Tag {
                    name: "nightly".to_string(),
                },
                &without_build,
            ),
            (merge_request_trigger(), &without_build),
        ] {
            let setup = setup(Config::with_file(&file));

            run(&setup, trigger.clone()).await.expect("a pipeline");

            assert_eq!(&job_names(&setup), expected, "{trigger:?}");
        }
    }

    #[tokio::test]
    async fn a_job_left_out_is_never_submitted_and_the_stage_after_it_can_still_run() {
        let yaml = b"stages: [build, test]\njobs:\n  skipped:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n  unit:\n    stage: test\n    image: alpine\n    script: [\"true\"]\n";
        let setup = setup(Config::with_file(yaml));

        push(&setup).await.unwrap();

        let jobs = setup.jobs.snapshot();
        assert_eq!(job_names(&setup), vec!["unit"]);
        assert_eq!(
            setup.execution.submitted(),
            vec![jobs[0].id],
            "no job of an earlier stage is left to wait for"
        );
    }

    #[tokio::test]
    async fn a_push_that_leaves_no_job_creates_no_pipeline() {
        let yaml = b"stages: [build]\njobs:\n  release:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n";
        let setup = setup(Config::with_file(yaml));

        assert!(push(&setup).await.is_none());

        assert!(setup.pipelines.snapshot().is_empty());
        assert!(setup.events.pipeline_events().is_empty());
    }

    #[tokio::test]
    async fn a_merge_request_that_leaves_no_job_gets_a_pipeline_that_has_already_succeeded() {
        let yaml = b"stages: [build]\njobs:\n  release:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n";
        let setup = setup(Config::with_file(yaml));

        let pipeline = run(&setup, merge_request_trigger()).await.unwrap();

        assert_eq!(pipeline.status, PipelineStatus::Success);
        assert!(pipeline.merge_request.is_some());
        assert_eq!(
            setup.pipelines.snapshot()[0].status,
            PipelineStatus::Success
        );
        assert!(setup.jobs.snapshot().is_empty());
        let events = setup.events.pipeline_events();
        let (_, PipelineEvent::StatusChanged { status }) = &events[0];
        assert_eq!(*status, PipelineStatus::Success);
        assert!(setup.notifications.snapshot().is_empty());
    }

    #[tokio::test]
    async fn invalid_rules_make_the_pipeline_fail_with_their_message() {
        let setup = setup(Config::with_file(&file_with_rules("{tags: []}")));

        let pipeline = push(&setup).await.unwrap();

        assert_eq!(pipeline.status, PipelineStatus::Failed);
        assert_eq!(
            pipeline.error.as_deref(),
            Some("job 'build' has invalid `rules`: `tags` is empty")
        );
        assert!(setup.jobs.snapshot().is_empty());
    }

    #[tokio::test]
    async fn an_unknown_key_in_the_rules_makes_the_pipeline_fail_too() {
        let setup = setup(Config::with_file(&file_with_rules("{branch: [main]}")));

        let pipeline = push(&setup).await.unwrap();

        assert_eq!(pipeline.status, PipelineStatus::Failed);
        let error = pipeline.error.unwrap();
        assert!(error.contains("unknown field `branch`"), "{error}");
    }

    /// A `Setup` around a file reader the test keeps, to see what it was asked to compare.
    fn setup_with_changed_paths(
        paths: &[&str],
    ) -> (Setup, CreatePipelineUseCase, Arc<FakeFileReader>) {
        let setup = setup(Config::with_file(b""));
        let reader = Arc::new(
            FakeFileReader::new(Some(file_with_rules("{changes: ['src/**']}")))
                .with_changed_paths(paths),
        );
        let use_case = CreatePipelineUseCase::new(
            Arc::new(FakeRepositorySettings::new(RepositorySettings {
                repository_id: setup.repository_id,
                pipeline_file_path: ".ferrisgit-ci.yml".to_string(),
                ci_enabled: true,
                required_approvals: 0,
                pipeline_must_succeed: false,
                default_merge_method: Default::default(),
            })),
            Arc::new(FakeSystemSettings::new(system_settings())),
            setup.pipelines.clone(),
            setup.jobs.clone(),
            reader.clone(),
            setup.events.clone(),
            Arc::new(JobExecutionResolver::new(
                setup.execution.clone(),
                setup.execution.clone(),
            )),
            Arc::new(FakeRepositories::new(vec![])),
            Arc::new(FakeUsers::new(vec![])),
            setup.notifications.clone(),
            Arc::new(FakeWebhooks::default()),
        );
        (setup, use_case, reader)
    }

    async fn run_with(
        use_case: &CreatePipelineUseCase,
        setup: &Setup,
        trigger: PipelineTrigger,
    ) -> Option<Pipeline> {
        use_case
            .execute(
                setup.repository_id,
                "path",
                "abc123",
                Uuid::new_v4(),
                trigger,
            )
            .await
            .unwrap()
            .into_iter()
            .next()
    }

    #[tokio::test]
    async fn changes_compares_a_moved_branch_with_where_it_was() {
        let (setup, use_case, reader) = setup_with_changed_paths(&["src/main.rs"]);

        run_with(&use_case, &setup, pushed_branch("main")).await;

        assert_eq!(
            reader.compared(),
            vec![("before".to_string(), "abc123".to_string())]
        );
        assert_eq!(job_names(&setup), vec!["always", "build", "deploy"]);
    }

    #[tokio::test]
    async fn changes_compares_a_merge_request_with_the_tip_of_its_target() {
        let (setup, use_case, reader) = setup_with_changed_paths(&["README.md"]);

        run_with(&use_case, &setup, merge_request_trigger()).await;

        assert_eq!(
            reader.compared(),
            vec![("base".to_string(), "abc123".to_string())]
        );
        assert_eq!(job_names(&setup), vec!["always"]);
    }

    #[tokio::test]
    async fn changes_is_met_on_a_new_branch_and_on_a_tag_where_nothing_can_be_compared() {
        for trigger in [
            PipelineTrigger::Branch {
                name: "feature".to_string(),
                previous_sha: None,
            },
            PipelineTrigger::Tag {
                name: "v1".to_string(),
            },
        ] {
            let (setup, use_case, reader) = setup_with_changed_paths(&["README.md"]);

            run_with(&use_case, &setup, trigger).await;

            assert!(reader.compared().is_empty());
            assert_eq!(job_names(&setup), vec!["always", "build", "deploy"]);
        }
    }

    #[tokio::test]
    async fn nothing_is_compared_when_no_job_asks() {
        let setup = setup(Config::with_file(COMPILE_ONLY_YAML));
        let reader = Arc::new(FakeFileReader::new(Some(COMPILE_ONLY_YAML.to_vec())));
        let use_case = CreatePipelineUseCase::new(
            Arc::new(FakeRepositorySettings::new(RepositorySettings {
                repository_id: setup.repository_id,
                pipeline_file_path: ".ferrisgit-ci.yml".to_string(),
                ci_enabled: true,
                required_approvals: 0,
                pipeline_must_succeed: false,
                default_merge_method: Default::default(),
            })),
            Arc::new(FakeSystemSettings::new(system_settings())),
            setup.pipelines.clone(),
            setup.jobs.clone(),
            reader.clone(),
            setup.events.clone(),
            Arc::new(JobExecutionResolver::new(
                setup.execution.clone(),
                setup.execution.clone(),
            )),
            Arc::new(FakeRepositories::new(vec![])),
            Arc::new(FakeUsers::new(vec![])),
            setup.notifications.clone(),
            Arc::new(FakeWebhooks::default()),
        );

        run_with(&use_case, &setup, pushed_branch("main")).await;

        assert!(reader.compared().is_empty());
    }

    const ZERO: &str = "0000000000000000000000000000000000000000";
    const OLD: &str = "1111111111111111111111111111111111111111";
    const NEW: &str = "2222222222222222222222222222222222222222";
    const COMMIT: &str = "3333333333333333333333333333333333333333";

    fn update(old_sha: &str, new_sha: &str, ref_name: &str) -> RefUpdate {
        RefUpdate {
            old_sha: old_sha.to_string(),
            new_sha: new_sha.to_string(),
            ref_name: ref_name.to_string(),
        }
    }

    fn branch(name: &str, tip_sha: &str) -> BranchInfo {
        BranchInfo {
            name: name.to_string(),
            tip_sha: tip_sha.to_string(),
            is_default: false,
        }
    }

    fn tag(name: &str, target_sha: &str) -> TagInfo {
        TagInfo {
            name: name.to_string(),
            target_sha: target_sha.to_string(),
        }
    }

    #[test]
    fn a_push_asks_for_one_pipeline_per_branch_and_tag() {
        let pushed = pipelines_of_push(
            &[
                update(OLD, NEW, "refs/heads/main"),
                update(ZERO, NEW, "refs/heads/feature/x"),
                update(ZERO, NEW, "refs/tags/v1"),
            ],
            &[branch("main", NEW), branch("feature/x", NEW)],
            &[tag("v1", COMMIT)],
        );

        assert_eq!(
            pushed,
            vec![
                PushedPipeline {
                    commit_sha: NEW.to_string(),
                    trigger: PipelineTrigger::Branch {
                        name: "main".to_string(),
                        previous_sha: Some(OLD.to_string()),
                    },
                },
                PushedPipeline {
                    commit_sha: NEW.to_string(),
                    trigger: PipelineTrigger::Branch {
                        name: "feature/x".to_string(),
                        previous_sha: None,
                    },
                },
                PushedPipeline {
                    commit_sha: COMMIT.to_string(),
                    trigger: PipelineTrigger::Tag {
                        name: "v1".to_string(),
                    },
                },
            ],
            "the tag runs on the commit it peels to, not on the object the command names"
        );
    }

    #[test]
    fn deletions_other_refs_and_refused_updates_ask_for_nothing() {
        let pushed = pipelines_of_push(
            &[
                update(OLD, ZERO, "refs/heads/gone"),
                update(OLD, ZERO, "refs/tags/gone"),
                update(ZERO, NEW, "refs/notes/commits"),
                update(OLD, NEW, "refs/heads/refused"),
                update(ZERO, NEW, "refs/tags/refused"),
            ],
            &[branch("refused", OLD), branch("gone", OLD)],
            &[tag("gone", OLD)],
        );

        assert!(pushed.is_empty(), "{pushed:?}");
    }

    #[tokio::test]
    async fn ci_disabled_returns_none_without_touching_anything_else() {
        let setup = setup(Config {
            ci_enabled: false,
            ..Config::with_file(b"stages: []")
        });

        assert!(push(&setup).await.is_none());

        assert!(setup.pipelines.snapshot().is_empty());
        assert!(setup.jobs.snapshot().is_empty());
    }

    #[tokio::test]
    async fn a_commit_with_no_pipeline_file_returns_none() {
        let setup = setup_with_file(None);

        assert!(push(&setup).await.is_none());
    }

    #[tokio::test]
    async fn a_malformed_pipeline_file_still_creates_a_failed_pipeline_carrying_the_parser_message()
    {
        let setup = setup_with_file(Some(b"not: [valid, yaml".to_vec()));

        let pipeline = push(&setup)
            .await
            .expect("an invalid file must still produce a pipeline the pusher can see");

        assert_eq!(pipeline.status, PipelineStatus::Failed);
        assert_eq!(pipeline.commit_sha, "abc123");
        assert!(
            pipeline
                .error
                .as_deref()
                .unwrap()
                .starts_with("invalid YAML"),
            "the message is the parser's, got {:?}",
            pipeline.error
        );
        let stored = setup.pipelines.snapshot();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].status, PipelineStatus::Failed);
        assert_eq!(stored[0].error, pipeline.error);
        assert!(setup.jobs.snapshot().is_empty(), "no job is created");
        assert!(setup.execution.submitted().is_empty());
    }

    #[tokio::test]
    async fn an_invalid_pipeline_announces_its_failure_and_notifies_the_pusher() {
        let setup = setup_with_file(Some(b"stages: [a]\njobs: {}\nbogus".to_vec()));

        push(&setup).await.unwrap();

        let events = setup.events.pipeline_events();
        assert_eq!(events.len(), 1);
        let (_, PipelineEvent::StatusChanged { status }) = &events[0];
        assert_eq!(*status, PipelineStatus::Failed);
        assert_eq!(setup.notifications.snapshot().len(), 1);
    }

    #[tokio::test]
    async fn each_kind_of_invalid_file_reports_its_own_message() {
        let cases: [(&str, &str); 4] = [
            (
                "stages: [build]\njobs:\n  a:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n",
                "stage 'deploy'",
            ),
            (
                "stages: [build]\njobs:\n  a:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    needs: [ghost]\n",
                "ghost",
            ),
            (
                "stages: [build]\njobs:\n  a:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    needs: [b]\n  b:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    needs: [a]\n",
                "a -> b -> a",
            ),
            (
                "stages: [build]\njobs:\n  a:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    cache: [\"Bad Key\"]\n",
                "Bad Key",
            ),
        ];
        for (yaml, expected) in cases {
            let setup = setup_with_file(Some(yaml.as_bytes().to_vec()));

            let pipeline = push(&setup).await.unwrap();

            assert_eq!(pipeline.status, PipelineStatus::Failed, "{expected}");
            assert!(
                pipeline.error.as_deref().unwrap().contains(expected),
                "expected {expected:?} in {:?}",
                pipeline.error
            );
            assert!(setup.jobs.snapshot().is_empty());
        }
    }

    #[tokio::test]
    async fn a_pipeline_file_that_is_not_utf8_is_an_invalid_file_too() {
        let setup = setup_with_file(Some(vec![0xff, 0xfe, 0x00]));

        let pipeline = push(&setup).await.unwrap();

        assert_eq!(pipeline.status, PipelineStatus::Failed);
        assert!(pipeline.error.as_deref().unwrap().contains("UTF-8"));
    }

    #[tokio::test]
    async fn a_missing_pipeline_file_creates_no_pipeline_at_all() {
        let setup = setup_with_file(None);

        assert!(push(&setup).await.is_none());

        assert!(setup.pipelines.snapshot().is_empty());
        assert!(setup.events.pipeline_events().is_empty());
        assert!(setup.notifications.snapshot().is_empty());
    }

    const MANUAL_ONLY_YAML: &[u8] = b"stages: [deploy]\njobs:\n  release:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n    rules: {manual: true}\n";

    async fn run_by_hand(
        setup: &Setup,
        variables: &[(&str, &str)],
    ) -> Result<Pipeline, DomainError> {
        setup
            .use_case
            .run_by_hand(
                setup.repository_id,
                "path",
                "abc123",
                Uuid::new_v4(),
                pushed_branch("main"),
                None,
                variables
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            )
            .await
    }

    #[tokio::test]
    async fn a_manual_job_waits_to_be_started_and_is_never_submitted_on_its_own() {
        let file = file_with_rules("{manual: true}");
        let setup = setup(Config::with_file(&file));

        let pipeline = push(&setup).await.unwrap();

        let jobs = setup.jobs.snapshot();
        let build = jobs.iter().find(|job| job.name == "build").unwrap();
        assert!(build.manual);
        assert_eq!(build.status, JobStatus::Manual);
        let submitted = setup.execution.submitted();
        assert!(!submitted.contains(&build.id));
        assert_eq!(submitted.len(), 1, "only `always` starts");
        assert_eq!(pipeline.status, PipelineStatus::Pending);
    }

    #[tokio::test]
    async fn a_pipeline_whose_jobs_all_wait_to_be_started_has_already_succeeded() {
        let setup = setup(Config::with_file(MANUAL_ONLY_YAML));

        let pipeline = push(&setup).await.unwrap();

        assert_eq!(pipeline.status, PipelineStatus::Success);
        assert!(setup.execution.submitted().is_empty());
        assert_eq!(setup.jobs.snapshot()[0].status, JobStatus::Manual);
    }

    #[tokio::test]
    async fn a_pipeline_started_by_hand_keeps_its_source_and_variables() {
        let setup = setup(Config::with_file(COMPILE_ONLY_YAML));

        let pipeline = run_by_hand(&setup, &[("GREETING", "hi")]).await.unwrap();

        assert_eq!(pipeline.source, PipelineSource::Web);
        assert_eq!(
            setup.pipelines.variables(pipeline.id).await.unwrap(),
            BTreeMap::from([("GREETING".to_string(), "hi".to_string())])
        );
        assert_eq!(setup.execution.submitted().len(), 1);
    }

    #[tokio::test]
    async fn a_pipeline_started_by_hand_says_why_it_has_nothing_to_run() {
        let off = setup(Config {
            ci_enabled: false,
            ..Config::with_file(COMPILE_ONLY_YAML)
        });
        let no_file = setup_with_file(None);
        let no_job = setup(Config::with_file(
            b"stages: [deploy]\njobs:\n  release:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n",
        ));
        for (setup, message) in [
            (&off, "CI is turned off"),
            (&no_file, "no pipeline file '.ferrisgit-ci.yml'"),
            (&no_job, "no job for this branch or tag"),
        ] {
            match run_by_hand(setup, &[]).await {
                Err(DomainError::Validation(reason)) => {
                    assert!(reason.contains(message), "{reason}")
                }
                other => panic!("expected a refusal, got {other:?}"),
            }
            assert!(setup.pipelines.snapshot().is_empty());
        }
    }

    #[tokio::test]
    async fn a_scheduled_pipeline_keeps_the_jobs_of_its_branch_and_those_for_schedules() {
        let yaml = b"stages: [build]\njobs:\n  everywhere:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n  nightly:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {schedules: true}\n  on-main:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {branches: [main], changes: ['src/**']}\n  on-tags:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n";
        let setup = setup(Config::with_file(yaml));
        let schedule_id = Uuid::new_v4();

        let pipeline = setup
            .use_case
            .run_on_schedule(
                setup.repository_id,
                "path",
                "abc123",
                Uuid::new_v4(),
                "main".to_string(),
                None,
                BTreeMap::from([("SUITE".to_string(), "full".to_string())]),
                schedule_id,
            )
            .await
            .unwrap()
            .unwrap();

        assert_eq!(pipeline.source, PipelineSource::Schedule(Some(schedule_id)));
        assert_eq!(
            pipeline.git_ref,
            Some(PipelineRef::Branch("main".to_string()))
        );
        let mut names: Vec<String> = setup
            .jobs
            .snapshot()
            .into_iter()
            .map(|job| job.name)
            .collect();
        names.sort();
        assert_eq!(names, ["everywhere", "nightly", "on-main"]);
        assert_eq!(
            setup.pipelines.variables(pipeline.id).await.unwrap()["SUITE"],
            "full"
        );

        let pushed = setup_with_file(Some(yaml.to_vec()));
        push(&pushed).await.unwrap();
        assert!(
            !pushed
                .jobs
                .snapshot()
                .iter()
                .any(|job| job.name == "nightly"),
            "a job for schedules stays out of a push"
        );
    }

    #[tokio::test]
    async fn a_schedule_whose_branch_keeps_no_job_starts_nothing() {
        let setup = setup(Config::with_file(
            b"stages: [deploy]\njobs:\n  release:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n",
        ));

        let pipeline = setup
            .use_case
            .run_on_schedule(
                setup.repository_id,
                "path",
                "abc123",
                Uuid::new_v4(),
                "main".to_string(),
                None,
                BTreeMap::new(),
                Uuid::new_v4(),
            )
            .await
            .unwrap();

        assert!(pipeline.is_none());
        assert!(setup.pipelines.snapshot().is_empty());
    }

    #[tokio::test]
    async fn only_the_first_stage_is_submitted_at_creation_time() {
        let yaml = b"stages: [build, test, deploy]\njobs:\n  compile:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo build\"]\n  lint:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo clippy\"]\n  unit:\n    stage: test\n    image: rust:1.82\n    script: [\"cargo test\"]\n  ship:\n    stage: deploy\n    image: rust:1.82\n    script: [\"true\"]\n";
        let setup = setup(Config::with_file(yaml));

        push(&setup).await.unwrap();

        let submitted = setup.execution.submitted();
        let names: Vec<String> = setup
            .jobs
            .snapshot()
            .into_iter()
            .filter(|j| submitted.contains(&j.id))
            .map(|j| j.name)
            .collect();
        assert_eq!(
            names,
            vec!["compile", "lint"],
            "later stages wait for the barrier even though they declare no needs"
        );
    }

    #[tokio::test]
    async fn a_valid_pipeline_file_creates_the_pipeline_and_submits_every_job() {
        let setup = setup(Config::with_file(COMPILE_ONLY_YAML));

        let pipeline = push(&setup)
            .await
            .expect("a valid pipeline file must produce a pipeline");

        assert_eq!(pipeline.commit_sha, "abc123");
        assert_eq!(setup.jobs.snapshot().len(), 1);
        assert_eq!(
            setup.execution.submitted().len(),
            1,
            "the created job must be submitted to the execution engine"
        );
        assert!(
            setup
                .events
                .pipeline_events()
                .iter()
                .any(|(_, e)| e.event_type() == "PipelineStatusChanged")
        );
        assert!(
            setup
                .events
                .job_events()
                .iter()
                .any(|(_, e)| e.event_type() == "JobStatusChanged")
        );
    }

    #[tokio::test]
    async fn the_created_pipeline_is_tagged_with_the_currently_active_engine() {
        let setup = setup(Config {
            engine: ExecutionEngine::Kubernetes,
            ..Config::with_file(COMPILE_ONLY_YAML)
        });

        let pipeline = push(&setup).await.unwrap();

        assert_eq!(pipeline.execution_engine, ExecutionEngine::Kubernetes);
    }

    #[tokio::test]
    async fn jobs_are_created_in_stage_order_not_alphabetical_order() {
        // Creation order has to follow `stages`, not the BTreeMap's alphabetical one.
        let yaml = b"stages: [prepare, check]\njobs:\n  a-check:\n    stage: check\n    image: alpine:3.24\n    script: [\"true\"]\n  z-prepare:\n    stage: prepare\n    image: alpine:3.24\n    script: [\"true\"]\n";
        let setup = setup(Config::with_file(yaml));

        push(&setup).await.unwrap();

        let stages: Vec<String> = setup.jobs.snapshot().into_iter().map(|j| j.stage).collect();
        assert_eq!(stages, vec!["prepare", "check"]);
    }

    #[tokio::test]
    async fn a_job_with_unmet_needs_is_not_submitted_at_creation_time() {
        let yaml = b"stages: [build, test]\njobs:\n  compile:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo build\"]\n  unit-tests:\n    stage: test\n    image: rust:1.82\n    script: [\"cargo test\"]\n    needs: [compile]\n";
        let setup = setup(Config::with_file(yaml));

        push(&setup).await.unwrap();

        assert_eq!(
            setup.execution.submitted().len(),
            1,
            "only the needs-less job (compile) should be submitted; unit-tests must wait"
        );
    }

    #[tokio::test]
    async fn a_submission_failure_marks_the_job_failed_instead_of_aborting_pipeline_creation() {
        let setup = setup(Config {
            engine: ExecutionEngine::Kubernetes,
            executor: Some(Arc::new(FailingExecution)),
            ..Config::with_file(COMPILE_ONLY_YAML)
        });

        let _pipeline = push(&setup)
            .await
            .expect("the pipeline row itself must still be created");

        assert_eq!(
            setup.jobs.snapshot()[0].status,
            JobStatus::Failed,
            "a job whose submission fails must end up Failed, not stuck Pending forever"
        );
        assert_eq!(
            setup.pipelines.snapshot()[0].status,
            PipelineStatus::Failed,
            "the pipeline must reach a terminal status too, via the same aggregation ReportJobResultUseCase already does"
        );
        assert_eq!(
            setup.notifications.snapshot().len(),
            1,
            "the submission-failure path must notify the pipeline's pusher exactly once"
        );
    }

    struct FailingExecution;
    #[async_trait]
    impl JobExecutionPort for FailingExecution {
        async fn submit(&self, _job: &Job) -> Result<(), DomainError> {
            Err(DomainError::Infrastructure(
                "simulated Kubernetes API failure".to_string(),
            ))
        }
        async fn cancel(&self, _job: &Job) -> Result<(), DomainError> {
            unimplemented!()
        }
    }
}
