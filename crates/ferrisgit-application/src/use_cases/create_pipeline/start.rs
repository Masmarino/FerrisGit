//! From a list of jobs to a pipeline that runs, the first time, again, or when a manual job is started.

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{JobStatus, NewJob};
use ferrisgit_domain::pipeline::{NewPipeline, Pipeline, PipelineRef, PipelineStatus};
use ferrisgit_domain::pipeline_events::{JobEvent, PipelineEvent};
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use uuid::Uuid;

use super::{CreatePipelineUseCase, MAX_ACTIVE_PIPELINES, too_many_active_pipelines};
use crate::use_cases::report_job_result::{ReportJobResultUseCase, notify_pipeline_failure};

/// A job of a pipeline about to be created.
pub(crate) enum PlannedJob {
    /// To run. Its `pipeline_id` isn't known yet and is filled in with the pipeline's.
    Run(Box<NewJob>),
    /// The finished job of another pipeline, taken over with its result.
    Keep(Uuid),
}

impl CreatePipelineUseCase {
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
        if self.pipelines.count_active(original.repository_id).await? >= MAX_ACTIVE_PIPELINES {
            return Err(DomainError::Conflict(too_many_active_pipelines()));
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

    /// Whether only a Maintainer could have chosen what the pipeline runs, decided once, when it starts: protecting its
    /// branch later must not hand the protected variables to a commit that anyone could push. One that runs again is
    /// trusted only if the first was.
    async fn is_trustworthy(&self, pipeline: &NewPipeline) -> Result<bool, DomainError> {
        if let Some(original) = pipeline.rerun_of
            && !self.pipelines.is_trusted(original).await?
        {
            return Ok(false);
        }
        match &pipeline.git_ref {
            Some(PipelineRef::Branch(branch)) => {
                self.protected_branches
                    .is_protected(pipeline.repository_id, branch)
                    .await
            }
            Some(PipelineRef::Tag(_)) => {
                let Some(repository) = self.repositories.find_by_id(pipeline.repository_id).await?
                else {
                    return Ok(false);
                };
                let role = self
                    .protected_branches
                    .role(&repository, pipeline.triggered_by)
                    .await?;
                Ok(role >= Some(CollaboratorRole::Maintainer))
            }
            None => Ok(false),
        }
    }

    /// Creates the pipeline and its jobs, which come in stage order, and starts those that wait on nothing.
    pub(super) async fn start(
        &self,
        new_pipeline: NewPipeline,
        jobs: Vec<PlannedJob>,
    ) -> Result<Pipeline, DomainError> {
        let trusted = self.is_trustworthy(&new_pipeline).await?;
        let pipeline = self.pipelines.create(new_pipeline).await?;
        if trusted {
            self.pipelines.trust(pipeline.id).await?;
        }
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
            // Each may take a while to hand over, long enough for someone to cancel the pipeline.
            let current = self.pipelines.find_by_id(pipeline.id).await?;
            if current.is_some_and(|p| p.status == PipelineStatus::Canceled) {
                break;
            }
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
}
