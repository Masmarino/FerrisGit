use std::sync::Arc;

use ferrisgit_domain::branch::BranchReaderPort;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{Job, JobStatus, JobStorePort, NewJob, jobs_to_run_again};
use ferrisgit_domain::merge_request::{MergeRequestStatus, MergeRequestStorePort};
use ferrisgit_domain::pipeline::{MergeRequestPipeline, Pipeline, PipelineRef, PipelineStorePort};
use ferrisgit_domain::repository::Repository;
use uuid::Uuid;

use crate::use_cases::create_pipeline::{CreatePipelineUseCase, PlannedJob};
use crate::use_cases::protected_branches::ProtectedBranches;
use crate::use_cases::source_branch_tip::source_branch_tip;

/// Runs a finished pipeline again, whole or from one of its failed jobs. That makes a new pipeline on the same commit: a
/// finished one never changes, so its result and logs stay, and a runner still busy with it can't disturb the new one.
///
/// The jobs are copied rather than read from the pipeline file again. The commit is the same, and so is what the `rules`
/// kept, which depended on where the branch was before the push.
pub struct RerunPipelineUseCase {
    pipelines: Arc<dyn PipelineStorePort>,
    jobs: Arc<dyn JobStorePort>,
    merge_requests: Arc<dyn MergeRequestStorePort>,
    branch_reader: Arc<dyn BranchReaderPort>,
    protected_branches: Arc<ProtectedBranches>,
    create_pipeline: CreatePipelineUseCase,
}

impl RerunPipelineUseCase {
    pub fn new(
        pipelines: Arc<dyn PipelineStorePort>,
        jobs: Arc<dyn JobStorePort>,
        merge_requests: Arc<dyn MergeRequestStorePort>,
        branch_reader: Arc<dyn BranchReaderPort>,
        protected_branches: Arc<ProtectedBranches>,
        create_pipeline: CreatePipelineUseCase,
    ) -> Self {
        Self {
            pipelines,
            jobs,
            merge_requests,
            branch_reader,
            protected_branches,
            create_pipeline,
        }
    }

    /// The caller has checked that `triggered_by` is at least a Contributor. With `failed_job`, only that job runs, then those that were waiting on it; the others keep their result.
    pub async fn execute(
        &self,
        original: &Pipeline,
        repo: &Repository,
        failed_job: Option<Uuid>,
        triggered_by: Uuid,
    ) -> Result<Pipeline, DomainError> {
        if let Some(PipelineRef::Branch(branch)) = &original.git_ref
            && !self
                .protected_branches
                .may_start_pipeline(repo, branch, triggered_by)
                .await?
        {
            return Err(DomainError::Forbidden(format!(
                "branch '{branch}' is protected: only a Maintainer can run its pipelines again"
            )));
        }
        if original.status.is_active() {
            return Err(DomainError::Validation(
                "the pipeline has not finished".to_string(),
            ));
        }
        let jobs = self.jobs.list_for_pipeline(original.id).await?;
        if jobs.is_empty() {
            return Err(DomainError::Validation(
                "the pipeline has no job to run again".to_string(),
            ));
        }
        if let Some(run) = &original.merge_request {
            self.check_merge_request(run, original, repo).await?;
        }

        // A manual job waits again to be started, unless it is the failed one someone runs again now.
        let planned = match failed_job {
            None => jobs.into_iter().map(|job| run(job, None)).collect(),
            Some(id) => {
                let job = jobs
                    .iter()
                    .find(|job| job.id == id)
                    .ok_or_else(|| DomainError::NotFound("job".to_string()))?;
                if job.status != JobStatus::Failed {
                    return Err(DomainError::Validation(
                        "only a failed job can be run again on its own".to_string(),
                    ));
                }
                let again = jobs_to_run_again(&jobs, id);
                jobs.into_iter()
                    .map(|job| {
                        if job.id == id {
                            run(job, Some(triggered_by))
                        } else if again.contains(&job.id) || !job.status.is_terminal() {
                            // What never got to run, a manual job left waiting among them, is planned anew.
                            run(job, None)
                        } else {
                            PlannedJob::Keep(job.id)
                        }
                    })
                    .collect()
            }
        };
        self.create_pipeline
            .run_again(original, planned, triggered_by)
            .await
    }

    /// The newest pipeline of a merge request, for each workflow, is the one it shows and is judged on, so an older commit
    /// must not get it.
    async fn check_merge_request(
        &self,
        run: &MergeRequestPipeline,
        pipeline: &Pipeline,
        repo: &Repository,
    ) -> Result<(), DomainError> {
        let mr = self
            .merge_requests
            .find_by_id(run.merge_request_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("merge request".to_string()))?;
        if mr.status != MergeRequestStatus::Open {
            return Err(DomainError::Validation(
                "merge request is not open".to_string(),
            ));
        }
        let tip = source_branch_tip(
            self.branch_reader.as_ref(),
            &repo.disk_path,
            &mr.source_branch,
        )
        .await?;
        if tip != run.source_sha {
            return Err(DomainError::Validation(
                "the source branch has moved since this pipeline".to_string(),
            ));
        }
        let running = self
            .pipelines
            .list_for_merge_request(mr.id)
            .await?
            .iter()
            .any(|other| other.status.is_active() && other.workflow.key == pipeline.workflow.key);
        if running {
            return Err(DomainError::Conflict(
                "the merge request already has a pipeline running".to_string(),
            ));
        }
        Ok(())
    }
}

/// `started_by` starts a manual job right away, for that person.
fn run(job: Job, started_by: Option<Uuid>) -> PlannedJob {
    PlannedJob::Run(Box::new(NewJob {
        pipeline_id: Uuid::nil(),
        stage: job.stage,
        name: job.name,
        image: job.image,
        script: job.script,
        variables: job.variables,
        needs: job.needs,
        tags: job.tags,
        cache: job.cache,
        artifacts: job.artifacts,
        manual: job.manual,
        started_by: started_by.filter(|_| job.manual),
        secrets: job.secrets,
    }))
}
