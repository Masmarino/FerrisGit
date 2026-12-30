use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::Utc;
use ferrisgit_domain::access_token::{
    AccessToken, AccessTokenRepositoryPort, DeviceAuthorization, DeviceAuthorizationPort,
    DeviceAuthorizationStatus, DevicePoll, NewAccessToken, NewDeviceAuthorization,
};
use ferrisgit_domain::api_token::{ApiToken, ApiTokenRepositoryPort, NewApiToken};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::mfa::{BackupCodePort, TotpCredential, TotpCredentialPort};
use ferrisgit_domain::user::PasswordHasherPort;
use ferrisgit_domain::webauthn::{StoredPasskey, WebauthnCredentialPort};
use uuid::Uuid;

use super::{filter_in, find_in, update_in};

pub struct FakeApiTokens {
    tokens: Mutex<Vec<ApiToken>>,
}

impl FakeApiTokens {
    pub fn new(tokens: Vec<ApiToken>) -> Self {
        Self {
            tokens: Mutex::new(tokens),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn snapshot(&self) -> Vec<ApiToken> {
        self.tokens.lock().unwrap().clone()
    }
}

impl Default for FakeApiTokens {
    fn default() -> Self {
        Self::empty()
    }
}

#[async_trait]
impl ApiTokenRepositoryPort for FakeApiTokens {
    async fn create(&self, new_token: NewApiToken) -> Result<ApiToken, DomainError> {
        let token = ApiToken {
            id: Uuid::new_v4(),
            user_id: new_token.user_id,
            name: new_token.name,
            token_hash: new_token.token_hash,
            created_at: Utc::now(),
            last_used_at: None,
        };
        self.tokens.lock().unwrap().push(token.clone());
        Ok(token)
    }

    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<ApiToken>, DomainError> {
        let mut tokens: Vec<ApiToken> = filter_in(&self.tokens, |t| t.user_id == user_id);
        tokens.sort_by_key(|t| Reverse(t.created_at));
        Ok(tokens)
    }

    async fn find_by_hash(&self, token_hash: &str) -> Result<Option<ApiToken>, DomainError> {
        Ok(find_in(&self.tokens, |t| t.token_hash == token_hash))
    }

    async fn revoke(&self, id: Uuid, user_id: Uuid) -> Result<(), DomainError> {
        let mut tokens = self.tokens.lock().unwrap();
        let before = tokens.len();
        tokens.retain(|t| !(t.id == id && t.user_id == user_id));
        if tokens.len() == before {
            return Err(DomainError::NotFound("api token".to_string()));
        }
        Ok(())
    }

    async fn revoke_all(&self, user_id: Uuid) -> Result<(), DomainError> {
        self.tokens.lock().unwrap().retain(|t| t.user_id != user_id);
        Ok(())
    }

    async fn touch_last_used(&self, id: Uuid) -> Result<(), DomainError> {
        update_in(
            &self.tokens,
            |t| t.id == id,
            |token| token.last_used_at = Some(Utc::now()),
        );
        Ok(())
    }
}

#[derive(Default)]
pub struct FakeAccessTokens {
    tokens: Mutex<Vec<AccessToken>>,
}

impl FakeAccessTokens {
    pub fn new(tokens: Vec<AccessToken>) -> Self {
        Self {
            tokens: Mutex::new(tokens),
        }
    }

    pub fn snapshot(&self) -> Vec<AccessToken> {
        self.tokens.lock().unwrap().clone()
    }
}

#[async_trait]
impl AccessTokenRepositoryPort for FakeAccessTokens {
    async fn create(&self, new_token: NewAccessToken) -> Result<AccessToken, DomainError> {
        let token = AccessToken {
            id: Uuid::new_v4(),
            user_id: new_token.user_id,
            name: new_token.name,
            token_hash: new_token.token_hash,
            scopes: new_token.scopes,
            expires_at: new_token.expires_at,
            created_at: Utc::now(),
            last_used_at: None,
        };
        self.tokens.lock().unwrap().push(token.clone());
        Ok(token)
    }

    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<AccessToken>, DomainError> {
        Ok(filter_in(&self.tokens, |t| t.user_id == user_id))
    }

    async fn find_by_hash(&self, token_hash: &str) -> Result<Option<AccessToken>, DomainError> {
        Ok(find_in(&self.tokens, |t| t.token_hash == token_hash))
    }

    async fn revoke(&self, id: Uuid, user_id: Uuid) -> Result<(), DomainError> {
        let mut tokens = self.tokens.lock().unwrap();
        let before = tokens.len();
        tokens.retain(|t| !(t.id == id && t.user_id == user_id));
        if tokens.len() == before {
            return Err(DomainError::NotFound("access token".to_string()));
        }
        Ok(())
    }

    async fn revoke_all(&self, user_id: Uuid) -> Result<(), DomainError> {
        self.tokens.lock().unwrap().retain(|t| t.user_id != user_id);
        Ok(())
    }

    async fn touch_last_used(&self, id: Uuid) -> Result<(), DomainError> {
        update_in(
            &self.tokens,
            |t| t.id == id,
            |token| token.last_used_at = Some(Utc::now()),
        );
        Ok(())
    }
}

/// Requests by device code hash. A collected one is removed, like the real store's DELETE.
#[derive(Default)]
pub struct FakeDeviceAuthorizations {
    requests: Mutex<Vec<(String, DeviceAuthorization)>>,
}

#[async_trait]
impl DeviceAuthorizationPort for FakeDeviceAuthorizations {
    async fn create(&self, new_request: NewDeviceAuthorization) -> Result<(), DomainError> {
        self.requests.lock().unwrap().push((
            new_request.device_code_hash,
            DeviceAuthorization {
                id: Uuid::new_v4(),
                user_code: new_request.user_code,
                client_name: new_request.client_name,
                scopes: new_request.scopes,
                token_lifetime_days: new_request.token_lifetime_days,
                status: DeviceAuthorizationStatus::Pending,
                user_id: None,
                created_at: Utc::now(),
                expires_at: new_request.expires_at,
            },
        ));
        Ok(())
    }

    async fn find_pending_by_user_code(
        &self,
        user_code: &str,
    ) -> Result<Option<DeviceAuthorization>, DomainError> {
        let requests = self.requests.lock().unwrap();
        Ok(requests
            .iter()
            .map(|(_, request)| request)
            .find(|r| {
                r.user_code == user_code
                    && r.status == DeviceAuthorizationStatus::Pending
                    && r.expires_at > Utc::now()
            })
            .cloned())
    }

    async fn approve(&self, user_code: &str, user_id: Uuid) -> Result<bool, DomainError> {
        let mut requests = self.requests.lock().unwrap();
        let found = requests
            .iter_mut()
            .map(|(_, r)| r)
            .find(|r| r.user_code == user_code && r.status == DeviceAuthorizationStatus::Pending);
        Ok(found
            .map(|r| {
                r.status = DeviceAuthorizationStatus::Approved;
                r.user_id = Some(user_id);
            })
            .is_some())
    }

    async fn deny(&self, user_code: &str) -> Result<bool, DomainError> {
        let mut requests = self.requests.lock().unwrap();
        let found = requests
            .iter_mut()
            .map(|(_, r)| r)
            .find(|r| r.user_code == user_code && r.status == DeviceAuthorizationStatus::Pending);
        Ok(found
            .map(|r| r.status = DeviceAuthorizationStatus::Denied)
            .is_some())
    }

    async fn poll(
        &self,
        device_code_hash: &str,
        _min_interval_seconds: i32,
    ) -> Result<DevicePoll, DomainError> {
        let mut requests = self.requests.lock().unwrap();
        let Some(at) = requests.iter().position(|(h, _)| h == device_code_hash) else {
            return Ok(DevicePoll::Expired);
        };
        Ok(match requests[at].1.status {
            DeviceAuthorizationStatus::Pending => DevicePoll::Pending,
            DeviceAuthorizationStatus::Denied => DevicePoll::Denied,
            DeviceAuthorizationStatus::Approved => DevicePoll::Approved(requests.remove(at).1),
        })
    }

    async fn delete_expired(&self) -> Result<(), DomainError> {
        self.requests
            .lock()
            .unwrap()
            .retain(|(_, r)| r.expires_at > Utc::now());
        Ok(())
    }
}

pub struct FakeHasher;

impl PasswordHasherPort for FakeHasher {
    fn hash(&self, plain: &str) -> Result<String, DomainError> {
        Ok(format!("hashed:{plain}"))
    }

    fn verify(&self, plain: &str, hash: &str) -> Result<bool, DomainError> {
        Ok(hash == format!("hashed:{plain}"))
    }
}

/// A `FakeHasher` that records the thread each `hash` ran on, to check hashing stays off the async runtime's threads.
#[derive(Default)]
pub struct ThreadRecordingHasher {
    threads: Mutex<Vec<std::thread::ThreadId>>,
}

impl ThreadRecordingHasher {
    pub fn hash_threads(&self) -> Vec<std::thread::ThreadId> {
        self.threads.lock().unwrap().clone()
    }
}

impl PasswordHasherPort for ThreadRecordingHasher {
    fn hash(&self, plain: &str) -> Result<String, DomainError> {
        self.threads
            .lock()
            .unwrap()
            .push(std::thread::current().id());
        Ok(format!("hashed:{plain}"))
    }

    fn verify(&self, plain: &str, hash: &str) -> Result<bool, DomainError> {
        Ok(hash == format!("hashed:{plain}"))
    }
}

/// In-memory `TotpCredentialPort`. `set_last_used_step` is a real compare-and-swap under the mutex, like the SQL
/// `UPDATE ... WHERE last_used_step IS NULL OR last_used_step < $step`.
#[derive(Default)]
pub struct FakeTotp {
    credentials: Mutex<HashMap<Uuid, TotpCredential>>,
}

impl FakeTotp {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn credential_of(&self, user_id: Uuid) -> Option<TotpCredential> {
        self.credentials.lock().unwrap().get(&user_id).cloned()
    }
}

#[async_trait]
impl TotpCredentialPort for FakeTotp {
    async fn get(&self, user_id: Uuid) -> Result<Option<TotpCredential>, DomainError> {
        Ok(self.credential_of(user_id))
    }

    /// Like `ON CONFLICT ... DO UPDATE ... WHERE confirmed = false`: never overwrites a confirmed row.
    async fn upsert(&self, credential: &TotpCredential) -> Result<bool, DomainError> {
        let mut credentials = self.credentials.lock().unwrap();
        if credentials
            .get(&credential.user_id)
            .is_some_and(|existing| existing.confirmed)
        {
            return Ok(false);
        }
        credentials.insert(credential.user_id, credential.clone());
        Ok(true)
    }

    async fn set_last_used_step(&self, user_id: Uuid, step: i64) -> Result<bool, DomainError> {
        let mut credentials = self.credentials.lock().unwrap();
        let Some(credential) = credentials.get_mut(&user_id) else {
            return Ok(false);
        };
        if credential.last_used_step.is_some_and(|last| last >= step) {
            return Ok(false);
        }
        credential.last_used_step = Some(step);
        Ok(true)
    }

    /// Like the SQL `UPDATE ... WHERE confirmed = false AND last_used_step = $expected_step`.
    async fn confirm(&self, user_id: Uuid, expected_step: i64) -> Result<bool, DomainError> {
        let mut credentials = self.credentials.lock().unwrap();
        match credentials.get_mut(&user_id) {
            Some(credential)
                if !credential.confirmed && credential.last_used_step == Some(expected_step) =>
            {
                credential.confirmed = true;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn delete(&self, user_id: Uuid) -> Result<(), DomainError> {
        self.credentials.lock().unwrap().remove(&user_id);
        Ok(())
    }

    async fn confirmed_user_ids(&self, user_ids: &[Uuid]) -> Result<Vec<Uuid>, DomainError> {
        let credentials = self.credentials.lock().unwrap();
        Ok(user_ids
            .iter()
            .copied()
            .filter(|id| credentials.get(id).is_some_and(|c| c.confirmed))
            .collect())
    }
}

/// In-memory `WebauthnCredentialPort`, same rules as the real store: `credential_id` is unique across users and a
/// duplicate `insert` leaves the existing row alone, `delete` is scoped to the owner, `update_after_authentication`
/// stamps `last_used_at`, and `list_for_user` orders by `created_at` then `id`.
#[derive(Default)]
pub struct FakePasskeys {
    rows: Mutex<Vec<StoredPasskey>>,
}

impl FakePasskeys {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn of(&self, user_id: Uuid) -> Vec<StoredPasskey> {
        let mut rows: Vec<StoredPasskey> = filter_in(&self.rows, |row| row.user_id == user_id);
        rows.sort_by_key(|row| (row.created_at, row.id));
        rows
    }

    /// A stored passkey with no real authenticator behind it, for tests that just need "the user has one".
    pub fn seed(&self, user_id: Uuid, name: &str) -> StoredPasskey {
        let passkey = StoredPasskey {
            id: Uuid::new_v4(),
            user_id,
            name: name.to_string(),
            credential_id: Uuid::new_v4().as_bytes().to_vec(),
            passkey_json: "{}".to_string(),
            created_at: Utc::now(),
            last_used_at: None,
        };
        self.rows.lock().unwrap().push(passkey.clone());
        passkey
    }
}

#[async_trait]
impl WebauthnCredentialPort for FakePasskeys {
    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<StoredPasskey>, DomainError> {
        Ok(self.of(user_id))
    }

    async fn count_for_user(&self, user_id: Uuid) -> Result<i64, DomainError> {
        Ok(self.of(user_id).len() as i64)
    }

    async fn insert(&self, passkey: &StoredPasskey) -> Result<bool, DomainError> {
        let mut rows = self.rows.lock().unwrap();
        if rows
            .iter()
            .any(|row| row.credential_id == passkey.credential_id)
        {
            return Ok(false);
        }
        rows.push(passkey.clone());
        Ok(true)
    }

    async fn update_after_authentication(
        &self,
        id: Uuid,
        passkey_json: &str,
    ) -> Result<(), DomainError> {
        update_in(
            &self.rows,
            |row| row.id == id,
            |row| {
                row.passkey_json = passkey_json.to_string();
                row.last_used_at = Some(Utc::now());
            },
        );
        Ok(())
    }

    async fn delete(&self, id: Uuid, user_id: Uuid) -> Result<bool, DomainError> {
        let mut rows = self.rows.lock().unwrap();
        let before = rows.len();
        rows.retain(|row| !(row.id == id && row.user_id == user_id));
        Ok(rows.len() < before)
    }

    async fn delete_all_for_user(&self, user_id: Uuid) -> Result<(), DomainError> {
        self.rows
            .lock()
            .unwrap()
            .retain(|row| row.user_id != user_id);
        Ok(())
    }

    async fn user_ids_with_passkeys(&self, user_ids: &[Uuid]) -> Result<Vec<Uuid>, DomainError> {
        let rows = self.rows.lock().unwrap();
        Ok(user_ids
            .iter()
            .copied()
            .filter(|id| rows.iter().any(|row| row.user_id == *id))
            .collect())
    }
}

/// In-memory `BackupCodePort` over salted hashes like the real adapter: `try_consume` checks the plaintext against
/// every unused hash of the user and marks the match used, atomically.
#[derive(Default)]
pub struct FakeBackupCodes {
    by_user: Mutex<HashMap<Uuid, Vec<(String, bool)>>>,
}

impl FakeBackupCodes {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hashes_of(&self, user_id: Uuid) -> Vec<String> {
        self.by_user
            .lock()
            .unwrap()
            .get(&user_id)
            .map(|codes| codes.iter().map(|(hash, _)| hash.clone()).collect())
            .unwrap_or_default()
    }
}

#[async_trait]
impl BackupCodePort for FakeBackupCodes {
    async fn replace_all(&self, user_id: Uuid, code_hashes: &[String]) -> Result<(), DomainError> {
        self.by_user.lock().unwrap().insert(
            user_id,
            code_hashes
                .iter()
                .map(|hash| (hash.clone(), false))
                .collect(),
        );
        Ok(())
    }

    async fn try_consume(&self, user_id: Uuid, plaintext_code: &str) -> Result<bool, DomainError> {
        let mut by_user = self.by_user.lock().unwrap();
        let Some(codes) = by_user.get_mut(&user_id) else {
            return Ok(false);
        };
        let Some(entry) = codes.iter_mut().find(|(hash, used)| {
            !*used && crate::mfa_crypto::verify_backup_code(plaintext_code, hash)
        }) else {
            return Ok(false);
        };
        entry.1 = true;
        Ok(true)
    }

    async fn count_unused(&self, user_id: Uuid) -> Result<i64, DomainError> {
        Ok(self
            .by_user
            .lock()
            .unwrap()
            .get(&user_id)
            .map_or(0, |codes| codes.iter().filter(|(_, used)| !*used).count()) as i64)
    }

    async fn delete_all(&self, user_id: Uuid) -> Result<(), DomainError> {
        self.by_user.lock().unwrap().remove(&user_id);
        Ok(())
    }
}
