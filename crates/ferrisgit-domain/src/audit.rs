use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::DomainError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event_type")]
pub enum SecurityEvent {
    LoginFailed {
        username: String,
    },
    LoginSucceeded {
        user_id: Uuid,
    },
    GitAccessDenied {
        username: String,
        repository: String,
    },
    GitTokenInvalid {
        username: String,
    },
    MfaVerificationFailed {
        user_id: Uuid,
    },
    MfaEnrolled {
        user_id: Uuid,
    },
    MfaDisabled {
        user_id: Uuid,
    },
    MfaResetByAdmin {
        target_user_id: Uuid,
    },
    PasswordResetByAdmin {
        target_user_id: Uuid,
    },
    AdminGranted {
        target_user_id: Uuid,
    },
    AdminRevoked {
        target_user_id: Uuid,
    },
    /// The account row is gone by the time this is read, so the event keeps who it was and which personal repos went with it.
    UserDeletedByAdmin {
        target_user_id: Uuid,
        username: String,
        deleted_repositories: Vec<String>,
        /// The groups that had no other member, which the administrator now maintains.
        #[serde(default)]
        inherited_groups: Vec<String>,
    },
    PasskeyAdded {
        user_id: Uuid,
    },
    PasskeyDeleted {
        user_id: Uuid,
    },
    PasskeyVerificationFailed {
        user_id: Uuid,
    },
    /// The user signed out everywhere: every session of the account ended, this one included.
    SessionsRevoked {
        user_id: Uuid,
    },
    AccessTokenCreated {
        user_id: Uuid,
        token_id: Uuid,
    },
    AccessTokenRevoked {
        user_id: Uuid,
        token_id: Uuid,
    },
    /// A terminal was let in from the web interface, the second factor checked again.
    DeviceLoginApproved {
        user_id: Uuid,
    },
    GitTokenCreated {
        user_id: Uuid,
        token_id: Uuid,
    },
    GitTokenRevoked {
        user_id: Uuid,
        token_id: Uuid,
    },
    /// Whoever registered it is the actor, unless it used a registration token, which names nobody.
    RunnerRegistered {
        runner_id: Uuid,
        runner: String,
        /// `instance`, `group`, `repository` or `user`.
        scope: String,
        /// The owner of a personal runner.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_id: Option<Uuid>,
    },
    EmailChanged {
        user_id: Uuid,
    },
}

/// More than any username, a hundred times less than what a request can carry.
const MAX_GIVEN_NAME_CHARS: usize = 100;

pub const REFUSALS_KEPT_DAYS: i64 = 90;

impl SecurityEvent {
    /// The name given to a failed sign-in or Git access is kept as it came, and anyone can send one: cut, so that nobody
    /// fills the database with them.
    pub fn with_given_name_cut(mut self) -> Self {
        if let SecurityEvent::LoginFailed { username }
        | SecurityEvent::GitAccessDenied { username, .. }
        | SecurityEvent::GitTokenInvalid { username } = &mut self
            && let Some((end, _)) = username.char_indices().nth(MAX_GIVEN_NAME_CHARS)
        {
            username.truncate(end);
        }
        self
    }

    /// Every name `event_type` gives, for whoever filters the log: a new variant goes here too.
    pub const EVENT_TYPES: [&'static str; 23] = [
        "LoginFailed",
        "LoginSucceeded",
        "GitAccessDenied",
        "GitTokenInvalid",
        "MfaVerificationFailed",
        "MfaEnrolled",
        "MfaDisabled",
        "MfaResetByAdmin",
        "PasswordResetByAdmin",
        "AdminGranted",
        "AdminRevoked",
        "UserDeletedByAdmin",
        "PasskeyAdded",
        "PasskeyDeleted",
        "PasskeyVerificationFailed",
        "SessionsRevoked",
        "AccessTokenCreated",
        "AccessTokenRevoked",
        "DeviceLoginApproved",
        "GitTokenCreated",
        "GitTokenRevoked",
        "RunnerRegistered",
        "EmailChanged",
    ];

    /// Those that anyone can cause, without an account: they are kept for [`REFUSALS_KEPT_DAYS`], the others for good.
    pub const REFUSALS: [&'static str; 3] = ["LoginFailed", "GitAccessDenied", "GitTokenInvalid"];

    pub fn event_type(&self) -> &'static str {
        match self {
            SecurityEvent::LoginFailed { .. } => "LoginFailed",
            SecurityEvent::LoginSucceeded { .. } => "LoginSucceeded",
            SecurityEvent::GitAccessDenied { .. } => "GitAccessDenied",
            SecurityEvent::GitTokenInvalid { .. } => "GitTokenInvalid",
            SecurityEvent::MfaVerificationFailed { .. } => "MfaVerificationFailed",
            SecurityEvent::MfaEnrolled { .. } => "MfaEnrolled",
            SecurityEvent::MfaDisabled { .. } => "MfaDisabled",
            SecurityEvent::MfaResetByAdmin { .. } => "MfaResetByAdmin",
            SecurityEvent::PasswordResetByAdmin { .. } => "PasswordResetByAdmin",
            SecurityEvent::AdminGranted { .. } => "AdminGranted",
            SecurityEvent::AdminRevoked { .. } => "AdminRevoked",
            SecurityEvent::UserDeletedByAdmin { .. } => "UserDeletedByAdmin",
            SecurityEvent::PasskeyAdded { .. } => "PasskeyAdded",
            SecurityEvent::PasskeyDeleted { .. } => "PasskeyDeleted",
            SecurityEvent::PasskeyVerificationFailed { .. } => "PasskeyVerificationFailed",
            SecurityEvent::SessionsRevoked { .. } => "SessionsRevoked",
            SecurityEvent::AccessTokenCreated { .. } => "AccessTokenCreated",
            SecurityEvent::AccessTokenRevoked { .. } => "AccessTokenRevoked",
            SecurityEvent::DeviceLoginApproved { .. } => "DeviceLoginApproved",
            SecurityEvent::GitTokenCreated { .. } => "GitTokenCreated",
            SecurityEvent::GitTokenRevoked { .. } => "GitTokenRevoked",
            SecurityEvent::RunnerRegistered { .. } => "RunnerRegistered",
            SecurityEvent::EmailChanged { .. } => "EmailChanged",
        }
    }
}

#[async_trait]
pub trait EventPublisherPort: Send + Sync {
    async fn publish_security_event(
        &self,
        event: SecurityEvent,
        actor_id: Option<Uuid>,
    ) -> Result<(), DomainError>;
}

/// Someone an entry names, as the log still knows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditUser {
    pub id: Uuid,
    /// A deleted account keeps the name its deletion recorded. `None` when nothing recorded one.
    pub username: Option<String>,
    pub deleted: bool,
}

/// One security event, read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub id: i64,
    pub occurred_at: DateTime<Utc>,
    pub event_type: String,
    /// Who acted. `None` when nobody was identified, as in a failed sign-in.
    pub actor: Option<AuditUser>,
    /// The account the event is about, often the actor's own. For a failed sign-in, the one it aimed at.
    pub user: Option<AuditUser>,
    /// The name given with a refused sign-in or Git access. Anyone can type anything there.
    pub typed_username: Option<String>,
    /// The repository a Git access was refused to, or those deleted with an account.
    pub repositories: Vec<String>,
    pub token_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AuditFilter {
    /// Case-insensitive substring of a username or a repository name.
    pub text: Option<String>,
    /// Empty for every type.
    pub event_types: Vec<String>,
    pub from: Option<DateTime<Utc>>,
    /// Excluded.
    pub to: Option<DateTime<Utc>>,
}

/// Reads the security events, newest first.
#[async_trait]
pub trait AuditLogPort: Send + Sync {
    async fn count(&self, filter: &AuditFilter) -> Result<i64, DomainError>;

    /// `before` keeps the entries older than that id: unlike `offset`, it doesn't shift when an event arrives.
    async fn list(
        &self,
        filter: &AuditFilter,
        before: Option<i64>,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<AuditEntry>, DomainError>;

    /// Deletes the [`SecurityEvent::REFUSALS`] older than `before`, and says how many.
    async fn purge_refusals(&self, before: DateTime<Utc>) -> Result<u64, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_given_name_is_cut_on_a_character() {
        let cut = |username: String| match (SecurityEvent::LoginFailed { username })
            .with_given_name_cut()
        {
            SecurityEvent::LoginFailed { username } => username,
            other => panic!("{other:?}"),
        };
        assert_eq!(cut("alice".to_string()), "alice");
        assert_eq!(cut("é".repeat(5_000)), "é".repeat(100));
    }

    #[test]
    fn event_type_matches_the_variant() {
        let event = SecurityEvent::LoginFailed {
            username: "florian".to_string(),
        };
        assert_eq!(event.event_type(), "LoginFailed");
    }

    #[test]
    fn security_event_round_trips_through_json() {
        let event = SecurityEvent::GitAccessDenied {
            username: "florian".to_string(),
            repository: "hello".to_string(),
        };
        let json = serde_json::to_string(&event).unwrap();
        let decoded: SecurityEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.event_type(), "GitAccessDenied");
    }

    #[test]
    fn git_token_invalid_event_type_matches_the_variant() {
        let event = SecurityEvent::GitTokenInvalid {
            username: "florian".to_string(),
        };
        assert_eq!(event.event_type(), "GitTokenInvalid");
    }

    #[test]
    fn mfa_event_types_match_the_variants() {
        let id = Uuid::new_v4();
        assert_eq!(
            SecurityEvent::MfaVerificationFailed { user_id: id }.event_type(),
            "MfaVerificationFailed"
        );
        assert_eq!(
            SecurityEvent::MfaEnrolled { user_id: id }.event_type(),
            "MfaEnrolled"
        );
        assert_eq!(
            SecurityEvent::MfaDisabled { user_id: id }.event_type(),
            "MfaDisabled"
        );
        assert_eq!(
            SecurityEvent::MfaResetByAdmin { target_user_id: id }.event_type(),
            "MfaResetByAdmin"
        );
    }

    #[test]
    fn mfa_events_round_trip_through_json_with_their_variant_name() {
        let event = SecurityEvent::MfaResetByAdmin {
            target_user_id: Uuid::new_v4(),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"event_type\":\"MfaResetByAdmin\""));
        let decoded: SecurityEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.event_type(), "MfaResetByAdmin");
    }

    #[test]
    fn admin_account_management_event_types_match_the_variants() {
        let id = Uuid::new_v4();
        assert_eq!(
            SecurityEvent::PasswordResetByAdmin { target_user_id: id }.event_type(),
            "PasswordResetByAdmin"
        );
        assert_eq!(
            SecurityEvent::AdminGranted { target_user_id: id }.event_type(),
            "AdminGranted"
        );
        assert_eq!(
            SecurityEvent::AdminRevoked { target_user_id: id }.event_type(),
            "AdminRevoked"
        );
        assert_eq!(
            SecurityEvent::UserDeletedByAdmin {
                target_user_id: id,
                username: "alice".to_string(),
                deleted_repositories: vec![],
                inherited_groups: vec![],
            }
            .event_type(),
            "UserDeletedByAdmin"
        );
    }

    #[test]
    fn admin_account_management_events_round_trip_through_json_with_their_variant_name() {
        for event in [
            SecurityEvent::PasswordResetByAdmin {
                target_user_id: Uuid::new_v4(),
            },
            SecurityEvent::AdminGranted {
                target_user_id: Uuid::new_v4(),
            },
            SecurityEvent::AdminRevoked {
                target_user_id: Uuid::new_v4(),
            },
            SecurityEvent::UserDeletedByAdmin {
                target_user_id: Uuid::new_v4(),
                username: "alice".to_string(),
                deleted_repositories: vec!["hello".to_string()],
                inherited_groups: vec!["acme".to_string()],
            },
        ] {
            let json = serde_json::to_string(&event).unwrap();
            assert!(
                json.contains(&format!("\"event_type\":\"{}\"", event.event_type())),
                "{json}"
            );
            let decoded: SecurityEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded.event_type(), event.event_type());
        }
    }

    #[test]
    fn passkey_event_types_match_the_variants() {
        let id = Uuid::new_v4();
        assert_eq!(
            SecurityEvent::PasskeyAdded { user_id: id }.event_type(),
            "PasskeyAdded"
        );
        assert_eq!(
            SecurityEvent::PasskeyDeleted { user_id: id }.event_type(),
            "PasskeyDeleted"
        );
        assert_eq!(
            SecurityEvent::PasskeyVerificationFailed { user_id: id }.event_type(),
            "PasskeyVerificationFailed"
        );
    }

    #[test]
    fn sessions_revoked_round_trips_through_json_with_its_variant_name() {
        let event = SecurityEvent::SessionsRevoked {
            user_id: Uuid::new_v4(),
        };
        assert_eq!(event.event_type(), "SessionsRevoked");
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"event_type\":\"SessionsRevoked\""));
        let decoded: SecurityEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.event_type(), "SessionsRevoked");
    }

    #[test]
    fn passkey_events_round_trip_through_json_with_their_variant_name() {
        let event = SecurityEvent::PasskeyVerificationFailed {
            user_id: Uuid::new_v4(),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"event_type\":\"PasskeyVerificationFailed\""));
        let decoded: SecurityEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.event_type(), "PasskeyVerificationFailed");
    }
}
