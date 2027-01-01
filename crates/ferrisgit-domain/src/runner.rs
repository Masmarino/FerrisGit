use async_trait::async_trait;
use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

use crate::error::DomainError;
use crate::job::{Job, JobStatus};
use crate::settings::ExecutionEngine;

/// The longest name of a runner, in characters.
pub const MAX_RUNNER_NAME_CHARS: usize = 100;
/// The most tags of a runner, and the longest of them, in characters.
pub const MAX_RUNNER_TAGS: usize = 50;
pub const MAX_RUNNER_TAG_CHARS: usize = 100;
/// The most runners a group, a repository or a user can have. The instance has no limit.
pub const MAX_RUNNERS_PER_SCOPE: usize = 50;

/// Whose jobs a runner takes, and so which repositories its token clones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "id")]
pub enum RunnerScope {
    /// Every repository, except those that only want their own runners.
    Instance,
    /// The repositories of the group and of its subgroups.
    Group(Uuid),
    Repository(Uuid),
    /// The user's personal repositories, not those of their groups.
    User(Uuid),
}

impl RunnerScope {
    pub fn kind(self) -> &'static str {
        match self {
            RunnerScope::Instance => "instance",
            RunnerScope::Group(_) => "group",
            RunnerScope::Repository(_) => "repository",
            RunnerScope::User(_) => "user",
        }
    }
}

/// Where a runner runs its jobs. The runner's own configuration says so, never a pipeline file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RunnerExecutor {
    /// Each job in a container of its own.
    Docker,
    /// Directly on the runner's machine, with nothing between them.
    Host,
}

impl RunnerExecutor {
    /// Whether such a runner may take a job. One that asks for an image never lands on a machine, and a machine only takes
    /// the jobs that ask for it by its tags.
    pub fn takes(self, image: Option<&str>, tags: &[String]) -> bool {
        match self {
            RunnerExecutor::Docker => image.is_some(),
            RunnerExecutor::Host => image.is_none() && !tags.is_empty(),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RunnerExecutor::Docker => "docker",
            RunnerExecutor::Host => "host",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "docker" => Ok(RunnerExecutor::Docker),
            "host" => Ok(RunnerExecutor::Host),
            other => Err(DomainError::Validation(format!(
                "unknown runner executor: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Runner {
    pub id: Uuid,
    pub name: String,
    pub token_hash: String,
    pub tags: Vec<String>,
    pub scope: RunnerScope,
    /// What it said it is the last time it asked for a job. `None` until it does.
    pub executor: Option<RunnerExecutor>,
    pub last_heartbeat_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

pub struct NewRunner {
    pub name: String,
    pub token_hash: String,
    pub tags: Vec<String>,
    pub scope: RunnerScope,
}

/// What to change of a runner. `None` leaves it as it is.
#[derive(Debug, Default)]
pub struct RunnerChanges {
    pub name: Option<String>,
    pub tags: Option<Vec<String>>,
}

/// What decides which runners serve a repository. The one place that says so, for the jobs as for the clones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerAudience {
    pub repository_id: Uuid,
    /// The owner of a personal repository. `None` in a group, where whoever created it has no say.
    pub owner_id: Option<Uuid>,
    /// The repository's group, then that group's parent, and so on.
    pub group_ids: Vec<Uuid>,
    /// Refuses the instance's runners.
    pub own_runners_only: bool,
}

impl RunnerAudience {
    /// How far a runner of `scope` is from the repository: its own runners first, then those of its groups from the
    /// nearest, then its owner's, the instance's last. `None` when the runner doesn't serve it at all.
    pub fn distance(&self, scope: RunnerScope) -> Option<usize> {
        match scope {
            RunnerScope::Repository(id) => (id == self.repository_id).then_some(0),
            RunnerScope::Group(id) => self.group_ids.iter().position(|g| *g == id).map(|p| p + 1),
            RunnerScope::User(id) => (self.owner_id == Some(id)).then_some(1),
            RunnerScope::Instance => (!self.own_runners_only).then_some(usize::MAX),
        }
    }

    pub fn is_served_by(&self, scope: RunnerScope) -> bool {
        self.distance(scope).is_some()
    }
}

/// The pending jobs that wait for a runner nobody has registered: in a pipeline created with `engine`, for the repository
/// of `audience`, none of `runners` both serves it and has all their tags, or those that do run jobs elsewhere than
/// they need (see `RunnerExecutor::takes`). Runners that are switched off count: the job starts once they are back. So do
/// those that never called.
pub fn jobs_without_runner(
    engine: ExecutionEngine,
    jobs: &[Job],
    audience: &RunnerAudience,
    runners: &[Runner],
) -> HashSet<Uuid> {
    let serving: Vec<&Runner> = runners
        .iter()
        .filter(|runner| audience.is_served_by(runner.scope))
        .collect();
    jobs.iter()
        .filter(|job| job.status == JobStatus::Pending && engine.gives_to_runners(&job.tags))
        .filter(|job| {
            !serving.iter().any(|runner| {
                job.tags.iter().all(|tag| runner.tags.contains(tag))
                    && runner
                        .executor
                        .is_none_or(|executor| executor.takes(job.image.as_deref(), &job.tags))
            })
        })
        .map(|job| job.id)
        .collect()
}

/// The name as it is stored, without the spaces around it.
pub fn check_runner_name(name: &str) -> Result<String, DomainError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(DomainError::Validation("a runner needs a name".to_string()));
    }
    if name.chars().count() > MAX_RUNNER_NAME_CHARS {
        return Err(DomainError::Validation(format!(
            "a runner's name is at most {MAX_RUNNER_NAME_CHARS} characters"
        )));
    }
    Ok(name.to_string())
}

/// The tags as they are stored: without the spaces around them, each one once.
pub fn check_runner_tags(tags: Vec<String>) -> Result<Vec<String>, DomainError> {
    let mut checked: Vec<String> = Vec::with_capacity(tags.len().min(MAX_RUNNER_TAGS));
    for tag in tags {
        let tag = tag.trim();
        if tag.is_empty() || tag.chars().count() > MAX_RUNNER_TAG_CHARS {
            return Err(DomainError::Validation(format!(
                "a runner's tag has 1 to {MAX_RUNNER_TAG_CHARS} characters"
            )));
        }
        if !checked.iter().any(|kept| kept == tag) {
            checked.push(tag.to_string());
        }
        if checked.len() > MAX_RUNNER_TAGS {
            return Err(DomainError::Validation(format!(
                "a runner has at most {MAX_RUNNER_TAGS} tags"
            )));
        }
    }
    Ok(checked)
}

#[async_trait]
pub trait RunnerRepositoryPort: Send + Sync {
    async fn create(&self, new_runner: NewRunner) -> Result<Runner, DomainError>;
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Runner>, DomainError>;
    async fn find_by_token_hash(&self, token_hash: &str) -> Result<Option<Runner>, DomainError>;
    /// Every runner, whatever its scope, the newest first.
    async fn list(&self) -> Result<Vec<Runner>, DomainError>;
    /// The runners of exactly this scope, the newest first.
    async fn list_in(&self, scope: RunnerScope) -> Result<Vec<Runner>, DomainError>;
    /// `None` for a missing runner.
    async fn update(
        &self,
        id: Uuid,
        changes: &RunnerChanges,
    ) -> Result<Option<Runner>, DomainError>;
    async fn touch_heartbeat(&self, id: Uuid) -> Result<(), DomainError>;
    async fn set_executor(&self, id: Uuid, executor: RunnerExecutor) -> Result<(), DomainError>;
    /// Revokes a runner for good: its token stops working. Deleting a missing runner is fine.
    async fn delete(&self, id: Uuid) -> Result<(), DomainError>;
    /// Who serves this repository. `None` when it doesn't exist.
    async fn audience_of(&self, repository_id: Uuid)
    -> Result<Option<RunnerAudience>, DomainError>;
}

/// The registration tokens of the scopes below the instance, and the repositories that only want their own runners.
#[async_trait]
pub trait RunnerScopeSettingsPort: Send + Sync {
    async fn has_registration_token(&self, scope: RunnerScope) -> Result<bool, DomainError>;
    /// Replaces the scope's token, if it had one.
    async fn set_registration_token(
        &self,
        scope: RunnerScope,
        token_hash: &str,
    ) -> Result<(), DomainError>;
    async fn remove_registration_token(&self, scope: RunnerScope) -> Result<(), DomainError>;
    async fn scope_of_registration_token(
        &self,
        token_hash: &str,
    ) -> Result<Option<RunnerScope>, DomainError>;
    async fn set_own_runners_only(
        &self,
        repository_id: Uuid,
        own_runners_only: bool,
    ) -> Result<(), DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn personal(owner: Uuid) -> RunnerAudience {
        RunnerAudience {
            repository_id: Uuid::new_v4(),
            owner_id: Some(owner),
            group_ids: vec![],
            own_runners_only: false,
        }
    }

    #[test]
    fn a_personal_repository_takes_its_runners_then_its_owners_then_the_instances() {
        let owner = Uuid::new_v4();
        let audience = personal(owner);
        let own = audience.distance(RunnerScope::Repository(audience.repository_id));
        let owners = audience.distance(RunnerScope::User(owner));
        let instances = audience.distance(RunnerScope::Instance);
        assert!(own.is_some() && own < owners && owners < instances);
    }

    #[test]
    fn a_groups_repository_takes_the_nearest_groups_runners_first() {
        let (team, company) = (Uuid::new_v4(), Uuid::new_v4());
        let audience = RunnerAudience {
            owner_id: None,
            group_ids: vec![team, company],
            ..personal(Uuid::new_v4())
        };
        let own = audience.distance(RunnerScope::Repository(audience.repository_id));
        let teams = audience.distance(RunnerScope::Group(team));
        let companys = audience.distance(RunnerScope::Group(company));
        let instances = audience.distance(RunnerScope::Instance);
        assert!(own < teams && teams < companys && companys < instances);
    }

    fn runner(scope: RunnerScope, tags: &[&str]) -> Runner {
        Runner {
            id: Uuid::new_v4(),
            name: "mac-mini".to_string(),
            token_hash: String::new(),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            scope,
            executor: None,
            last_heartbeat_at: None,
            created_at: Utc::now(),
        }
    }

    fn job(status: JobStatus, tags: &[&str]) -> Job {
        Job {
            id: Uuid::new_v4(),
            pipeline_id: Uuid::new_v4(),
            stage: "build".to_string(),
            name: "compile".to_string(),
            image: Some("alpine".to_string()),
            script: vec![],
            variables: Default::default(),
            needs: vec![],
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            cache: vec![],
            artifacts: None,
            status,
            runner_id: None,
            logs: String::new(),
            created_at: Utc::now(),
            started_at: None,
            finished_at: None,
            manual: false,
            started_by: None,
            secrets: None,
        }
    }

    #[test]
    fn a_job_is_without_runner_when_none_that_serves_the_repository_has_all_its_tags() {
        let audience = personal(Uuid::new_v4());
        let runners = [
            runner(RunnerScope::Instance, &["linux", "arm"]),
            // It has the tag, but serves another repository.
            runner(RunnerScope::Repository(Uuid::new_v4()), &["macos"]),
        ];
        let served = job(JobStatus::Pending, &["arm"]);
        let one_tag_short = job(JobStatus::Pending, &["arm", "gpu"]);
        let elsewhere = job(JobStatus::Pending, &["macos"]);
        let untagged = job(JobStatus::Pending, &[]);
        let already_over = job(JobStatus::Canceled, &["macos"]);
        let jobs = [
            served,
            one_tag_short.clone(),
            elsewhere.clone(),
            untagged.clone(),
            already_over,
        ];

        let mixed = ExecutionEngine::KubernetesAndRunners;
        let stuck = HashSet::from([one_tag_short.id, elsewhere.id]);
        assert_eq!(
            jobs_without_runner(mixed, &jobs, &audience, &runners),
            stuck
        );
        assert_eq!(
            jobs_without_runner(mixed, &jobs[3..4], &audience, &[]),
            HashSet::new(),
            "Kubernetes runs it"
        );
        assert_eq!(
            jobs_without_runner(ExecutionEngine::DockerRunners, &jobs[3..4], &audience, &[]),
            HashSet::from([untagged.id]),
            "no runner at all"
        );
        assert!(jobs_without_runner(ExecutionEngine::Kubernetes, &jobs, &audience, &[]).is_empty());
    }

    #[test]
    fn an_image_decides_between_a_container_and_the_machine() {
        let tags = ["macos".to_string()];
        assert!(RunnerExecutor::Docker.takes(Some("alpine"), &[]));
        assert!(RunnerExecutor::Docker.takes(Some("alpine"), &tags));
        assert!(!RunnerExecutor::Docker.takes(None, &tags));
        assert!(RunnerExecutor::Host.takes(None, &tags));
        assert!(!RunnerExecutor::Host.takes(Some("alpine"), &tags));
        assert!(!RunnerExecutor::Host.takes(None, &[]), "never untagged");
    }

    #[test]
    fn a_job_without_an_image_is_without_runner_until_a_host_runner_has_its_tags() {
        let audience = personal(Uuid::new_v4());
        let job = Job {
            image: None,
            ..job(JobStatus::Pending, &["macos"])
        };
        let stuck = |executor| {
            let runner = Runner {
                executor,
                ..runner(RunnerScope::Instance, &["macos"])
            };
            !jobs_without_runner(
                ExecutionEngine::DockerRunners,
                std::slice::from_ref(&job),
                &audience,
                &[runner],
            )
            .is_empty()
        };
        assert!(stuck(Some(RunnerExecutor::Docker)));
        assert!(!stuck(Some(RunnerExecutor::Host)));
        assert!(!stuck(None), "it hasn't said yet");
    }

    #[test]
    fn a_runner_of_another_scope_never_serves_the_repository() {
        let audience = personal(Uuid::new_v4());
        for scope in [
            RunnerScope::Repository(Uuid::new_v4()),
            RunnerScope::Group(Uuid::new_v4()),
            RunnerScope::User(Uuid::new_v4()),
        ] {
            assert!(!audience.is_served_by(scope), "{scope:?}");
        }
    }

    #[test]
    fn own_runners_only_shuts_out_the_instances_runners_and_no_other() {
        let owner = Uuid::new_v4();
        let audience = RunnerAudience {
            own_runners_only: true,
            ..personal(owner)
        };
        assert!(!audience.is_served_by(RunnerScope::Instance));
        assert!(audience.is_served_by(RunnerScope::User(owner)));
        assert!(audience.is_served_by(RunnerScope::Repository(audience.repository_id)));
    }

    #[test]
    fn a_name_is_trimmed_and_neither_empty_nor_endless() {
        assert_eq!(check_runner_name("  vps-1 ").unwrap(), "vps-1");
        assert!(check_runner_name("   ").is_err());
        assert!(check_runner_name(&"é".repeat(100)).is_ok());
        assert!(check_runner_name(&"a".repeat(101)).is_err());
    }

    #[test]
    fn tags_are_trimmed_and_kept_once() {
        let tags = |list: &[&str]| check_runner_tags(list.iter().map(|t| t.to_string()).collect());
        assert_eq!(tags(&[" gpu ", "gpu", "arm"]).unwrap(), ["gpu", "arm"]);
        assert!(tags(&["gpu", " "]).is_err());
        let many: Vec<String> = (0..=MAX_RUNNER_TAGS).map(|n| n.to_string()).collect();
        assert!(check_runner_tags(many).is_err());
    }
}
