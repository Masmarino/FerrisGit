use std::collections::BTreeMap;
use std::sync::Arc;

use ferrisgit_domain::branch::BranchReaderPort;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::pipeline::{Pipeline, PipelineRef};
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::settings::{RepositorySettingsStorePort, is_env_name};
use ferrisgit_domain::tag::TagReaderPort;
use uuid::Uuid;

use crate::use_cases::create_pipeline::{CreatePipelineUseCase, PipelineTrigger};
use crate::use_cases::protected_branches::ProtectedBranches;
use crate::use_cases::source_branch_tip::source_branch_tip;

/// The most variables a pipeline can be started with.
pub const MAX_RUN_VARIABLES: usize = 50;
/// The longest value of one of them, in bytes.
pub const MAX_RUN_VARIABLE_VALUE: usize = 10_000;

/// Starts a pipeline by hand on the tip of a branch, or on a tag, with variables for its jobs. Its jobs are the ones the
/// `rules` keep for that branch or tag, as after a push, except that `changes` is always met: nothing was pushed.
pub struct RunPipelineUseCase {
    branch_reader: Arc<dyn BranchReaderPort>,
    tags: Arc<dyn TagReaderPort>,
    repository_settings: Arc<dyn RepositorySettingsStorePort>,
    protected_branches: Arc<ProtectedBranches>,
    create_pipeline: CreatePipelineUseCase,
}

impl RunPipelineUseCase {
    pub fn new(
        branch_reader: Arc<dyn BranchReaderPort>,
        tags: Arc<dyn TagReaderPort>,
        repository_settings: Arc<dyn RepositorySettingsStorePort>,
        protected_branches: Arc<ProtectedBranches>,
        create_pipeline: CreatePipelineUseCase,
    ) -> Self {
        Self {
            branch_reader,
            tags,
            repository_settings,
            protected_branches,
            create_pipeline,
        }
    }

    /// The caller has checked that `user_id` is at least a Contributor. A protected branch is for whoever may start its
    /// pipelines; on a tag, the protected variables only go to a Maintainer, as for one they push.
    pub async fn execute(
        &self,
        repo: &Repository,
        git_ref: PipelineRef,
        variables: BTreeMap<String, String>,
        user_id: Uuid,
    ) -> Result<Pipeline, DomainError> {
        if let PipelineRef::Branch(branch) = &git_ref
            && !self
                .protected_branches
                .may_start_pipeline(repo, branch, user_id)
                .await?
        {
            return Err(DomainError::Forbidden(format!(
                "branch '{branch}' is protected: only a Maintainer can start its pipelines"
            )));
        }
        self.check_variables(repo, &variables).await?;

        let (commit_sha, trigger) = match git_ref {
            PipelineRef::Branch(name) => {
                let tip = source_branch_tip(self.branch_reader.as_ref(), &repo.disk_path, &name)
                    .await
                    .map_err(|_| DomainError::NotFound(format!("branch '{name}'")))?;
                let trigger = PipelineTrigger::Branch {
                    name,
                    previous_sha: None,
                };
                (tip, trigger)
            }
            PipelineRef::Tag(name) => {
                let tag = self
                    .tags
                    .list_tags(&repo.disk_path)
                    .await?
                    .into_iter()
                    .find(|tag| tag.name == name)
                    .ok_or_else(|| DomainError::NotFound(format!("tag '{name}'")))?;
                (tag.target_sha, PipelineTrigger::Tag { name })
            }
        };
        self.create_pipeline
            .run_by_hand(
                repo.id,
                &repo.disk_path,
                &commit_sha,
                user_id,
                trigger,
                variables,
            )
            .await
    }

    /// What the jobs receive must not pass for what the repository or FerrisGit set: a protected or masked variable is
    /// a secret its Maintainers chose, and a predefined one says what the job runs for.
    async fn check_variables(
        &self,
        repo: &Repository,
        variables: &BTreeMap<String, String>,
    ) -> Result<(), DomainError> {
        if variables.len() > MAX_RUN_VARIABLES {
            return Err(DomainError::Validation(format!(
                "a pipeline can be started with at most {MAX_RUN_VARIABLES} variables"
            )));
        }
        let secrets: Vec<String> = self
            .repository_settings
            .list_ci_variables(repo.id)
            .await?
            .into_iter()
            .filter(|variable| variable.protected || variable.masked)
            .map(|variable| variable.key)
            .collect();
        for (key, value) in variables {
            if !is_env_name(key) {
                return Err(DomainError::Validation(format!(
                    "'{key}': a variable name is letters, digits and _, not starting with a digit"
                )));
            }
            if is_predefined(key) {
                return Err(DomainError::Validation(format!(
                    "'{key}': names starting with CI_ or FERRISGIT_ are set by FerrisGit"
                )));
            }
            if secrets.contains(key) {
                return Err(DomainError::Validation(format!(
                    "'{key}' is a protected or masked variable of the repository and can't be set when starting a pipeline"
                )));
            }
            if value.len() > MAX_RUN_VARIABLE_VALUE {
                return Err(DomainError::Validation(format!(
                    "'{key}': a value is at most {MAX_RUN_VARIABLE_VALUE} bytes"
                )));
            }
        }
        Ok(())
    }
}

fn is_predefined(key: &str) -> bool {
    key == "CI" || key.starts_with("CI_") || key.starts_with("FERRISGIT_")
}
