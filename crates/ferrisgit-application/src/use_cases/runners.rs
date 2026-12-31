use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::JobStorePort;
use ferrisgit_domain::runner::{
    MAX_RUNNERS_PER_SCOPE, NewRunner, Runner, RunnerChanges, RunnerRepositoryPort, RunnerScope,
    RunnerScopeSettingsPort, check_runner_name, check_runner_tags,
};
use rand::Rng;
use uuid::Uuid;

use crate::token_hash::hash_token;

/// Registering, changing and revoking runners. Who may do it in a scope is the caller's to check.
pub struct RunnersUseCase {
    pub runners: Arc<dyn RunnerRepositoryPort>,
    pub scope_settings: Arc<dyn RunnerScopeSettingsPort>,
    pub jobs: Arc<dyn JobStorePort>,
}

fn random_token(prefix: &str) -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!("{prefix}{}", hex::encode(bytes))
}

impl RunnersUseCase {
    /// The plaintext token is returned here and never stored, so this is the only time anyone sees it.
    pub async fn register(
        &self,
        scope: RunnerScope,
        name: &str,
        tags: Vec<String>,
    ) -> Result<(Runner, String), DomainError> {
        let name = check_runner_name(name)?;
        let tags = check_runner_tags(tags)?;
        if scope != RunnerScope::Instance
            && self.runners.list_in(scope).await?.len() >= MAX_RUNNERS_PER_SCOPE
        {
            return Err(DomainError::Conflict(format!(
                "a {} has at most {MAX_RUNNERS_PER_SCOPE} runners",
                scope.kind()
            )));
        }
        let plain = random_token("fgr_");
        let runner = self
            .runners
            .create(NewRunner {
                name,
                token_hash: hash_token(&plain),
                tags,
                scope,
            })
            .await?;
        Ok((runner, plain))
    }

    /// Registers a runner in the scope whose registration token this is. The instance's own is the caller's to check.
    pub async fn register_with_token(
        &self,
        registration_token: &str,
        name: &str,
        tags: Vec<String>,
    ) -> Result<(Runner, String), DomainError> {
        let scope = self
            .scope_settings
            .scope_of_registration_token(&hash_token(registration_token))
            .await?
            .ok_or_else(|| DomainError::Unauthorized("invalid registration token".to_string()))?;
        self.register(scope, name, tags).await
    }

    /// The runner, if it is one of `scope`. A runner of another scope is as good as missing.
    async fn runner_in(&self, scope: RunnerScope, id: Uuid) -> Result<Runner, DomainError> {
        self.runners
            .find_by_id(id)
            .await?
            .filter(|runner| runner.scope == scope)
            .ok_or_else(|| DomainError::NotFound("runner".to_string()))
    }

    /// The new tags count from the next job the runner asks for: the one it runs goes on.
    pub async fn update(&self, id: Uuid, changes: RunnerChanges) -> Result<Runner, DomainError> {
        let changes = RunnerChanges {
            name: changes
                .name
                .map(|name| check_runner_name(&name))
                .transpose()?,
            tags: changes.tags.map(check_runner_tags).transpose()?,
        };
        if changes.name.is_none() && changes.tags.is_none() {
            return Err(DomainError::Validation(
                "give the runner a new name or new tags".to_string(),
            ));
        }
        self.runners
            .update(id, &changes)
            .await?
            .ok_or_else(|| DomainError::NotFound("runner".to_string()))
    }

    pub async fn update_in(
        &self,
        scope: RunnerScope,
        id: Uuid,
        changes: RunnerChanges,
    ) -> Result<Runner, DomainError> {
        self.runner_in(scope, id).await?;
        self.update(id, changes).await
    }

    /// Claimed jobs go back to pending first: the delete nulls `runner_id` but `claim_next` only picks pending jobs, so
    /// a running one would be stranded and its pipeline never finish. It's not one transaction, hence this order: if
    /// the delete fails the jobs are merely claimable again, whereas after it the release would match nothing.
    pub async fn revoke(&self, id: Uuid) -> Result<(), DomainError> {
        self.jobs.release_jobs_claimed_by(id).await?;
        self.runners.delete(id).await
    }

    pub async fn revoke_in(&self, scope: RunnerScope, id: Uuid) -> Result<(), DomainError> {
        self.runner_in(scope, id).await?;
        self.revoke(id).await
    }

    /// A new registration token for the scope, replacing the earlier one. Shown once: only its hash is kept.
    pub async fn new_registration_token(&self, scope: RunnerScope) -> Result<String, DomainError> {
        let plain = random_token("fgrt_");
        self.scope_settings
            .set_registration_token(scope, &hash_token(&plain))
            .await?;
        Ok(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeJobs, FakeRunnerScopeSettings, FakeRunners};
    use crate::use_cases::fixtures;
    use ferrisgit_domain::job::{Job, JobStatus};

    fn use_case(runners: Arc<FakeRunners>, jobs: Arc<FakeJobs>) -> RunnersUseCase {
        RunnersUseCase {
            runners,
            scope_settings: Arc::new(FakeRunnerScopeSettings::default()),
            jobs,
        }
    }

    fn named(name: &str) -> RunnerChanges {
        RunnerChanges {
            name: Some(name.to_string()),
            tags: None,
        }
    }

    fn runners_only() -> RunnersUseCase {
        use_case(Arc::new(FakeRunners::empty()), Arc::new(FakeJobs::empty()))
    }

    #[tokio::test]
    async fn registering_a_runner_stores_only_its_token_hash_and_returns_the_plaintext_once() {
        let (stored, plain) = runners_only()
            .register(RunnerScope::Instance, " vps-1 ", vec!["docker".to_string()])
            .await
            .unwrap();

        assert!(plain.starts_with("fgr_"));
        assert_ne!(stored.token_hash, plain);
        assert_eq!(hash_token(&plain), stored.token_hash);
        assert_eq!(stored.name, "vps-1");
        assert_eq!(stored.tags, vec!["docker".to_string()]);
        assert_eq!(stored.scope, RunnerScope::Instance);
    }

    #[tokio::test]
    async fn two_registered_runners_have_different_plaintext_tokens() {
        let use_case = runners_only();
        let (_, plain_a) = use_case
            .register(RunnerScope::Instance, "a", vec![])
            .await
            .unwrap();
        let (_, plain_b) = use_case
            .register(RunnerScope::Instance, "b", vec![])
            .await
            .unwrap();
        assert_ne!(plain_a, plain_b);
    }

    #[tokio::test]
    async fn a_scope_has_a_limited_number_of_runners_and_the_instance_does_not() {
        let use_case = runners_only();
        let full = RunnerScope::Repository(Uuid::new_v4());
        for scope in [full, RunnerScope::Instance] {
            for _ in 0..MAX_RUNNERS_PER_SCOPE {
                use_case.register(scope, "one", vec![]).await.unwrap();
            }
        }
        let refused = use_case.register(full, "more", vec![]).await;
        assert!(matches!(refused, Err(DomainError::Conflict(_))));
        for scope in [
            RunnerScope::Instance,
            RunnerScope::Repository(Uuid::new_v4()),
        ] {
            use_case.register(scope, "more", vec![]).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_registration_token_registers_in_its_own_scope_until_it_is_replaced() {
        let use_case = runners_only();
        let scope = RunnerScope::Group(Uuid::new_v4());
        let first = use_case.new_registration_token(scope).await.unwrap();
        let (runner, _) = use_case
            .register_with_token(&first, "one", vec![])
            .await
            .unwrap();
        assert_eq!(runner.scope, scope);

        let second = use_case.new_registration_token(scope).await.unwrap();
        for wrong in [first.as_str(), "nonsense"] {
            let refused = use_case.register_with_token(wrong, "two", vec![]).await;
            assert!(matches!(refused, Err(DomainError::Unauthorized(_))));
        }
        use_case
            .register_with_token(&second, "two", vec![])
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_runner_is_only_managed_from_its_own_scope() {
        let use_case = runners_only();
        let mine = RunnerScope::User(Uuid::new_v4());
        let (runner, _) = use_case.register(mine, "one", vec![]).await.unwrap();
        for other in [RunnerScope::User(Uuid::new_v4()), RunnerScope::Instance] {
            let renamed = use_case.update_in(other, runner.id, named("stolen")).await;
            assert!(matches!(renamed, Err(DomainError::NotFound(_))));
            let revoked = use_case.revoke_in(other, runner.id).await;
            assert!(matches!(revoked, Err(DomainError::NotFound(_))));
        }
        let renamed = use_case
            .update_in(mine, runner.id, named("two"))
            .await
            .unwrap();
        assert_eq!(renamed.name, "two");
        use_case.revoke_in(mine, runner.id).await.unwrap();
        assert!(use_case.runners.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_name_and_the_tags_change_apart_or_together() {
        let use_case = runners_only();
        let (runner, _) = use_case
            .register(RunnerScope::Instance, "one", vec!["linux".to_string()])
            .await
            .unwrap();
        let tags = |tags: &[&str]| Some(tags.iter().map(|tag| tag.to_string()).collect());
        for (name, new_tags, expected) in [
            (Some("two"), None, ("two", vec!["linux"])),
            (
                None,
                tags(&[" gpu ", "linux", "gpu"]),
                ("two", vec!["gpu", "linux"]),
            ),
            (Some("three"), tags(&[]), ("three", vec![])),
        ] {
            let changes = RunnerChanges {
                name: name.map(str::to_string),
                tags: new_tags,
            };
            let changed = use_case.update(runner.id, changes).await.unwrap();
            assert_eq!((changed.name.as_str(), changed.tags), {
                let (name, tags) = expected;
                (name, tags.into_iter().map(str::to_string).collect())
            });
        }
        for refused in [
            RunnerChanges::default(),
            named(" "),
            RunnerChanges {
                name: Some("four".to_string()),
                tags: tags(&[" "]),
            },
        ] {
            let refused = use_case.update(runner.id, refused).await;
            assert!(matches!(refused, Err(DomainError::Validation(_))));
        }
        assert_eq!(use_case.runners.list().await.unwrap()[0].name, "three");
    }

    fn job(runner_id: Option<Uuid>, status: JobStatus) -> Job {
        Job {
            runner_id,
            ..fixtures::job(Uuid::new_v4(), status)
        }
    }

    #[tokio::test]
    async fn deleting_a_runner_releases_its_running_jobs_before_deleting_it() {
        let runner_id = Uuid::new_v4();
        let other_runner_id = Uuid::new_v4();
        let mine = job(Some(runner_id), JobStatus::Running);
        let already_done = job(Some(runner_id), JobStatus::Success);
        let someone_elses = job(Some(other_runner_id), JobStatus::Running);
        let jobs = Arc::new(FakeJobs::new(vec![
            mine.clone(),
            already_done.clone(),
            someone_elses.clone(),
        ]));
        let runners = Arc::new(FakeRunners::default());
        let use_case = use_case(runners.clone(), jobs.clone());

        use_case.revoke(runner_id).await.unwrap();

        assert_eq!(runners.deleted_ids(), vec![runner_id]);
        let stored = jobs.snapshot();
        let released = stored.iter().find(|j| j.id == mine.id).unwrap();
        assert_eq!(
            released.status,
            JobStatus::Pending,
            "the revoked runner's in-flight job must become claimable again"
        );
        assert_eq!(released.runner_id, None);
        assert_eq!(
            stored
                .iter()
                .find(|j| j.id == already_done.id)
                .unwrap()
                .status,
            JobStatus::Success,
            "a finished job must not be re-queued"
        );
        assert_eq!(
            stored
                .iter()
                .find(|j| j.id == someone_elses.id)
                .unwrap()
                .status,
            JobStatus::Running,
            "another runner's job must not be touched"
        );
        assert_eq!(
            stored
                .iter()
                .find(|j| j.id == someone_elses.id)
                .unwrap()
                .runner_id,
            Some(other_runner_id)
        );
    }
}
