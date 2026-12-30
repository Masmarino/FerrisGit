use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use rand::Rng;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::group::GroupStorePort;
use ferrisgit_domain::group_membership::GroupMembershipPort;
use ferrisgit_domain::job::{Job, JobStorePort, started_by_before};
use ferrisgit_domain::job_containers::{DockerInJobsPort, JobCloneTokenPort};
use ferrisgit_domain::job_reports::{JOB_TOKEN_PREFIX, JobTokenPort};
use ferrisgit_domain::merge_request::MergeRequestStorePort;
use ferrisgit_domain::pipeline::{Pipeline, PipelineRef, PipelineStorePort};
use ferrisgit_domain::protected_branch::{ProtectedBranchStorePort, is_protected};
use ferrisgit_domain::repository::{Repository, RepositoryStorePort};
use ferrisgit_domain::repository_authz::effective_repository_role;
use ferrisgit_domain::repository_collaborator::{
    CollaboratorRole, RepositoryCollaboratorStorePort,
};
use ferrisgit_domain::settings::RepositorySettingsStorePort;
use ferrisgit_domain::user::UserRepositoryPort;
use uuid::Uuid;

use crate::token_hash::hash_token;
use crate::use_cases::predefined_variables::{JobContext, predefined_variables};

/// What a job needs from the server to run, on either engine: the commit to clone and where from, the repository's CI
/// variables, the values to hide in its logs, and whether it gets a Docker daemon.
#[derive(Debug, Clone, PartialEq)]
pub struct JobEnvironment {
    pub repository_id: Uuid,
    /// The repository as a clone URL names it: `owner/name`, or `group/subgroup/name`.
    pub repository_path: String,
    pub commit_sha: String,
    /// The repository's CI variables this job may have, then the predefined ones, which win over a variable of the same
    /// name.
    pub ci_variables: BTreeMap<String, String>,
    /// The values of every masked CI variable of the repository, those kept from this job included: a branch can stop
    /// being protected while its job runs, and the log must still hide what the job was given.
    pub masked_values: Vec<String>,
    pub docker: bool,
    /// Whether it receives the protected CI variables: nothing an ordinary job writes may then reach it.
    pub protected: bool,
}

/// `owner/name` for a personal repository, the group's path then the name for a group's.
pub async fn repository_path(
    users: &dyn UserRepositoryPort,
    groups: &dyn GroupStorePort,
    repository: &Repository,
) -> Result<String, DomainError> {
    let mut segments: Vec<String> = match repository.group_id {
        Some(group_id) => groups
            .ancestor_chain(group_id)
            .await?
            .into_iter()
            .map(|group| group.name)
            .collect(),
        None => vec![
            users
                .find_by_id(repository.owner_id)
                .await?
                .ok_or_else(|| DomainError::NotFound("user".to_string()))?
                .username,
        ],
    };
    segments.push(repository.name.clone());
    Ok(segments.join("/"))
}

/// What an engine asks the server about a job it is about to run.
#[async_trait]
pub trait JobEnvironmentSource: Send + Sync {
    async fn environment(&self, job: &Job) -> Result<JobEnvironment, DomainError>;
    /// A new token to clone the job's repository with, replacing any earlier one. Only its hash is kept; it reads that
    /// repository only, until the job finishes.
    async fn issue_clone_token(&self, job_id: Uuid) -> Result<String, DomainError>;
    /// A new `CI_JOB_TOKEN` for the job's script, replacing any earlier one. Only its hash is kept; it attaches reports
    /// to that job only, until the job finishes.
    async fn issue_job_token(&self, job_id: Uuid) -> Result<String, DomainError>;
}

pub struct JobEnvironments {
    pipelines: Arc<dyn PipelineStorePort>,
    jobs: Arc<dyn JobStorePort>,
    repositories: Arc<dyn RepositoryStorePort>,
    users: Arc<dyn UserRepositoryPort>,
    groups: Arc<dyn GroupStorePort>,
    repository_settings: Arc<dyn RepositorySettingsStorePort>,
    docker: Arc<dyn DockerInJobsPort>,
    clone_tokens: Arc<dyn JobCloneTokenPort>,
    job_tokens: Arc<dyn JobTokenPort>,
    merge_requests: Arc<dyn MergeRequestStorePort>,
    protected_branches: Arc<dyn ProtectedBranchStorePort>,
    collaborators: Arc<dyn RepositoryCollaboratorStorePort>,
    group_membership: Arc<dyn GroupMembershipPort>,
    public_url: String,
}

impl JobEnvironments {
    #[expect(clippy::too_many_arguments)]
    pub fn new(
        pipelines: Arc<dyn PipelineStorePort>,
        jobs: Arc<dyn JobStorePort>,
        repositories: Arc<dyn RepositoryStorePort>,
        users: Arc<dyn UserRepositoryPort>,
        groups: Arc<dyn GroupStorePort>,
        repository_settings: Arc<dyn RepositorySettingsStorePort>,
        docker: Arc<dyn DockerInJobsPort>,
        clone_tokens: Arc<dyn JobCloneTokenPort>,
        job_tokens: Arc<dyn JobTokenPort>,
        merge_requests: Arc<dyn MergeRequestStorePort>,
        protected_branches: Arc<dyn ProtectedBranchStorePort>,
        collaborators: Arc<dyn RepositoryCollaboratorStorePort>,
        group_membership: Arc<dyn GroupMembershipPort>,
        public_url: String,
    ) -> Self {
        Self {
            pipelines,
            jobs,
            repositories,
            users,
            groups,
            repository_settings,
            docker,
            clone_tokens,
            job_tokens,
            merge_requests,
            protected_branches,
            collaborators,
            group_membership,
            public_url,
        }
    }

    /// Whether the jobs of `pipeline` receive the protected CI variables. They run the pipeline file of their own commit,
    /// so it takes a commit that whoever can merely push couldn't have chosen: one on a protected branch, or under a tag
    /// made by a Maintainer, who can change the variables anyway. A merge request pipeline never does, even towards a
    /// protected branch: nobody has reviewed what it runs yet.
    /// On a tag, everyone who started something the job runs on has to be one: the pipeline, the job, or a manual job
    /// before it. A Contributor starting a deployment on a Maintainer's tag doesn't get the protected variables.
    /// Both have to hold when the pipeline starts, which it records, and still when the job does.
    async fn receives_protected_variables(
        &self,
        job: &Job,
        pipeline: &Pipeline,
        repository: &Repository,
    ) -> Result<bool, DomainError> {
        if !self.pipelines.is_trusted(pipeline.id).await? {
            return Ok(false);
        }
        match &pipeline.git_ref {
            Some(PipelineRef::Branch(branch)) => {
                let protections = self
                    .protected_branches
                    .list_for_repository(repository.id)
                    .await?;
                Ok(is_protected(&protections, branch))
            }
            Some(PipelineRef::Tag(_)) => {
                let jobs = self.jobs.list_for_pipeline(pipeline.id).await?;
                let mut people = started_by_before(&jobs, job.id);
                people.push(pipeline.triggered_by);
                people.sort();
                people.dedup();
                for user_id in people {
                    let role = effective_repository_role(
                        self.collaborators.as_ref(),
                        self.groups.as_ref(),
                        self.group_membership.as_ref(),
                        repository,
                        user_id,
                    )
                    .await?;
                    if role < Some(CollaboratorRole::Maintainer) {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

#[async_trait]
impl JobEnvironmentSource for JobEnvironments {
    async fn issue_clone_token(&self, job_id: Uuid) -> Result<String, DomainError> {
        let mut bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        let token = format!("fgj_{}", hex::encode(bytes));
        self.clone_tokens.issue(job_id, &hash_token(&token)).await?;
        Ok(token)
    }

    async fn issue_job_token(&self, job_id: Uuid) -> Result<String, DomainError> {
        let mut bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        let token = format!("{JOB_TOKEN_PREFIX}{}", hex::encode(bytes));
        self.job_tokens.issue(job_id, &hash_token(&token)).await?;
        Ok(token)
    }

    async fn environment(&self, job: &Job) -> Result<JobEnvironment, DomainError> {
        let pipeline = self
            .pipelines
            .find_by_id(job.pipeline_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("pipeline".to_string()))?;
        let repository = self
            .repositories
            .find_by_id(pipeline.repository_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("repository".to_string()))?;
        let repository_path =
            repository_path(self.users.as_ref(), self.groups.as_ref(), &repository).await?;
        let protected = self
            .receives_protected_variables(job, &pipeline, &repository)
            .await?;
        let merge_request = match &pipeline.merge_request {
            Some(run) => self.merge_requests.find_by_id(run.merge_request_id).await?,
            None => None,
        };

        let mut values = self
            .repository_settings
            .resolve_ci_variables_plaintext(repository.id)
            .await?;
        let mut ci_variables = BTreeMap::new();
        let mut masked_values = self
            .repository_settings
            .former_masked_values(repository.id)
            .await?;
        let repository_variables = self
            .repository_settings
            .list_ci_variables(repository.id)
            .await?;
        // A variable set when starting the pipeline never stands in for a protected or masked one, even one this job
        // doesn't receive, nor one that became protected or masked since.
        let mut run_variables = self.pipelines.variables(pipeline.id).await?;
        run_variables.retain(|key, _| {
            !repository_variables
                .iter()
                .any(|variable| &variable.key == key && (variable.protected || variable.masked))
        });
        // Only what the list describes is given: a variable whose protection isn't known isn't.
        for variable in repository_variables {
            let Some(value) = values.remove(&variable.key) else {
                continue;
            };
            if variable.masked {
                masked_values.push(value.clone());
            }
            if protected || !variable.protected {
                ci_variables.insert(variable.key, value);
            }
        }
        // A job another workflow brought gets only the secrets its call names, and its inputs in its own variables in
        // place of what the pipeline was started with. Masking still covers every masked value.
        match &job.secrets {
            Some(secrets) => ci_variables.retain(|key, _| secrets.contains(key)),
            None => ci_variables.extend(run_variables),
        }
        ci_variables.extend(predefined_variables(&JobContext {
            job,
            pipeline: &pipeline,
            repository: &repository,
            repository_path: &repository_path,
            merge_request: merge_request.as_ref(),
            protected,
            public_url: &self.public_url,
        }));
        let lines: Vec<String> = masked_values
            .iter()
            .flat_map(|value| lines_to_mask(value))
            .collect();
        masked_values.extend(lines);
        Ok(JobEnvironment {
            repository_id: repository.id,
            repository_path,
            commit_sha: pipeline.commit_sha,
            ci_variables,
            masked_values,
            docker: self.docker.is_enabled().await?,
            protected,
        })
    }
}

/// A shorter line of a masked value, a lone brace for example, would hide half of a log.
const MIN_MASKED_LINE: usize = 8;

/// The lines of a value that has several, as a key does: a log is written line by line, so it rarely shows up whole.
fn lines_to_mask(value: &str) -> Vec<String> {
    if !value.contains('\n') {
        return vec![];
    }
    let lines = value.lines().map(str::trim);
    lines
        .filter(|line| line.len() >= MIN_MASKED_LINE)
        .map(str::to_string)
        .collect()
}

/// Every masked value in `text` replaced with `***`. Values that overlap or touch are hidden together: replaced one after
/// the other, the first would leave the end of the second readable. The runner has the same function (`redact_secrets`).
pub fn mask_values(text: &str, masked_values: &[String]) -> String {
    // One mark for each byte to hide, so that what this takes doesn't depend on how many times the values overlap.
    let mut hidden = vec![false; text.len()];
    for value in masked_values {
        if !value.is_empty() && text.contains(value.as_str()) {
            mark_occurrences(text.as_bytes(), value.as_bytes(), &mut hidden);
        }
    }
    let mut masked = String::with_capacity(text.len());
    let mut start = 0;
    while start < text.len() {
        let hide = hidden[start];
        let length = hidden[start..].iter().take_while(|h| **h == hide).count();
        masked.push_str(if hide {
            "***"
        } else {
            &text[start..start + length]
        });
        start += length;
    }
    masked
}

/// Marks every occurrence of `value` in `text`, those that overlap too, going through the text once (Knuth-Morris-Pratt).
fn mark_occurrences(text: &[u8], value: &[u8], marks: &mut [bool]) {
    // For each start of `value`, the longest shorter one it ends with.
    let mut fallback = vec![0; value.len()];
    let mut matched = 0;
    for at in 1..value.len() {
        while matched > 0 && value[at] != value[matched] {
            matched = fallback[matched - 1];
        }
        matched += usize::from(value[at] == value[matched]);
        fallback[at] = matched;
    }
    let mut matched = 0;
    let mut marked = 0;
    for (at, byte) in text.iter().enumerate() {
        while matched > 0 && (matched == value.len() || *byte != value[matched]) {
            matched = fallback[matched - 1];
        }
        matched += usize::from(*byte == value[matched]);
        if matched == value.len() {
            let end = at + 1;
            marks[marked.max(end - value.len())..end].fill(true);
            marked = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeGroups, FakeUsers};
    use crate::use_cases::fixtures::{group, repository, user};

    #[tokio::test]
    async fn a_personal_repository_is_under_its_owner_and_a_group_one_under_the_groups_path() {
        let alice = user("alice");
        let acme = group(None, "acme");
        let team = group(Some(acme.id), "team");
        let users = FakeUsers::new(vec![alice.clone()]);
        let groups = FakeGroups::new(vec![acme, team.clone()]);

        let personal = Repository {
            name: "hello".to_string(),
            ..repository(alice.id)
        };
        let shared = Repository {
            name: "widget".to_string(),
            group_id: Some(team.id),
            ..repository(alice.id)
        };

        assert_eq!(
            repository_path(&users, &groups, &personal).await.unwrap(),
            "alice/hello"
        );
        assert_eq!(
            repository_path(&users, &groups, &shared).await.unwrap(),
            "acme/team/widget"
        );
    }

    #[test]
    fn a_value_of_several_lines_is_masked_line_by_line_too() {
        let key = "-----BEGIN KEY-----\n  c2VjcmV0c2VjcmV0\r\n}\n";
        assert_eq!(
            lines_to_mask(key),
            ["-----BEGIN KEY-----", "c2VjcmV0c2VjcmV0"]
        );
        assert!(lines_to_mask("only one line").is_empty());
    }

    #[test]
    fn masking_hides_every_value_whole_even_when_one_holds_another() {
        let masked = vec!["abc".to_string(), "abcdef".to_string(), String::new()];

        assert_eq!(
            mask_values("token=abcdef, short=abc, none", &masked),
            "token=***, short=***, none"
        );
    }

    #[test]
    fn masked_values_that_overlap_are_hidden_together() {
        let values = |values: &[&str]| values.iter().map(|v| v.to_string()).collect::<Vec<_>>();
        assert_eq!(
            mask_values("x abcdef y", &values(&["abcd", "cdef"])),
            "x *** y"
        );
        assert_eq!(mask_values("ababa-é", &values(&["aba", "é"])), "***-***");
    }

    #[test]
    fn many_overlapping_values_in_a_long_log_are_hidden_quickly() {
        let log = "a".repeat(200_000);
        let values: Vec<String> = (1..100).map(|length| "a".repeat(length)).collect();

        assert_eq!(mask_values(&log, &values), "***");
        assert_eq!(
            mask_values("abab é abcab", &["ab".into(), "é".into()]),
            "*** *** ***c***"
        );
    }
}
