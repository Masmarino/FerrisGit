use std::cmp::Reverse;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::Utc;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::runner::{
    NewRunner, Runner, RunnerAudience, RunnerChanges, RunnerExecutor, RunnerRepositoryPort,
    RunnerScope, RunnerScopeSettingsPort,
};
use uuid::Uuid;

use super::{find_in, update_in};

/// Deleting an unknown id isn't an error, like the real adapter. A repository with no audience set takes the instance's
/// runners and its own.
pub struct FakeRunners {
    runners: Mutex<Vec<Runner>>,
    deleted: Mutex<Vec<Uuid>>,
    audiences: Mutex<Vec<RunnerAudience>>,
}

impl FakeRunners {
    pub fn new(runners: Vec<Runner>) -> Self {
        Self {
            runners: Mutex::new(runners),
            deleted: Mutex::new(vec![]),
            audiences: Mutex::new(vec![]),
        }
    }

    pub fn with_audience(self, audience: RunnerAudience) -> Self {
        self.audiences.lock().unwrap().push(audience);
        self
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn snapshot(&self) -> Vec<Runner> {
        self.runners.lock().unwrap().clone()
    }

    pub fn deleted_ids(&self) -> Vec<Uuid> {
        self.deleted.lock().unwrap().clone()
    }
}

impl Default for FakeRunners {
    fn default() -> Self {
        Self::empty()
    }
}

#[async_trait]
impl RunnerRepositoryPort for FakeRunners {
    async fn create(&self, new_runner: NewRunner) -> Result<Runner, DomainError> {
        let runner = Runner {
            id: Uuid::new_v4(),
            name: new_runner.name,
            token_hash: new_runner.token_hash,
            tags: new_runner.tags,
            scope: new_runner.scope,
            executor: None,
            last_heartbeat_at: None,
            created_at: Utc::now(),
        };
        self.runners.lock().unwrap().push(runner.clone());
        Ok(runner)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Runner>, DomainError> {
        Ok(find_in(&self.runners, |r| r.id == id))
    }

    async fn find_by_token_hash(&self, token_hash: &str) -> Result<Option<Runner>, DomainError> {
        Ok(find_in(&self.runners, |r| r.token_hash == token_hash))
    }

    async fn list(&self) -> Result<Vec<Runner>, DomainError> {
        let mut runners = self.runners.lock().unwrap().clone();
        runners.sort_by_key(|r| Reverse(r.created_at));
        Ok(runners)
    }

    async fn list_in(&self, scope: RunnerScope) -> Result<Vec<Runner>, DomainError> {
        let mut runners = self.list().await?;
        runners.retain(|r| r.scope == scope);
        Ok(runners)
    }

    async fn update(
        &self,
        id: Uuid,
        changes: &RunnerChanges,
    ) -> Result<Option<Runner>, DomainError> {
        update_in(
            &self.runners,
            |r| r.id == id,
            |runner| {
                if let Some(name) = &changes.name {
                    runner.name.clone_from(name);
                }
                if let Some(tags) = &changes.tags {
                    runner.tags.clone_from(tags);
                }
            },
        );
        self.find_by_id(id).await
    }

    async fn touch_heartbeat(&self, id: Uuid) -> Result<(), DomainError> {
        update_in(
            &self.runners,
            |r| r.id == id,
            |runner| runner.last_heartbeat_at = Some(Utc::now()),
        );
        Ok(())
    }

    async fn set_executor(&self, id: Uuid, executor: RunnerExecutor) -> Result<(), DomainError> {
        update_in(
            &self.runners,
            |r| r.id == id,
            |runner| runner.executor = Some(executor),
        );
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<(), DomainError> {
        self.runners.lock().unwrap().retain(|r| r.id != id);
        self.deleted.lock().unwrap().push(id);
        Ok(())
    }

    async fn audience_of(
        &self,
        repository_id: Uuid,
    ) -> Result<Option<RunnerAudience>, DomainError> {
        Ok(Some(
            find_in(&self.audiences, |a| a.repository_id == repository_id).unwrap_or(
                RunnerAudience {
                    repository_id,
                    owner_id: None,
                    group_ids: vec![],
                    own_runners_only: false,
                },
            ),
        ))
    }
}

#[derive(Default)]
pub struct FakeRunnerScopeSettings {
    tokens: Mutex<Vec<(RunnerScope, String)>>,
}

#[async_trait]
impl RunnerScopeSettingsPort for FakeRunnerScopeSettings {
    async fn has_registration_token(&self, scope: RunnerScope) -> Result<bool, DomainError> {
        Ok(find_in(&self.tokens, |(s, _)| *s == scope).is_some())
    }

    async fn set_registration_token(
        &self,
        scope: RunnerScope,
        token_hash: &str,
    ) -> Result<(), DomainError> {
        let mut tokens = self.tokens.lock().unwrap();
        tokens.retain(|(s, _)| *s != scope);
        tokens.push((scope, token_hash.to_string()));
        Ok(())
    }

    async fn remove_registration_token(&self, scope: RunnerScope) -> Result<(), DomainError> {
        self.tokens.lock().unwrap().retain(|(s, _)| *s != scope);
        Ok(())
    }

    async fn scope_of_registration_token(
        &self,
        token_hash: &str,
    ) -> Result<Option<RunnerScope>, DomainError> {
        Ok(find_in(&self.tokens, |(_, hash)| hash == token_hash).map(|(scope, _)| scope))
    }

    async fn set_own_runners_only(
        &self,
        _repository_id: Uuid,
        _own_runners_only: bool,
    ) -> Result<(), DomainError> {
        unimplemented!("set_own_runners_only")
    }
}
