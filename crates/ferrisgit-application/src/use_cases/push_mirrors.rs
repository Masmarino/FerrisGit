//! Push mirrors: saving them, and publishing a repository's branches and tags to them after a push, a release, or by
//! hand.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use ferrisgit_domain::branch::BranchReaderPort;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::group::GroupStorePort;
use ferrisgit_domain::group_membership::GroupMembershipPort;
use ferrisgit_domain::notification::{NewNotification, NotificationKind, NotificationStorePort};
use ferrisgit_domain::push_mirror::{
    MAX_MIRRORS_PER_REPOSITORY, MAX_PASSWORD_BYTES, MAX_USERNAME_CHARS, MirrorTarget, MirroredRef,
    PushMirror, PushMirrorFields, PushMirrorPusherPort, PushMirrorStorePort, SecretChange,
    check_mirror_url, matches_any, normalize_patterns, shorten_error,
};
use ferrisgit_domain::release::ReleaseStorePort;
use ferrisgit_domain::repository::{Repository, RepositoryStorePort};
use ferrisgit_domain::repository_authz::effective_repository_role;
use ferrisgit_domain::repository_collaborator::{
    CollaboratorRole, RepositoryCollaboratorStorePort,
};
use ferrisgit_domain::tag::TagReaderPort;
use ferrisgit_domain::text_limits::Page;
use ferrisgit_domain::user::UserRepositoryPort;
use ferrisgit_domain::webhook_dispatcher::WebhookDispatcherPort;
use ferrisgit_domain::webhook_event::WebhookEvent;
use tokio::sync::{Mutex, OwnedMutexGuard};
use uuid::Uuid;

/// The most Maintainers told that a mirror failed.
const MAX_RECIPIENTS: usize = 50;

/// What someone sets a mirror to.
#[derive(Debug, Clone, PartialEq)]
pub struct MirrorInput {
    pub url: String,
    pub username: Option<String>,
    /// `None` keeps the stored one, an empty text removes it.
    pub password: Option<String>,
    pub branches: Vec<String>,
    pub tags: Vec<String>,
    pub releases_only: bool,
    pub force_push: bool,
    pub active: bool,
}

/// One run at a time per mirror, on this server: two pushes to the same remote at once would race each other.
#[derive(Default)]
pub struct MirrorLocks {
    locks: std::sync::Mutex<HashMap<Uuid, Arc<Mutex<()>>>>,
}

impl MirrorLocks {
    async fn lock(&self, id: Uuid) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.locks.lock().unwrap_or_else(|e| e.into_inner());
            locks.entry(id).or_default().clone()
        };
        lock.lock_owned().await
    }
}

pub struct PushMirrorsUseCase {
    pub mirrors: Arc<dyn PushMirrorStorePort>,
    pub pusher: Arc<dyn PushMirrorPusherPort>,
    pub locks: Arc<MirrorLocks>,
    pub repositories: Arc<dyn RepositoryStorePort>,
    pub branch_reader: Arc<dyn BranchReaderPort>,
    pub tags: Arc<dyn TagReaderPort>,
    pub releases: Arc<dyn ReleaseStorePort>,
    pub users: Arc<dyn UserRepositoryPort>,
    pub collaborators: Arc<dyn RepositoryCollaboratorStorePort>,
    pub groups: Arc<dyn GroupStorePort>,
    pub group_membership: Arc<dyn GroupMembershipPort>,
    pub notifications: Arc<dyn NotificationStorePort>,
    pub webhooks: Arc<dyn WebhookDispatcherPort>,
}

impl PushMirrorsUseCase {
    /// The caller has checked that the user is a Maintainer, here and in the methods below.
    pub async fn list(&self, repo: &Repository) -> Result<Vec<PushMirror>, DomainError> {
        self.mirrors.list(repo.id).await
    }

    pub async fn create(
        &self,
        repo: &Repository,
        input: MirrorInput,
    ) -> Result<PushMirror, DomainError> {
        if self.mirrors.list(repo.id).await?.len() >= MAX_MIRRORS_PER_REPOSITORY {
            return Err(DomainError::Validation(format!(
                "a repository has at most {MAX_MIRRORS_PER_REPOSITORY} push mirrors"
            )));
        }
        let fields = self.fields(input, None).await?;
        self.mirrors.create(repo.id, fields).await
    }

    pub async fn update(
        &self,
        repo: &Repository,
        id: Uuid,
        input: MirrorInput,
    ) -> Result<PushMirror, DomainError> {
        let existing = self.find(repo, id).await?;
        let fields = self.fields(input, Some(&existing)).await?;
        self.mirrors
            .update(id, fields)
            .await?
            .ok_or_else(|| DomainError::NotFound("push mirror".to_string()))
    }

    pub async fn delete(&self, repo: &Repository, id: Uuid) -> Result<(), DomainError> {
        self.find(repo, id).await?;
        self.mirrors.delete(id).await?;
        Ok(())
    }

    /// Publishes now, and returns the mirror with the result. A paused mirror runs too: it was asked for. One that
    /// publishes releases only publishes the newest one.
    pub async fn sync_now(&self, repo: &Repository, id: Uuid) -> Result<PushMirror, DomainError> {
        let mirror = self.find(repo, id).await?;
        if !mirror.active {
            return Err(DomainError::Validation(
                "this mirror is paused: resume it to push".to_string(),
            ));
        }
        let refs = if mirror.releases_only {
            let releases = self
                .releases
                .list_for_repository(repo.id, false, Page::default())
                .await?;
            let Some(release) = releases.first() else {
                return Err(DomainError::Validation(
                    "this mirror publishes releases only, and the repository has no published release yet"
                        .to_string(),
                ));
            };
            match self.release_refs(repo, &mirror, &release.tag_name).await? {
                Some(refs) => refs,
                None => {
                    return Err(DomainError::Validation(format!(
                        "the newest release, {}, has a tag that none of the mirror's tag patterns covers",
                        release.tag_name
                    )));
                }
            }
        } else {
            self.all_refs(repo, &mirror).await?
        };
        self.run(repo, &mirror, refs).await
    }

    /// After a push or a change made on the server moved `refs` (`refs/heads/…`, `refs/tags/…`): runs the active mirrors
    /// that follow one of them. Failures are recorded on the mirror; nothing is returned.
    pub async fn after_refs_moved(&self, repository_id: Uuid, refs: &[String]) {
        let Some(repo) = self.repository(repository_id).await else {
            return;
        };
        let Ok(mirrors) = self.mirrors.list(repository_id).await else {
            return;
        };
        for mirror in mirrors {
            if !mirror.active || mirror.releases_only || !refs.iter().any(|r| mirror.follows(r)) {
                continue;
            }
            let outcome = match self.all_refs(&repo, &mirror).await {
                Ok(refs) => self.run(&repo, &mirror, refs).await.map(|_| ()),
                Err(e) => Err(e),
            };
            if let Err(err) = outcome {
                tracing::error!(error = %err, mirror_id = %mirror.id, "a push mirror could not run");
            }
        }
    }

    /// After a release was published with the tag `tag_name`: the mirrors that publish releases only publish this one,
    /// the others publish the tag if they follow it.
    pub async fn after_release(&self, repository_id: Uuid, tag_name: &str) {
        let Some(repo) = self.repository(repository_id).await else {
            return;
        };
        let Ok(mirrors) = self.mirrors.list(repository_id).await else {
            return;
        };
        let full_ref = format!("refs/tags/{tag_name}");
        for mirror in mirrors {
            if !mirror.active {
                continue;
            }
            let refs = if mirror.releases_only {
                self.release_refs(&repo, &mirror, tag_name).await
            } else if mirror.follows(&full_ref) {
                self.all_refs(&repo, &mirror).await.map(Some)
            } else {
                Ok(None)
            };
            let outcome = match refs {
                Ok(Some(refs)) => self.run(&repo, &mirror, refs).await.map(|_| ()),
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            };
            if let Err(err) = outcome {
                tracing::error!(error = %err, mirror_id = %mirror.id, "a push mirror could not run");
            }
        }
    }

    async fn repository(&self, id: Uuid) -> Option<Repository> {
        match self.repositories.find_by_id(id).await {
            Ok(repo) => repo,
            Err(err) => {
                tracing::error!(error = %err, repository_id = %id, "failed to read a repository to mirror it");
                None
            }
        }
    }

    async fn find(&self, repo: &Repository, id: Uuid) -> Result<PushMirror, DomainError> {
        self.mirrors
            .find(id)
            .await?
            .filter(|m| m.repository_id == repo.id)
            .ok_or_else(|| DomainError::NotFound("push mirror".to_string()))
    }

    async fn fields(
        &self,
        input: MirrorInput,
        existing: Option<&PushMirror>,
    ) -> Result<PushMirrorFields, DomainError> {
        let invalid = |message: String| DomainError::Validation(message);
        // The scheme is the pusher's to judge: only it knows whether it may push over http.
        let url = check_mirror_url(&input.url, true).map_err(invalid)?;
        self.pusher.check_target(&url).await.map_err(invalid)?;

        let username = input
            .username
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());
        if let Some(username) = &username {
            if username.chars().count() > MAX_USERNAME_CHARS {
                return Err(invalid(format!(
                    "a user name is at most {MAX_USERNAME_CHARS} characters"
                )));
            }
            if username.contains(':') || username.chars().any(char::is_control) {
                return Err(invalid(
                    "a user name can't contain : or control characters".to_string(),
                ));
            }
        }
        let password = match input.password {
            None => SecretChange::Keep,
            Some(p) if p.is_empty() => SecretChange::Clear,
            Some(p) if p.len() > MAX_PASSWORD_BYTES => {
                return Err(invalid(format!(
                    "a password or token is at most {MAX_PASSWORD_BYTES} bytes"
                )));
            }
            Some(p) => SecretChange::Set(p),
        };
        // The stored password belongs to the address it was given for: sent to a new one, it could reach whoever runs
        // it.
        if let Some(existing) = existing
            && existing.has_password
            && password == SecretChange::Keep
            && existing.url != url
        {
            return Err(invalid(
                "give the password again to change the address: the stored one is only ever sent to the address it was given for"
                    .to_string(),
            ));
        }

        let branches = normalize_patterns(&input.branches, "branch").map_err(invalid)?;
        let tags = normalize_patterns(&input.tags, "tag").map_err(invalid)?;
        if branches.is_empty() && tags.is_empty() {
            return Err(invalid(
                "a mirror needs at least one branch or tag pattern: it publishes nothing else"
                    .to_string(),
            ));
        }
        if input.releases_only && tags.is_empty() {
            return Err(invalid(
                "a mirror that publishes releases only needs a tag pattern for their tags"
                    .to_string(),
            ));
        }
        Ok(PushMirrorFields {
            url,
            username,
            password,
            branches,
            tags,
            releases_only: input.releases_only,
            force_push: input.force_push,
            active: input.active,
        })
    }

    async fn all_refs(
        &self,
        repo: &Repository,
        mirror: &PushMirror,
    ) -> Result<Vec<MirroredRef>, DomainError> {
        let (branches, tags) = tokio::try_join!(
            self.branch_reader.list_branches(&repo.disk_path),
            self.tags.list_tags(&repo.disk_path),
        )?;
        Ok(mirror.refs_to_push(&branches, &tags))
    }

    /// The release's tag, and each branch the mirror follows moved to the release's commit, if that commit is on it.
    /// `None` when the mirror doesn't follow the tag, or the tag is gone.
    async fn release_refs(
        &self,
        repo: &Repository,
        mirror: &PushMirror,
        tag_name: &str,
    ) -> Result<Option<Vec<MirroredRef>>, DomainError> {
        if !matches_any(&mirror.tags, tag_name) {
            return Ok(None);
        }
        let (branches, tags) = tokio::try_join!(
            self.branch_reader.list_branches(&repo.disk_path),
            self.tags.list_tags(&repo.disk_path),
        )?;
        let Some(tag) = tags.iter().find(|t| t.name == tag_name) else {
            return Ok(None);
        };
        let mut refs = vec![MirroredRef::same(format!("refs/tags/{tag_name}"))];
        for branch in branches
            .iter()
            .filter(|b| matches_any(&mirror.branches, &b.name))
        {
            if self
                .pusher
                .is_ancestor(&repo.disk_path, &tag.target_sha, &branch.tip_sha)
                .await?
            {
                refs.push(MirroredRef {
                    source: tag.target_sha.clone(),
                    destination: format!("refs/heads/{}", branch.name),
                });
            }
        }
        Ok(Some(refs))
    }

    /// Pushes, records the result, and tells the Maintainers when a mirror that was working fails.
    async fn run(
        &self,
        repo: &Repository,
        mirror: &PushMirror,
        refs: Vec<MirroredRef>,
    ) -> Result<PushMirror, DomainError> {
        let _turn = self.locks.lock(mirror.id).await;
        // Read again: the mirror may have changed, or gone, while this run waited for its turn.
        let Some(mirror) = self.mirrors.find(mirror.id).await? else {
            return Err(DomainError::NotFound("push mirror".to_string()));
        };
        let result = match self.mirrors.password(mirror.id).await {
            Ok(password) => {
                let target = MirrorTarget {
                    url: mirror.url.clone(),
                    username: mirror.username.clone(),
                    password,
                };
                self.pusher
                    .push(&repo.disk_path, &target, &refs, mirror.force_push)
                    .await
            }
            Err(err) => {
                tracing::error!(error = %err, mirror_id = %mirror.id, "failed to read the password of a push mirror");
                Err("its password can't be read: save it again".to_string())
            }
        }
        .map_err(|e| shorten_error(&e));
        let recorded = self
            .mirrors
            .record_run(mirror.id, Utc::now(), result.clone())
            .await?
            .ok_or_else(|| DomainError::NotFound("push mirror".to_string()))?;
        if let Err(error) = &result
            && mirror.last_error.is_none()
        {
            self.notify_failure(repo, &mirror, error).await;
        }
        Ok(recorded)
    }

    async fn notify_failure(&self, repo: &Repository, mirror: &PushMirror, error: &str) {
        let Ok(Some(owner)) = self.users.find_by_id(repo.owner_id).await else {
            return;
        };
        self.webhooks
            .dispatch(
                repo.id,
                WebhookEvent::PushMirrorFailed {
                    repository_owner: owner.username.clone(),
                    repository_name: repo.name.clone(),
                    mirror_id: mirror.id,
                    url: mirror.url.clone(),
                    error: error.to_string(),
                },
            )
            .await
            .ok();
        for recipient in self.maintainers(repo).await {
            self.notifications
                .create(NewNotification {
                    recipient_id: recipient,
                    repository_id: repo.id,
                    kind: NotificationKind::PushMirrorFailed,
                    repository_owner: owner.username.clone(),
                    repository_name: repo.name.clone(),
                    actor_username: None,
                    merge_request_id: None,
                    merge_request_title: None,
                    pipeline_id: None,
                    commit_sha: None,
                    role: None,
                    issue_id: None,
                    issue_number: None,
                    issue_title: None,
                })
                .await
                .ok();
        }
    }

    /// Everyone whose role on the repository is Maintainer: its owner, its collaborators and the members of its groups
    /// who are.
    async fn maintainers(&self, repo: &Repository) -> Vec<Uuid> {
        let mut candidates = vec![repo.owner_id];
        if let Ok(collaborators) = self.collaborators.list_for_repository(repo.id).await {
            candidates.extend(collaborators.into_iter().map(|c| c.user_id));
        }
        if let Some(group_id) = repo.group_id
            && let Ok(chain) = self.groups.ancestor_chain(group_id).await
        {
            for group in chain {
                if let Ok(members) = self.group_membership.list_members(group.id).await {
                    candidates.extend(members.into_iter().map(|m| m.user_id));
                }
            }
        }
        candidates.sort();
        candidates.dedup();
        let mut maintainers = Vec::new();
        for user_id in candidates {
            let role = effective_repository_role(
                self.collaborators.as_ref(),
                self.groups.as_ref(),
                self.group_membership.as_ref(),
                repo,
                user_id,
            )
            .await;
            if matches!(role, Ok(Some(CollaboratorRole::Maintainer))) {
                maintainers.push(user_id);
                if maintainers.len() == MAX_RECIPIENTS {
                    break;
                }
            }
        }
        maintainers
    }
}
