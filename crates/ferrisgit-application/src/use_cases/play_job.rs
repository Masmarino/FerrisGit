use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{Job, JobStatus, JobStorePort};
use ferrisgit_domain::pipeline::{Pipeline, PipelineRef, PipelineStatus, PipelineStorePort};
use ferrisgit_domain::pipeline_events::{JobEvent, PipelineEvent, PipelineEventPublisherPort};
use ferrisgit_domain::repository::Repository;
use uuid::Uuid;

use crate::use_cases::create_pipeline::CreatePipelineUseCase;
use crate::use_cases::protected_branches::ProtectedBranches;

/// Starts a manual job. It then runs like any other once what it waits on has succeeded, and a pipeline that had
/// finished without it runs again until it is done.
pub struct PlayJobUseCase {
    pipelines: Arc<dyn PipelineStorePort>,
    jobs: Arc<dyn JobStorePort>,
    events: Arc<dyn PipelineEventPublisherPort>,
    protected_branches: Arc<ProtectedBranches>,
    create_pipeline: CreatePipelineUseCase,
}

impl PlayJobUseCase {
    pub fn new(
        pipelines: Arc<dyn PipelineStorePort>,
        jobs: Arc<dyn JobStorePort>,
        events: Arc<dyn PipelineEventPublisherPort>,
        protected_branches: Arc<ProtectedBranches>,
        create_pipeline: CreatePipelineUseCase,
    ) -> Self {
        Self {
            pipelines,
            jobs,
            events,
            protected_branches,
            create_pipeline,
        }
    }

    /// The caller has checked that `user_id` is at least a Contributor. On a protected branch, starting a job is for
    /// whoever may start its pipelines, since the job gets the protected variables.
    pub async fn execute(
        &self,
        pipeline: &Pipeline,
        repo: &Repository,
        job_id: Uuid,
        user_id: Uuid,
    ) -> Result<Job, DomainError> {
        if let Some(PipelineRef::Branch(branch)) = &pipeline.git_ref
            && !self
                .protected_branches
                .may_start_pipeline(repo, branch, user_id)
                .await?
        {
            return Err(DomainError::Forbidden(format!(
                "branch '{branch}' is protected: only a Maintainer can start its jobs"
            )));
        }
        let job = self
            .jobs
            .find_by_id(job_id)
            .await?
            .filter(|job| job.pipeline_id == pipeline.id)
            .ok_or_else(|| DomainError::NotFound("job".to_string()))?;
        if !job.manual {
            return Err(DomainError::Validation(
                "only a manual job can be started by hand".to_string(),
            ));
        }
        if !self.jobs.start_manual(job.id, user_id).await? {
            return Err(DomainError::Conflict(
                "the job isn't waiting to be started".to_string(),
            ));
        }
        self.events
            .publish_job_event(
                job.id,
                JobEvent::StatusChanged {
                    status: JobStatus::Pending,
                },
            )
            .await
            .ok();
        if self.pipelines.reopen(pipeline.id).await? {
            self.events
                .publish_pipeline_event(
                    pipeline.id,
                    PipelineEvent::StatusChanged {
                        status: PipelineStatus::Running,
                    },
                )
                .await
                .ok();
        }
        let pipeline = self
            .pipelines
            .find_by_id(pipeline.id)
            .await?
            .ok_or_else(|| DomainError::NotFound("pipeline".to_string()))?;
        self.create_pipeline.release(pipeline).await?;
        self.jobs
            .find_by_id(job.id)
            .await?
            .ok_or_else(|| DomainError::NotFound("job".to_string()))
    }
}
