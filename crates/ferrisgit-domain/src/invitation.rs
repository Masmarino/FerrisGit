use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::error::DomainError;
use crate::language::Language;

/// A consumed activation token: the account it activates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    pub user_id: Uuid,
    pub expires_at: DateTime<Utc>,
}

/// Pending activation links of invited users. Only the token hash is stored.
#[async_trait]
pub trait UserInvitationPort: Send + Sync {
    /// Replaces the user's invitation, if any: one live invitation per user.
    async fn replace(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<(), DomainError>;
    /// Gives the user's existing invitation a new token and expiry, expired or not. Returns `false` if there is none: unlike
    /// `replace` it never creates one, so a resend racing an activation can't revive an invitation on an active account.
    async fn renew(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<bool, DomainError>;
    /// Single use: returns the invitation only if the token exists and hasn't expired, and deletes it.
    async fn consume(&self, token_hash: &str) -> Result<Option<Invitation>, DomainError>;
    /// Pending invitations for these users, expired ones included, as (user, expiry).
    async fn expiries(&self, user_ids: &[Uuid]) -> Result<Vec<(Uuid, DateTime<Utc>)>, DomainError>;
}

/// An account nobody has activated yet: it still has a pending invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAccount {
    pub user_id: Uuid,
    pub username: String,
    pub email: String,
    pub created_at: DateTime<Utc>,
    /// When the link in the last mail expires. From then on the account is due a reminder.
    pub link_expires_at: DateTime<Utc>,
    /// The language of its mails: the one it chose, else the one of its invitation or registration.
    pub language: Option<Language>,
}

/// What the clean-up of unactivated accounts needs: who is still waiting, and a way to remove them.
#[async_trait]
pub trait PendingAccountPort: Send + Sync {
    /// Every account with a pending invitation (expired or not), oldest first.
    async fn list(&self) -> Result<Vec<PendingAccount>, DomainError>;
    /// Deletes the account and, with it, its invitation. Returns `false` if it was activated since `list`: the
    /// invitation is what marks an account as not activated, so an active account is never touched.
    async fn delete(&self, user_id: Uuid) -> Result<bool, DomainError>;
}
