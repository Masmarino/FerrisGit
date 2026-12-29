use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::Utc;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::group::{Group, GroupMember, GroupStorePort, GroupWithPath, NewGroup};
use ferrisgit_domain::group_membership::GroupMembershipPort;
use ferrisgit_domain::protected_branch::{
    NewProtectedBranch, ProtectedBranch, ProtectedBranchStorePort, ProtectedBranchUpdate,
};
use ferrisgit_domain::repository::{
    NewRepository, Repository, RepositoryNamespace, RepositoryRelocation, RepositoryStorePort,
    RepositoryVisibility,
};
use ferrisgit_domain::repository_collaborator::{
    CollaboratorRole, RepositoryCollaborator, RepositoryCollaboratorStorePort,
};
use ferrisgit_domain::settings::{
    CiVariable, NewCiVariable, RepositorySettings, RepositorySettingsStorePort,
    RepositorySettingsUpdate,
};
use uuid::Uuid;

use super::{filter_in, find_in, row_limit};

pub struct FakeRepositories {
    repos: Mutex<Vec<Repository>>,
    deleted: Mutex<Vec<Uuid>>,
    /// Old paths left by `relocate`: (namespace, name, repository id).
    redirects: Mutex<Vec<(RepositoryNamespace, String, Uuid)>>,
}

impl FakeRepositories {
    pub fn new(repos: Vec<Repository>) -> Self {
        Self {
            repos: Mutex::new(repos),
            deleted: Mutex::new(vec![]),
            redirects: Mutex::new(vec![]),
        }
    }

    fn find_redirect(&self, namespace: RepositoryNamespace, name: &str) -> Option<Repository> {
        let id = self
            .redirects
            .lock()
            .unwrap()
            .iter()
            .find(|(ns, n, _)| *ns == namespace && n == name)
            .map(|(_, _, id)| *id)?;
        self.get(id)
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, id: Uuid) -> Option<Repository> {
        find_in(&self.repos, |r| r.id == id)
    }

    pub fn snapshot(&self) -> Vec<Repository> {
        self.repos.lock().unwrap().clone()
    }

    pub fn deleted_ids(&self) -> Vec<Uuid> {
        self.deleted.lock().unwrap().clone()
    }

    /// Returns and removes the owner's personal repos, and hands their group repos to `heir_id`.
    pub(super) fn remove_owned_by(&self, owner_id: Uuid, heir_id: Uuid) -> Vec<Repository> {
        let mut repos = self.repos.lock().unwrap();
        let (removed, mut kept): (Vec<Repository>, Vec<Repository>) = repos
            .drain(..)
            .partition(|r| r.owner_id == owner_id && r.group_id.is_none());
        for repo in kept.iter_mut().filter(|r| r.owner_id == owner_id) {
            repo.owner_id = heir_id;
        }
        *repos = kept;
        self.deleted
            .lock()
            .unwrap()
            .extend(removed.iter().map(|r| r.id));
        removed
    }
}

#[async_trait]
impl RepositoryStorePort for FakeRepositories {
    async fn find_redirect_by_owner_and_name(
        &self,
        owner_id: Uuid,
        name: &str,
    ) -> Result<Option<Repository>, DomainError> {
        Ok(self.find_redirect(RepositoryNamespace::User(owner_id), name))
    }

    async fn find_redirect_by_group_and_name(
        &self,
        group_id: Uuid,
        name: &str,
    ) -> Result<Option<Repository>, DomainError> {
        Ok(self.find_redirect(RepositoryNamespace::Group(group_id), name))
    }

    async fn relocate(
        &self,
        id: Uuid,
        relocation: RepositoryRelocation,
    ) -> Result<Repository, DomainError> {
        let mut repos = self.repos.lock().unwrap();
        let taken = repos.iter().any(|r| {
            r.id != id
                && r.name == relocation.name
                && r.group_id == relocation.group_id
                && (relocation.group_id.is_some() || r.owner_id == relocation.owner_id)
        });
        if taken {
            return Err(DomainError::Conflict(format!(
                "a repository named '{}' already exists there",
                relocation.name
            )));
        }
        let repo = repos
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| DomainError::NotFound("repository".to_string()))?;
        let old = (repo.namespace(), repo.name.clone());
        repo.name = relocation.name;
        repo.owner_id = relocation.owner_id;
        repo.group_id = relocation.group_id;
        repo.disk_path = relocation.disk_path;
        let moved = repo.clone();
        let mut redirects = self.redirects.lock().unwrap();
        redirects.retain(|(ns, n, _)| {
            !(*ns == moved.namespace() && *n == moved.name) && !(*ns == old.0 && *n == old.1)
        });
        if old != (moved.namespace(), moved.name.clone()) {
            redirects.push((old.0, old.1, id));
        }
        Ok(moved)
    }

    /// Same uniqueness scope as `PostgresRepositoryStore::create`: name per owner among personal repos, per group among a
    /// group's.
    async fn create(
        &self,
        new_repo: NewRepository,
        disk_path: String,
    ) -> Result<Repository, DomainError> {
        let mut repos = self.repos.lock().unwrap();
        let conflict = match new_repo.group_id {
            Some(group_id) => repos
                .iter()
                .any(|r| r.group_id == Some(group_id) && r.name == new_repo.name),
            None => repos.iter().any(|r| {
                r.owner_id == new_repo.owner_id && r.group_id.is_none() && r.name == new_repo.name
            }),
        };
        if conflict {
            return Err(match new_repo.group_id {
                Some(_) => DomainError::Conflict(format!(
                    "a repository named '{}' already exists in this group",
                    new_repo.name
                )),
                None => DomainError::Conflict(format!(
                    "a repository named '{}' already exists",
                    new_repo.name
                )),
            });
        }
        let repo = Repository {
            id: Uuid::new_v4(),
            owner_id: new_repo.owner_id,
            name: new_repo.name,
            group_id: new_repo.group_id,
            description: new_repo.description,
            disk_path,
            visibility: new_repo.visibility,
            created_at: Utc::now(),
        };
        repos.push(repo.clone());
        Ok(repo)
    }

    async fn list_for_owner(&self, owner_id: Uuid) -> Result<Vec<Repository>, DomainError> {
        Ok(filter_in(&self.repos, |r| {
            r.owner_id == owner_id && r.group_id.is_none()
        }))
    }

    async fn find_by_owner_and_name(
        &self,
        owner_id: Uuid,
        name: &str,
    ) -> Result<Option<Repository>, DomainError> {
        Ok(find_in(&self.repos, |r| {
            r.owner_id == owner_id && r.group_id.is_none() && r.name == name
        }))
    }

    async fn find_by_group_and_name(
        &self,
        group_id: Uuid,
        name: &str,
    ) -> Result<Option<Repository>, DomainError> {
        Ok(find_in(&self.repos, |r| {
            r.group_id == Some(group_id) && r.name == name
        }))
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Repository>, DomainError> {
        Ok(find_in(&self.repos, |r| r.id == id))
    }

    async fn delete(&self, id: Uuid) -> Result<(), DomainError> {
        self.repos.lock().unwrap().retain(|r| r.id != id);
        self.deleted.lock().unwrap().push(id);
        Ok(())
    }

    async fn list_for_group(&self, group_id: Uuid) -> Result<Vec<Repository>, DomainError> {
        let mut repos: Vec<Repository> = filter_in(&self.repos, |r| r.group_id == Some(group_id));
        repos.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(repos)
    }

    async fn list_all(&self) -> Result<Vec<Repository>, DomainError> {
        Ok(self.repos.lock().unwrap().clone())
    }

    async fn list_public(&self) -> Result<Vec<Uuid>, DomainError> {
        Ok(self
            .repos
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.visibility == RepositoryVisibility::Public)
            .map(|r| r.id)
            .collect())
    }

    /// Substring match, not full-text: no negation or ranking.
    async fn search(
        &self,
        ids: &[Uuid],
        query: &str,
        limit: i64,
    ) -> Result<Vec<Repository>, DomainError> {
        let query = query.to_lowercase();
        Ok(self
            .repos
            .lock()
            .unwrap()
            .iter()
            .filter(|r| {
                ids.contains(&r.id)
                    && (r.name.to_lowercase().contains(&query)
                        || r.description.to_lowercase().contains(&query))
            })
            .take(row_limit(limit))
            .cloned()
            .collect())
    }
}

pub struct FakeGroups {
    groups: Mutex<Vec<Group>>,
    members: Mutex<Vec<(Uuid, Uuid, CollaboratorRole)>>,
    deleted: Mutex<Vec<Uuid>>,
    set_member_role_calls: Mutex<Vec<(Uuid, Uuid, CollaboratorRole)>>,
    /// Forces the result of `delete_if_empty`, to simulate the group filling up between the use case's checks and the
    /// atomic delete.
    delete_if_empty_override: Mutex<Option<bool>>,
}

impl FakeGroups {
    pub fn new(groups: Vec<Group>) -> Self {
        Self {
            groups: Mutex::new(groups),
            members: Mutex::new(vec![]),
            deleted: Mutex::new(vec![]),
            set_member_role_calls: Mutex::new(vec![]),
            delete_if_empty_override: Mutex::new(None),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, id: Uuid) -> Option<Group> {
        find_in(&self.groups, |g| g.id == id)
    }

    pub fn has_member(&self, group_id: Uuid, user_id: Uuid, role: CollaboratorRole) -> bool {
        self.members
            .lock()
            .unwrap()
            .contains(&(group_id, user_id, role))
    }

    pub fn is_member(&self, group_id: Uuid, user_id: Uuid) -> bool {
        self.members
            .lock()
            .unwrap()
            .iter()
            .any(|(g, u, _)| *g == group_id && *u == user_id)
    }

    pub fn deleted_ids(&self) -> Vec<Uuid> {
        self.deleted.lock().unwrap().clone()
    }

    pub fn set_member_role_call_count(&self) -> usize {
        self.set_member_role_calls.lock().unwrap().len()
    }

    pub fn force_delete_if_empty(&self, result: bool) {
        *self.delete_if_empty_override.lock().unwrap() = Some(result);
    }

    /// Root first, `group_id` included.
    fn chain_within(groups: &[Group], group_id: Uuid) -> Vec<Group> {
        let mut chain = vec![];
        let mut current = groups.iter().find(|g| g.id == group_id).cloned();
        while let Some(g) = current {
            let parent = g.parent_group_id;
            chain.push(g);
            current = parent.and_then(|pid| groups.iter().find(|g| g.id == pid).cloned());
        }
        chain.reverse();
        chain
    }

    fn descendants_of(groups: &[Group], root_id: Uuid) -> Vec<Uuid> {
        let mut result = vec![];
        let mut stack = vec![root_id];
        while let Some(parent_id) = stack.pop() {
            for child in groups
                .iter()
                .filter(|g| g.parent_group_id == Some(parent_id))
            {
                result.push(child.id);
                stack.push(child.id);
            }
        }
        result
    }
}

#[async_trait]
impl GroupStorePort for FakeGroups {
    async fn create(&self, new_group: NewGroup) -> Result<Group, DomainError> {
        let group = Group {
            id: Uuid::new_v4(),
            parent_group_id: new_group.parent_group_id,
            name: new_group.name,
            description: new_group.description,
            created_by: Some(new_group.created_by),
            created_at: Utc::now(),
        };
        self.groups.lock().unwrap().push(group.clone());
        Ok(group)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Group>, DomainError> {
        Ok(find_in(&self.groups, |g| g.id == id))
    }

    async fn find_child_by_name(
        &self,
        parent_id: Option<Uuid>,
        name: &str,
    ) -> Result<Option<Group>, DomainError> {
        Ok(find_in(&self.groups, |g| {
            g.parent_group_id == parent_id && g.name == name
        }))
    }

    async fn list_children(&self, parent_id: Option<Uuid>) -> Result<Vec<Group>, DomainError> {
        Ok(filter_in(&self.groups, |g| g.parent_group_id == parent_id))
    }

    async fn ancestor_chain(&self, group_id: Uuid) -> Result<Vec<Group>, DomainError> {
        Ok(Self::chain_within(&self.groups.lock().unwrap(), group_id))
    }

    /// Groups where the user is a direct Maintainer plus all descendants, deduplicated. `path` joins the root-first ancestor
    /// names with `/`, like the real store.
    async fn list_writable_groups(&self, user_id: Uuid) -> Result<Vec<GroupWithPath>, DomainError> {
        let groups = self.groups.lock().unwrap().clone();
        let maintainer_root_ids: Vec<Uuid> = self
            .members
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, u, r)| *u == user_id && *r == CollaboratorRole::Maintainer)
            .map(|(g, _, _)| *g)
            .collect();

        let mut result: Vec<GroupWithPath> = vec![];
        let mut seen = HashSet::new();
        for root_id in maintainer_root_ids {
            let in_tree = std::iter::once(root_id).chain(Self::descendants_of(&groups, root_id));
            for group_id in in_tree {
                let Some(group) = groups.iter().find(|g| g.id == group_id) else {
                    continue;
                };
                if seen.insert(group_id) {
                    let path = Self::chain_within(&groups, group_id)
                        .iter()
                        .map(|g| g.name.as_str())
                        .collect::<Vec<_>>()
                        .join("/");
                    result.push(GroupWithPath {
                        group: group.clone(),
                        path,
                    });
                }
            }
        }
        Ok(result)
    }

    /// Groups with any direct role plus all descendants, since permissions inherit downward whatever the role.
    async fn list_member_group_ids(&self, user_id: Uuid) -> Result<Vec<Uuid>, DomainError> {
        let groups = self.groups.lock().unwrap().clone();
        let direct_ids: Vec<Uuid> = self
            .members
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, u, _)| *u == user_id)
            .map(|(g, _, _)| *g)
            .collect();

        let mut result = vec![];
        let mut seen = HashSet::new();
        for root_id in direct_ids {
            if seen.insert(root_id) {
                result.push(root_id);
            }
            for descendant_id in Self::descendants_of(&groups, root_id) {
                if seen.insert(descendant_id) {
                    result.push(descendant_id);
                }
            }
        }
        Ok(result)
    }

    async fn delete(&self, id: Uuid) -> Result<(), DomainError> {
        self.deleted.lock().unwrap().push(id);
        Ok(())
    }

    /// Only checks child groups. The repository half of "empty" is covered by the repository fakes rejecting first, and
    /// `force_delete_if_empty` simulates the race.
    async fn delete_if_empty(&self, id: Uuid) -> Result<bool, DomainError> {
        if let Some(forced) = *self.delete_if_empty_override.lock().unwrap() {
            if forced {
                self.deleted.lock().unwrap().push(id);
            }
            return Ok(forced);
        }
        let empty = !self
            .groups
            .lock()
            .unwrap()
            .iter()
            .any(|g| g.parent_group_id == Some(id));
        if empty {
            self.deleted.lock().unwrap().push(id);
        }
        Ok(empty)
    }
}

#[async_trait]
impl GroupMembershipPort for FakeGroups {
    async fn add_member(
        &self,
        group_id: Uuid,
        user_id: Uuid,
        role: CollaboratorRole,
    ) -> Result<(), DomainError> {
        self.members.lock().unwrap().push((group_id, user_id, role));
        Ok(())
    }

    async fn set_member_role(
        &self,
        group_id: Uuid,
        user_id: Uuid,
        role: CollaboratorRole,
    ) -> Result<(), DomainError> {
        self.set_member_role_calls
            .lock()
            .unwrap()
            .push((group_id, user_id, role));
        let mut members = self.members.lock().unwrap();
        let Some(m) = members
            .iter_mut()
            .find(|(g, u, _)| *g == group_id && *u == user_id)
        else {
            return Err(DomainError::NotFound("group member".to_string()));
        };
        m.2 = role;
        Ok(())
    }

    async fn remove_member(&self, group_id: Uuid, user_id: Uuid) -> Result<(), DomainError> {
        self.members
            .lock()
            .unwrap()
            .retain(|(g, u, _)| !(*g == group_id && *u == user_id));
        Ok(())
    }

    async fn list_members(&self, group_id: Uuid) -> Result<Vec<GroupMember>, DomainError> {
        Ok(self
            .members
            .lock()
            .unwrap()
            .iter()
            .filter(|(g, _, _)| *g == group_id)
            .map(|(g, u, r)| GroupMember {
                group_id: *g,
                user_id: *u,
                username: "someone".to_string(),
                role: *r,
                created_at: Utc::now(),
            })
            .collect())
    }

    async fn get_member_role(
        &self,
        group_id: Uuid,
        user_id: Uuid,
    ) -> Result<Option<CollaboratorRole>, DomainError> {
        Ok(self
            .members
            .lock()
            .unwrap()
            .iter()
            .find(|(g, u, _)| *g == group_id && *u == user_id)
            .map(|(_, _, r)| *r))
    }
}

pub struct FakeCollaborators {
    rows: Mutex<Vec<(Uuid, Uuid, CollaboratorRole)>>,
}

impl FakeCollaborators {
    pub fn new(rows: Vec<(Uuid, Uuid, CollaboratorRole)>) -> Self {
        Self {
            rows: Mutex::new(rows),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn snapshot(&self) -> Vec<(Uuid, Uuid, CollaboratorRole)> {
        self.rows.lock().unwrap().clone()
    }
}

#[async_trait]
impl RepositoryCollaboratorStorePort for FakeCollaborators {
    async fn add(
        &self,
        repository_id: Uuid,
        user_id: Uuid,
        role: CollaboratorRole,
    ) -> Result<(), DomainError> {
        let mut rows = self.rows.lock().unwrap();
        if rows
            .iter()
            .any(|(r, u, _)| *r == repository_id && *u == user_id)
        {
            return Err(DomainError::Conflict("already a collaborator".to_string()));
        }
        rows.push((repository_id, user_id, role));
        Ok(())
    }

    async fn set_role(
        &self,
        repository_id: Uuid,
        user_id: Uuid,
        role: CollaboratorRole,
    ) -> Result<(), DomainError> {
        let mut rows = self.rows.lock().unwrap();
        let Some(row) = rows
            .iter_mut()
            .find(|(r, u, _)| *r == repository_id && *u == user_id)
        else {
            return Err(DomainError::NotFound("collaborator".to_string()));
        };
        row.2 = role;
        Ok(())
    }

    /// Doesn't fail if the pair doesn't exist.
    async fn remove(&self, repository_id: Uuid, user_id: Uuid) -> Result<(), DomainError> {
        self.rows
            .lock()
            .unwrap()
            .retain(|(r, u, _)| !(*r == repository_id && *u == user_id));
        Ok(())
    }

    async fn list_for_repository(
        &self,
        repository_id: Uuid,
    ) -> Result<Vec<RepositoryCollaborator>, DomainError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(r, _, _)| *r == repository_id)
            .map(|(r, u, role)| RepositoryCollaborator {
                repository_id: *r,
                user_id: *u,
                username: "someone".to_string(),
                role: *role,
                created_at: Utc::now(),
            })
            .collect())
    }

    async fn get_role(
        &self,
        repository_id: Uuid,
        user_id: Uuid,
    ) -> Result<Option<CollaboratorRole>, DomainError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .find(|(r, u, _)| *r == repository_id && *u == user_id)
            .map(|(_, _, role)| *role))
    }

    async fn list_repositories_for_collaborator(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<Uuid>, DomainError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, u, _)| *u == user_id)
            .map(|(r, _, _)| *r)
            .collect())
    }
}

/// Holds one `RepositorySettings` and one CI variable set. Rows come back with the `repository_id` that was asked for,
/// not the one the fake was built with.
pub struct FakeRepositorySettings {
    settings: Mutex<RepositorySettings>,
    ci_variables: Mutex<Vec<(CiVariable, String)>>,
}

impl FakeRepositorySettings {
    pub fn new(settings: RepositorySettings) -> Self {
        Self {
            settings: Mutex::new(settings),
            ci_variables: Mutex::new(vec![]),
        }
    }
}

#[async_trait]
impl RepositorySettingsStorePort for FakeRepositorySettings {
    async fn get_or_create_default(
        &self,
        repository_id: Uuid,
    ) -> Result<RepositorySettings, DomainError> {
        Ok(RepositorySettings {
            repository_id,
            ..self.settings.lock().unwrap().clone()
        })
    }

    async fn update(
        &self,
        repository_id: Uuid,
        update: RepositorySettingsUpdate,
    ) -> Result<RepositorySettings, DomainError> {
        let mut settings = self.settings.lock().unwrap();
        if let Some(pipeline_file_path) = update.pipeline_file_path {
            settings.pipeline_file_path = pipeline_file_path;
        }
        if let Some(ci_enabled) = update.ci_enabled {
            settings.ci_enabled = ci_enabled;
        }
        if let Some(required_approvals) = update.required_approvals {
            settings.required_approvals = required_approvals;
        }
        if let Some(pipeline_must_succeed) = update.pipeline_must_succeed {
            settings.pipeline_must_succeed = pipeline_must_succeed;
        }
        if let Some(default_merge_method) = update.default_merge_method {
            settings.default_merge_method = default_merge_method;
        }
        Ok(RepositorySettings {
            repository_id,
            ..settings.clone()
        })
    }

    async fn list_ci_variables(&self, repository_id: Uuid) -> Result<Vec<CiVariable>, DomainError> {
        let mut variables: Vec<CiVariable> = self
            .ci_variables
            .lock()
            .unwrap()
            .iter()
            .filter(|(v, _)| v.repository_id == repository_id)
            .map(|(v, _)| v.clone())
            .collect();
        variables.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(variables)
    }

    async fn set_ci_variable(
        &self,
        new_variable: NewCiVariable,
    ) -> Result<CiVariable, DomainError> {
        let mut variables = self.ci_variables.lock().unwrap();
        if let Some(existing) = variables.iter_mut().find(|(v, _)| {
            v.repository_id == new_variable.repository_id && v.key == new_variable.key
        }) {
            if existing.0.masked && !new_variable.masked {
                return Err(DomainError::Conflict(
                    "a secret already has this name".to_string(),
                ));
            }
            existing.0.masked = new_variable.masked;
            existing.0.protected = new_variable.protected.unwrap_or(existing.0.protected);
            existing.1 = new_variable.plaintext_value;
            return Ok(existing.0.clone());
        }
        let variable = CiVariable {
            id: Uuid::new_v4(),
            repository_id: new_variable.repository_id,
            key: new_variable.key,
            masked: new_variable.masked,
            protected: new_variable.protected.unwrap_or(true),
        };
        variables.push((variable.clone(), new_variable.plaintext_value));
        Ok(variable)
    }

    async fn delete_ci_variable(&self, id: Uuid, repository_id: Uuid) -> Result<(), DomainError> {
        let mut variables = self.ci_variables.lock().unwrap();
        let before = variables.len();
        variables.retain(|(v, _)| !(v.id == id && v.repository_id == repository_id));
        if variables.len() == before {
            return Err(DomainError::NotFound("ci variable".to_string()));
        }
        Ok(())
    }

    async fn set_ci_secret(
        &self,
        repository_id: Uuid,
        key: &str,
        plaintext_value: &str,
        protected: Option<bool>,
    ) -> Result<CiVariable, DomainError> {
        if !filter_in(&self.ci_variables, |(v, _)| {
            v.repository_id == repository_id && v.key == key && !v.masked
        })
        .is_empty()
        {
            return Err(DomainError::Conflict(
                "a plain variable already has this name".to_string(),
            ));
        }
        self.set_ci_variable(NewCiVariable {
            repository_id,
            key: key.to_string(),
            plaintext_value: plaintext_value.to_string(),
            masked: true,
            protected,
        })
        .await
    }

    async fn set_ci_variable_protection(
        &self,
        id: Uuid,
        repository_id: Uuid,
        protected: bool,
    ) -> Result<CiVariable, DomainError> {
        let mut variables = self.ci_variables.lock().unwrap();
        let (variable, _) = variables
            .iter_mut()
            .find(|(v, _)| v.id == id && v.repository_id == repository_id)
            .ok_or_else(|| DomainError::NotFound("ci variable".to_string()))?;
        variable.protected = protected;
        Ok(variable.clone())
    }

    async fn delete_ci_secret(&self, repository_id: Uuid, key: &str) -> Result<(), DomainError> {
        let mut variables = self.ci_variables.lock().unwrap();
        let before = variables.len();
        variables.retain(|(v, _)| !(v.repository_id == repository_id && v.key == key && v.masked));
        if variables.len() == before {
            return Err(DomainError::NotFound("ci secret".to_string()));
        }
        Ok(())
    }

    async fn resolve_ci_variables_plaintext(
        &self,
        repository_id: Uuid,
    ) -> Result<BTreeMap<String, String>, DomainError> {
        Ok(self
            .ci_variables
            .lock()
            .unwrap()
            .iter()
            .filter(|(v, _)| v.repository_id == repository_id)
            .map(|(v, plaintext)| (v.key.clone(), plaintext.clone()))
            .collect())
    }
}

#[derive(Default)]
pub struct FakeProtectedBranches {
    rules: Mutex<Vec<ProtectedBranch>>,
}

#[async_trait]
impl ProtectedBranchStorePort for FakeProtectedBranches {
    async fn list_for_repository(
        &self,
        repository_id: Uuid,
    ) -> Result<Vec<ProtectedBranch>, DomainError> {
        Ok(filter_in(&self.rules, |r| r.repository_id == repository_id))
    }

    async fn create(&self, new: NewProtectedBranch) -> Result<ProtectedBranch, DomainError> {
        let mut rules = self.rules.lock().unwrap();
        if rules
            .iter()
            .any(|r| r.repository_id == new.repository_id && r.pattern == new.pattern)
        {
            return Err(DomainError::Conflict("already protected".to_string()));
        }
        let rule = ProtectedBranch {
            id: Uuid::new_v4(),
            repository_id: new.repository_id,
            pattern: new.pattern,
            required_approvals: new.required_approvals,
            required_checks: new.required_checks,
            created_at: Utc::now(),
        };
        rules.push(rule.clone());
        Ok(rule)
    }

    async fn update(
        &self,
        repository_id: Uuid,
        id: Uuid,
        update: ProtectedBranchUpdate,
    ) -> Result<ProtectedBranch, DomainError> {
        let mut rules = self.rules.lock().unwrap();
        let rule = rules
            .iter_mut()
            .find(|r| r.id == id && r.repository_id == repository_id)
            .ok_or_else(|| DomainError::NotFound("protected branch".to_string()))?;
        if let Some(required_approvals) = update.required_approvals {
            rule.required_approvals = required_approvals;
        }
        if let Some(required_checks) = update.required_checks {
            rule.required_checks = required_checks;
        }
        Ok(rule.clone())
    }

    async fn delete(&self, repository_id: Uuid, id: Uuid) -> Result<(), DomainError> {
        let mut rules = self.rules.lock().unwrap();
        let before = rules.len();
        rules.retain(|r| !(r.id == id && r.repository_id == repository_id));
        if rules.len() == before {
            return Err(DomainError::NotFound("protected branch".to_string()));
        }
        Ok(())
    }
}
