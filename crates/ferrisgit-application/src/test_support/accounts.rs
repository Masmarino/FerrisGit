use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::invitation::{
    Invitation, PendingAccount, PendingAccountPort, UserInvitationPort,
};
use ferrisgit_domain::language::Language;
use ferrisgit_domain::password_reset::{PasswordReset, PasswordResetPort};
use ferrisgit_domain::registration::RegistrationSettingsPort;
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::user::{NewUser, User, UserRepositoryPort};
use uuid::Uuid;

use super::repositories::FakeRepositories;
use super::{filter_in, find_in, row_limit};

pub struct FakeUsers {
    users: Mutex<Vec<User>>,
    token_epochs: Mutex<HashMap<Uuid, i32>>,
    languages: Mutex<HashMap<Uuid, Language>>,
    last_languages: Mutex<HashMap<Uuid, Language>>,
    fail_next_password_update: Mutex<bool>,
    /// An admin with a pending invitation or reset doesn't count, they can't sign in.
    invitations: Option<Arc<FakeInvitations>>,
    password_resets: Option<Arc<FakePasswordResets>>,
    repositories: Option<Arc<FakeRepositories>>,
}

impl FakeUsers {
    pub fn new(users: Vec<User>) -> Self {
        Self {
            users: Mutex::new(users),
            token_epochs: Mutex::new(HashMap::new()),
            languages: Mutex::new(HashMap::new()),
            last_languages: Mutex::new(HashMap::new()),
            fail_next_password_update: Mutex::new(false),
            invitations: None,
            password_resets: None,
            repositories: None,
        }
    }

    pub fn with_invitations(mut self, invitations: Arc<FakeInvitations>) -> Self {
        self.invitations = Some(invitations);
        self
    }

    pub fn with_password_resets(mut self, password_resets: Arc<FakePasswordResets>) -> Self {
        self.password_resets = Some(password_resets);
        self
    }

    pub fn with_repositories(mut self, repositories: Arc<FakeRepositories>) -> Self {
        self.repositories = Some(repositories);
        self
    }

    /// Admins who can sign in: flag set, no invitation or reset pending.
    fn active_admin_ids(&self, users: &[User]) -> Vec<Uuid> {
        let mut pending: Vec<Uuid> = self
            .invitations
            .as_ref()
            .map(|i| i.snapshot().into_iter().map(|(id, _, _)| id).collect())
            .unwrap_or_default();
        pending.extend(
            self.password_resets
                .as_ref()
                .map(|r| {
                    r.snapshot()
                        .into_iter()
                        .map(|(id, _, _)| id)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
        );
        let mut ids: Vec<Uuid> = users
            .iter()
            .filter(|u| u.is_admin && !pending.contains(&u.id))
            .map(|u| u.id)
            .collect();
        ids.sort();
        ids
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn fail_next_password_update(&self) {
        *self.fail_next_password_update.lock().unwrap() = true;
    }

    pub fn get(&self, id: Uuid) -> Option<User> {
        find_in(&self.users, |u| u.id == id)
    }

    pub fn snapshot(&self) -> Vec<User> {
        self.users.lock().unwrap().clone()
    }

    pub fn token_epoch_of(&self, user_id: Uuid) -> i32 {
        *self
            .token_epochs
            .lock()
            .unwrap()
            .get(&user_id)
            .unwrap_or(&0)
    }
}

#[async_trait]
impl UserRepositoryPort for FakeUsers {
    async fn find_by_username(&self, username: &str) -> Result<Option<User>, DomainError> {
        Ok(find_in(&self.users, |u| u.username == username))
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<User>, DomainError> {
        Ok(find_in(&self.users, |u| u.id == id))
    }

    async fn create(&self, new_user: NewUser) -> Result<User, DomainError> {
        let user = User {
            id: Uuid::new_v4(),
            username: new_user.username,
            email: new_user.email,
            password_hash: new_user.password_hash,
            is_admin: new_user.is_admin,
            created_at: Utc::now(),
        };
        self.users.lock().unwrap().push(user.clone());
        Ok(user)
    }

    async fn count(&self) -> Result<i64, DomainError> {
        Ok(self.users.lock().unwrap().len() as i64)
    }

    async fn language(&self, user_id: Uuid) -> Result<Option<Language>, DomainError> {
        if find_in(&self.users, |u| u.id == user_id).is_none() {
            return Err(DomainError::NotFound("user".to_string()));
        }
        Ok(self.languages.lock().unwrap().get(&user_id).copied())
    }

    async fn set_language(
        &self,
        user_id: Uuid,
        language: Option<Language>,
    ) -> Result<(), DomainError> {
        if find_in(&self.users, |u| u.id == user_id).is_none() {
            return Err(DomainError::NotFound("user".to_string()));
        }
        let mut languages = self.languages.lock().unwrap();
        match language {
            Some(language) => languages.insert(user_id, language),
            None => languages.remove(&user_id),
        };
        Ok(())
    }

    async fn last_language(&self, user_id: Uuid) -> Result<Option<Language>, DomainError> {
        Ok(self.last_languages.lock().unwrap().get(&user_id).copied())
    }

    async fn set_last_language(
        &self,
        user_id: Uuid,
        language: Language,
    ) -> Result<(), DomainError> {
        self.last_languages
            .lock()
            .unwrap()
            .insert(user_id, language);
        Ok(())
    }

    async fn update_email(&self, user_id: Uuid, email: String) -> Result<User, DomainError> {
        let mut users = self.users.lock().unwrap();
        let user = users
            .iter_mut()
            .find(|u| u.id == user_id)
            .ok_or_else(|| DomainError::NotFound("user".to_string()))?;
        user.email = email;
        Ok(user.clone())
    }

    async fn update_password_hash(
        &self,
        user_id: Uuid,
        password_hash: String,
    ) -> Result<(), DomainError> {
        if std::mem::take(&mut *self.fail_next_password_update.lock().unwrap()) {
            return Err(DomainError::Infrastructure(
                "password update failed".to_string(),
            ));
        }
        let mut users = self.users.lock().unwrap();
        let user = users
            .iter_mut()
            .find(|u| u.id == user_id)
            .ok_or_else(|| DomainError::NotFound("user".to_string()))?;
        user.password_hash = password_hash;
        Ok(())
    }

    async fn set_username_and_password_hash(
        &self,
        user_id: Uuid,
        username: String,
        password_hash: String,
    ) -> Result<(), DomainError> {
        if std::mem::take(&mut *self.fail_next_password_update.lock().unwrap()) {
            return Err(DomainError::Infrastructure(
                "password update failed".to_string(),
            ));
        }
        let mut users = self.users.lock().unwrap();
        if users
            .iter()
            .any(|u| u.id != user_id && u.username.eq_ignore_ascii_case(&username))
        {
            return Err(DomainError::Conflict("username already taken".to_string()));
        }
        let user = users
            .iter_mut()
            .find(|u| u.id == user_id)
            .ok_or_else(|| DomainError::NotFound("user".to_string()))?;
        user.username = username;
        user.password_hash = password_hash;
        Ok(())
    }

    async fn count_admins(&self) -> Result<i64, DomainError> {
        Ok(self.active_admin_ids(&self.users.lock().unwrap()).len() as i64)
    }

    /// The last-admin floor is enforced under the one mutex, as the real adapter does with row locks.
    async fn set_admin(&self, user_id: Uuid, is_admin: bool) -> Result<(), DomainError> {
        let mut users = self.users.lock().unwrap();
        if !is_admin && self.active_admin_ids(&users) == [user_id] {
            return Err(DomainError::Conflict(
                "cannot remove the last administrator".to_string(),
            ));
        }
        let user = users
            .iter_mut()
            .find(|u| u.id == user_id)
            .ok_or_else(|| DomainError::NotFound("user".to_string()))?;
        user.is_admin = is_admin;
        Ok(())
    }

    /// Checks `heir_id == user_id`, `NotFound` and the last-admin floor before changing anything. The group Maintainer
    /// rule is only tested against Postgres, this fake knows no groups.
    async fn delete(&self, user_id: Uuid, heir_id: Uuid) -> Result<Vec<Repository>, DomainError> {
        if heir_id == user_id {
            return Err(DomainError::Validation(
                "a deleted user's group repositories cannot go to that same user".to_string(),
            ));
        }
        let mut users = self.users.lock().unwrap();
        if !users.iter().any(|u| u.id == user_id) {
            return Err(DomainError::NotFound("user".to_string()));
        }
        if self.active_admin_ids(&users) == [user_id] {
            return Err(DomainError::Conflict(
                "cannot remove the last administrator".to_string(),
            ));
        }
        let deleted = self
            .repositories
            .as_ref()
            .map(|r| r.remove_owned_by(user_id, heir_id))
            .unwrap_or_default();
        users.retain(|u| u.id != user_id);
        Ok(deleted)
    }

    /// Substring match, not full-text: no negation or ranking.
    async fn search(&self, query: &str, limit: i64) -> Result<Vec<User>, DomainError> {
        let query = query.to_lowercase();
        Ok(self
            .users
            .lock()
            .unwrap()
            .iter()
            .filter(|u| u.username.to_lowercase().contains(&query))
            .take(row_limit(limit))
            .cloned()
            .collect())
    }

    /// `to_lowercase` folds all of Unicode, unlike Postgres `lower()`, so DB tests of the real adapter should stick to
    /// ASCII case pairs.
    async fn find_by_username_ignore_case(
        &self,
        username: &str,
    ) -> Result<Option<User>, DomainError> {
        Ok(find_in(&self.users, |u| {
            u.username.to_lowercase() == username.to_lowercase()
        }))
    }

    async fn find_by_email_ignore_case(&self, email: &str) -> Result<Option<User>, DomainError> {
        Ok(find_in(&self.users, |u| {
            u.email.to_lowercase() == email.to_lowercase()
        }))
    }

    async fn list(&self, limit: i64) -> Result<Vec<User>, DomainError> {
        let mut users = self.users.lock().unwrap().clone();
        users.sort_by_key(|u| (u.created_at, u.id));
        users.truncate(row_limit(limit));
        Ok(users)
    }

    async fn get_token_epoch(&self, user_id: Uuid) -> Result<i32, DomainError> {
        Ok(self.token_epoch_of(user_id))
    }

    async fn bump_token_epoch(&self, user_id: Uuid) -> Result<(), DomainError> {
        *self
            .token_epochs
            .lock()
            .unwrap()
            .entry(user_id)
            .or_insert(0) += 1;
        Ok(())
    }
}

/// One expiring token row per user, shared by both token fakes below: `(user, token hash, expiry)`.
#[derive(Default)]
struct TokenRows(Mutex<Vec<(Uuid, String, DateTime<Utc>)>>);

impl TokenRows {
    /// Replaces the user's row whatever its expiry.
    fn insert(&self, user_id: Uuid, token_hash: &str, expires_at: DateTime<Utc>) {
        let mut rows = self.0.lock().unwrap();
        rows.retain(|(id, _, _)| *id != user_id);
        rows.push((user_id, token_hash.to_string(), expires_at));
    }

    fn remove(&self, user_id: Uuid) {
        self.0.lock().unwrap().retain(|(id, _, _)| *id != user_id);
    }

    fn snapshot(&self) -> Vec<(Uuid, String, DateTime<Utc>)> {
        self.0.lock().unwrap().clone()
    }

    fn row_of(&self, user_id: Uuid) -> Option<(String, DateTime<Utc>)> {
        find_in(&self.0, |(id, _, _)| *id == user_id)
            .map(|(_, hash, expires_at)| (hash, expires_at))
    }

    /// Deletes and returns the row of an unexpired token. An expired row stays and is never consumed.
    fn consume(&self, token_hash: &str) -> Option<(Uuid, DateTime<Utc>)> {
        let mut rows = self.0.lock().unwrap();
        let position = rows
            .iter()
            .position(|(_, hash, expires_at)| hash == token_hash && *expires_at > Utc::now())?;
        let (user_id, _, expires_at) = rows.remove(position);
        Some((user_id, expires_at))
    }
}

/// In-memory `UserInvitationPort`, like the real store: one row per user, and `consume` deletes atomically and only if
/// not expired.
#[derive(Default)]
pub struct FakeInvitations {
    rows: TokenRows,
}

impl FakeInvitations {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeds a row as is, for example already expired.
    pub fn insert(&self, user_id: Uuid, token_hash: &str, expires_at: DateTime<Utc>) {
        self.rows.insert(user_id, token_hash, expires_at);
    }

    /// Drops the user's row, as an activation would, to simulate that race.
    pub fn remove(&self, user_id: Uuid) {
        self.rows.remove(user_id);
    }

    pub fn snapshot(&self) -> Vec<(Uuid, String, DateTime<Utc>)> {
        self.rows.snapshot()
    }

    pub fn row_of(&self, user_id: Uuid) -> Option<(String, DateTime<Utc>)> {
        self.rows.row_of(user_id)
    }
}

#[async_trait]
impl UserInvitationPort for FakeInvitations {
    async fn replace(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.insert(user_id, token_hash, expires_at);
        Ok(())
    }

    async fn renew(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<bool, DomainError> {
        let mut rows = self.rows.0.lock().unwrap();
        let Some(row) = rows.iter_mut().find(|(id, _, _)| *id == user_id) else {
            return Ok(false);
        };
        *row = (user_id, token_hash.to_string(), expires_at);
        Ok(true)
    }

    async fn consume(&self, token_hash: &str) -> Result<Option<Invitation>, DomainError> {
        Ok(self
            .rows
            .consume(token_hash)
            .map(|(user_id, expires_at)| Invitation {
                user_id,
                expires_at,
            }))
    }

    async fn expiries(&self, user_ids: &[Uuid]) -> Result<Vec<(Uuid, DateTime<Utc>)>, DomainError> {
        Ok(filter_in(&self.rows.0, |(id, _, _)| user_ids.contains(id))
            .into_iter()
            .map(|(id, _, expires_at)| (id, expires_at))
            .collect())
    }
}

/// In-memory `PasswordResetPort`, like `FakeInvitations`: one row per user, and `consume` deletes atomically and only if
/// not expired.
#[derive(Default)]
pub struct FakePasswordResets {
    rows: TokenRows,
}

impl FakePasswordResets {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeds a row as is, for example already expired.
    pub fn insert(&self, user_id: Uuid, token_hash: &str, expires_at: DateTime<Utc>) {
        self.rows.insert(user_id, token_hash, expires_at);
    }

    pub fn snapshot(&self) -> Vec<(Uuid, String, DateTime<Utc>)> {
        self.rows.snapshot()
    }

    pub fn row_of(&self, user_id: Uuid) -> Option<(String, DateTime<Utc>)> {
        self.rows.row_of(user_id)
    }
}

#[async_trait]
impl PasswordResetPort for FakePasswordResets {
    async fn replace(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.insert(user_id, token_hash, expires_at);
        Ok(())
    }

    async fn consume(&self, token_hash: &str) -> Result<Option<PasswordReset>, DomainError> {
        Ok(self
            .rows
            .consume(token_hash)
            .map(|(user_id, expires_at)| PasswordReset {
                user_id,
                expires_at,
            }))
    }

    /// Any row counts, expired or not, like the SQL `EXISTS`.
    async fn is_pending(&self, user_id: Uuid) -> Result<bool, DomainError> {
        Ok(self.row_of(user_id).is_some())
    }

    /// Like `INSERT ... ON CONFLICT DO NOTHING`: never overwrites a row the user already has.
    async fn restore(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<bool, DomainError> {
        let mut rows = self.rows.0.lock().unwrap();
        if rows
            .iter()
            .any(|(id, hash, _)| *id == user_id || hash == token_hash)
        {
            return Ok(false);
        }
        rows.push((user_id, token_hash.to_string(), expires_at));
        Ok(true)
    }
}

pub struct FakeRegistration(Mutex<bool>);

impl FakeRegistration {
    pub fn new(enabled: bool) -> Self {
        Self(Mutex::new(enabled))
    }
}

#[async_trait]
impl RegistrationSettingsPort for FakeRegistration {
    async fn is_enabled(&self) -> Result<bool, DomainError> {
        Ok(*self.0.lock().unwrap())
    }

    async fn set_enabled(&self, enabled: bool) -> Result<(), DomainError> {
        *self.0.lock().unwrap() = enabled;
        Ok(())
    }
}

/// The accounts waiting for their activation. Like the real store it joins the accounts to their invitations: one
/// without an invitation row is active and is not listed, and the link expiry is the invitation's.
pub struct FakePendingAccounts {
    accounts: Mutex<Vec<PendingAccount>>,
    invitations: Arc<FakeInvitations>,
    deleted: Mutex<Vec<Uuid>>,
    refuse_delete_of: Mutex<Vec<Uuid>>,
    activated_before_delete: Mutex<Vec<Uuid>>,
}

impl FakePendingAccounts {
    pub fn new(accounts: Vec<PendingAccount>, invitations: Arc<FakeInvitations>) -> Self {
        Self {
            accounts: Mutex::new(accounts),
            invitations,
            deleted: Mutex::new(Vec::new()),
            refuse_delete_of: Mutex::new(Vec::new()),
            activated_before_delete: Mutex::new(Vec::new()),
        }
    }

    /// Deleting this account fails, as a database error would.
    pub fn refuse_to_delete(&self, user_id: Uuid) {
        self.refuse_delete_of.lock().unwrap().push(user_id);
    }

    /// The account gets activated between `list` and `delete`.
    pub fn activate_before_delete(&self, user_id: Uuid) {
        self.activated_before_delete.lock().unwrap().push(user_id);
    }

    pub fn deleted(&self) -> Vec<Uuid> {
        self.deleted.lock().unwrap().clone()
    }
}

#[async_trait]
impl PendingAccountPort for FakePendingAccounts {
    async fn list(&self) -> Result<Vec<PendingAccount>, DomainError> {
        let mut pending: Vec<PendingAccount> = self
            .accounts
            .lock()
            .unwrap()
            .iter()
            .filter_map(|account| {
                let (_, link_expires_at) = self.invitations.row_of(account.user_id)?;
                Some(PendingAccount {
                    link_expires_at,
                    ..account.clone()
                })
            })
            .collect();
        pending.sort_by_key(|account| account.created_at);
        Ok(pending)
    }

    async fn delete(&self, user_id: Uuid) -> Result<bool, DomainError> {
        if self.refuse_delete_of.lock().unwrap().contains(&user_id) {
            return Err(DomainError::Infrastructure("cannot delete".to_string()));
        }
        if self
            .activated_before_delete
            .lock()
            .unwrap()
            .contains(&user_id)
        {
            return Ok(false);
        }
        self.accounts
            .lock()
            .unwrap()
            .retain(|a| a.user_id != user_id);
        self.invitations.remove(user_id);
        self.deleted.lock().unwrap().push(user_id);
        Ok(true)
    }
}
