use crate::error::infra;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::audit::{AuditEntry, AuditFilter, AuditLogPort, AuditUser, SecurityEvent};
use ferrisgit_domain::error::DomainError;
use sqlx::PgPool;
use uuid::Uuid;

/// Prefixes `$tail` with the `filtered` CTE: the security events with the names of who they are about. An account that
/// is gone takes the name its deletion recorded. A failed sign-in is stored with the account it aimed at as its actor,
/// but nobody proved to be its owner: here that account is the one the event is about, and nobody acted. `$1` is the optional search text, matched as a plain substring
/// (`strpos`, so `%` and `_` are not wildcards), `$2` the types, `$3` and `$4` the period. A macro because sqlx only
/// takes literal SQL.
macro_rules! filtered_events {
    ($tail:literal) => {
        concat!("\
WITH events AS ( \
    SELECT id, occurred_at, event_type, payload, \
           CASE WHEN event_type <> 'LoginFailed' THEN actor_id END AS actor_id, \
           CASE WHEN event_type = 'LoginFailed' THEN actor_id \
                ELSE COALESCE(payload->>'user_id', payload->>'target_user_id')::uuid \
           END AS user_id \
    FROM domain_events \
    WHERE aggregate_type = 'Security' \
      AND ($2::text[] IS NULL OR event_type = ANY($2)) \
      AND ($3::timestamptz IS NULL OR occurred_at >= $3) \
      AND ($4::timestamptz IS NULL OR occurred_at < $4) \
), \
named AS ( \
    SELECT e.id, e.occurred_at, e.event_type, \
           e.actor_id, a.id IS NULL AS actor_deleted, \
           COALESCE(a.username, ( \
               SELECT d.payload->>'username' FROM domain_events d \
               WHERE d.aggregate_type = 'Security' AND d.aggregate_id = e.actor_id::text \
                 AND d.event_type = 'UserDeletedByAdmin' LIMIT 1 \
           )) AS actor_name, \
           e.user_id, u.id IS NULL AS user_deleted, \
           COALESCE(u.username, ( \
               SELECT d.payload->>'username' FROM domain_events d \
               WHERE d.aggregate_type = 'Security' AND d.aggregate_id = e.user_id::text \
                 AND d.event_type = 'UserDeletedByAdmin' LIMIT 1 \
           )) AS user_name, \
           CASE WHEN e.event_type <> 'UserDeletedByAdmin' THEN e.payload->>'username' END AS typed_username, \
           CASE WHEN e.payload->>'repository' IS NOT NULL THEN ARRAY[e.payload->>'repository'] \
                ELSE ARRAY(SELECT jsonb_array_elements_text(e.payload->'deleted_repositories')) \
           END AS repositories, \
           (e.payload->>'token_id')::uuid AS token_id \
    FROM events e \
    LEFT JOIN users a ON a.id = e.actor_id \
    LEFT JOIN users u ON u.id = e.user_id \
), \
filtered AS ( \
    SELECT * FROM named \
    WHERE $1::text IS NULL \
       OR strpos(lower(actor_name), lower($1)) > 0 \
       OR strpos(lower(user_name), lower($1)) > 0 \
       OR strpos(lower(typed_username), lower($1)) > 0 \
       OR strpos(lower(array_to_string(repositories, E'\\n')), lower($1)) > 0 \
) ", $tail)
    };
}

#[derive(sqlx::FromRow)]
struct EventRow {
    id: i64,
    occurred_at: DateTime<Utc>,
    event_type: String,
    actor_id: Option<Uuid>,
    actor_deleted: bool,
    actor_name: Option<String>,
    user_id: Option<Uuid>,
    user_deleted: bool,
    user_name: Option<String>,
    typed_username: Option<String>,
    repositories: Vec<String>,
    token_id: Option<Uuid>,
}

impl From<EventRow> for AuditEntry {
    fn from(row: EventRow) -> Self {
        let user = |id: Option<Uuid>, username, deleted| {
            id.map(|id| AuditUser {
                id,
                username,
                deleted,
            })
        };
        Self {
            id: row.id,
            occurred_at: row.occurred_at,
            event_type: row.event_type,
            actor: user(row.actor_id, row.actor_name, row.actor_deleted),
            user: user(row.user_id, row.user_name, row.user_deleted),
            typed_username: row.typed_username,
            repositories: row.repositories,
            token_id: row.token_id,
        }
    }
}

pub struct PostgresAuditLogStore {
    pool: PgPool,
}

impl PostgresAuditLogStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn types(filter: &AuditFilter) -> Option<&[String]> {
    (!filter.event_types.is_empty()).then_some(filter.event_types.as_slice())
}

#[async_trait]
impl AuditLogPort for PostgresAuditLogStore {
    async fn count(&self, filter: &AuditFilter) -> Result<i64, DomainError> {
        sqlx::query_scalar(filtered_events!("SELECT count(*) FROM filtered"))
            .bind(filter.text.as_deref())
            .bind(types(filter))
            .bind(filter.from)
            .bind(filter.to)
            .fetch_one(&self.pool)
            .await
            .map_err(infra)
    }

    async fn list(
        &self,
        filter: &AuditFilter,
        before: Option<i64>,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<AuditEntry>, DomainError> {
        let rows: Vec<EventRow> = sqlx::query_as(filtered_events!(
            "SELECT * FROM filtered WHERE $5::bigint IS NULL OR id < $5 \
             ORDER BY id DESC OFFSET $6 LIMIT $7"
        ))
        .bind(filter.text.as_deref())
        .bind(types(filter))
        .bind(filter.from)
        .bind(filter.to)
        .bind(before)
        .bind(offset)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(rows.into_iter().map(AuditEntry::from).collect())
    }

    async fn purge_refusals(&self, before: DateTime<Utc>) -> Result<u64, DomainError> {
        let purged = sqlx::query(
            "DELETE FROM domain_events WHERE aggregate_type = 'Security' AND event_type = ANY($1) AND occurred_at < $2",
        )
        .bind(SecurityEvent::REFUSALS.map(str::to_string).to_vec())
        .bind(before)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(purged.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::event_publisher::PostgresEventPublisher;
    use crate::postgres::test_support::seed_user;
    use ferrisgit_domain::audit::{EventPublisherPort, SecurityEvent};
    use ferrisgit_domain::pipeline::PipelineStatus;
    use ferrisgit_domain::pipeline_events::{PipelineEvent, PipelineEventPublisherPort};

    async fn publish(pool: &PgPool, event: SecurityEvent, actor: Option<Uuid>) {
        PostgresEventPublisher::new(pool.clone())
            .publish_security_event(event, actor)
            .await
            .unwrap();
    }

    fn failed(username: &str) -> SecurityEvent {
        SecurityEvent::LoginFailed {
            username: username.to_string(),
        }
    }

    async fn all(pool: &PgPool, filter: AuditFilter) -> Vec<AuditEntry> {
        let store = PostgresAuditLogStore::new(pool.clone());
        let entries = store.list(&filter, None, 0, 100).await.unwrap();
        assert_eq!(
            store.count(&filter).await.unwrap(),
            entries.len() as i64,
            "the count follows the same filter as the list"
        );
        entries
    }

    fn types_of(entries: &[AuditEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.event_type.as_str()).collect()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_newest_comes_first_with_names_and_only_security_events(pool: PgPool) {
        let admin = seed_user(&pool, "admin").await;
        let alice = seed_user(&pool, "alice").await;
        publish(&pool, failed("mallory"), None).await;
        PostgresEventPublisher::new(pool.clone())
            .publish_pipeline_event(
                Uuid::new_v4(),
                PipelineEvent::StatusChanged {
                    status: PipelineStatus::Running,
                },
            )
            .await
            .unwrap();
        publish(
            &pool,
            SecurityEvent::MfaResetByAdmin {
                target_user_id: alice,
            },
            Some(admin),
        )
        .await;

        let entries = all(&pool, AuditFilter::default()).await;
        assert_eq!(types_of(&entries), ["MfaResetByAdmin", "LoginFailed"]);
        assert_eq!(
            entries[0].actor,
            Some(AuditUser {
                id: admin,
                username: Some("admin".to_string()),
                deleted: false
            })
        );
        assert_eq!(
            entries[0].user.as_ref().unwrap().username.as_deref(),
            Some("alice")
        );
        assert_eq!(entries[0].typed_username, None);
        assert_eq!(entries[1].actor, None);
        assert_eq!(entries[1].user, None);
        assert_eq!(entries[1].typed_username.as_deref(), Some("mallory"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn only_the_old_refusals_are_purged(pool: PgPool) {
        let alice = seed_user(&pool, "alice").await;
        publish(&pool, failed("mallory"), None).await;
        publish(
            &pool,
            SecurityEvent::SessionsRevoked { user_id: alice },
            Some(alice),
        )
        .await;
        sqlx::query("UPDATE domain_events SET occurred_at = now() - interval '100 days'")
            .execute(&pool)
            .await
            .unwrap();
        publish(&pool, failed("eve"), None).await;

        let store = PostgresAuditLogStore::new(pool.clone());
        let before = Utc::now() - chrono::Duration::days(90);
        assert_eq!(store.purge_refusals(before).await.unwrap(), 1);

        let left = all(&pool, AuditFilter::default()).await;
        assert_eq!(types_of(&left), ["LoginFailed", "SessionsRevoked"]);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_failed_sign_in_names_the_account_it_aimed_at_but_no_actor(pool: PgPool) {
        let alice = seed_user(&pool, "alice").await;
        publish(&pool, failed("Alice"), Some(alice)).await;

        let entries = all(&pool, AuditFilter::default()).await;
        assert_eq!(entries[0].actor, None);
        assert_eq!(entries[0].user.as_ref().unwrap().id, alice);
        assert_eq!(entries[0].typed_username.as_deref(), Some("Alice"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_deleted_account_keeps_its_name_in_every_entry(pool: PgPool) {
        let admin = seed_user(&pool, "admin").await;
        let gone = Uuid::new_v4();
        let swept = Uuid::new_v4();
        publish(
            &pool,
            SecurityEvent::LoginSucceeded { user_id: gone },
            Some(gone),
        )
        .await;
        publish(
            &pool,
            SecurityEvent::UserDeletedByAdmin {
                target_user_id: gone,
                username: "bob".to_string(),
                deleted_repositories: vec!["notes".to_string(), "site".to_string()],
                inherited_groups: vec![],
            },
            Some(admin),
        )
        .await;
        publish(
            &pool,
            SecurityEvent::SessionsRevoked { user_id: swept },
            None,
        )
        .await;

        let entries = all(&pool, AuditFilter::default()).await;
        assert_eq!(
            entries[0].user,
            Some(AuditUser {
                id: swept,
                username: None,
                deleted: true
            })
        );
        let bob = Some(AuditUser {
            id: gone,
            username: Some("bob".to_string()),
            deleted: true,
        });
        assert_eq!(entries[1].user, bob);
        assert_eq!(entries[1].typed_username, None);
        assert_eq!(entries[1].repositories, ["notes", "site"]);
        assert_eq!((&entries[2].user, &entries[2].actor), (&bob, &bob));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_filters_narrow_the_log(pool: PgPool) {
        let alice = seed_user(&pool, "Alice").await;
        let token_id = Uuid::new_v4();
        publish(
            &pool,
            SecurityEvent::AccessTokenCreated {
                user_id: alice,
                token_id,
            },
            Some(alice),
        )
        .await;
        publish(
            &pool,
            SecurityEvent::GitAccessDenied {
                username: "x".to_string(),
                repository: "100%_secret".to_string(),
            },
            None,
        )
        .await;
        publish(&pool, failed("alicia"), None).await;
        let search = |text: &str| AuditFilter {
            text: Some(text.to_string()),
            ..AuditFilter::default()
        };

        let found = all(&pool, search("ALIC")).await;
        assert_eq!(types_of(&found), ["LoginFailed", "AccessTokenCreated"]);
        assert_eq!(found[1].token_id, Some(token_id));
        let found = all(&pool, search("0%_s")).await;
        assert_eq!(types_of(&found), ["GitAccessDenied"]);
        assert_eq!(found[0].repositories, ["100%_secret"]);
        assert!(
            all(&pool, search("%")).await.len() == 1,
            "a percent sign is not a wildcard"
        );

        let typed = AuditFilter {
            event_types: vec!["LoginFailed".to_string(), "GitAccessDenied".to_string()],
            ..AuditFilter::default()
        };
        assert_eq!(
            types_of(&all(&pool, typed).await),
            ["LoginFailed", "GitAccessDenied"]
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_period_takes_its_start_and_leaves_its_end(pool: PgPool) {
        for name in ["first", "second", "third"] {
            publish(&pool, failed(name), None).await;
        }
        sqlx::query(
            "UPDATE domain_events SET occurred_at = '2026-01-01T00:00:00Z'::timestamptz + CASE payload->>'username' WHEN 'first' THEN 0 WHEN 'second' THEN 1 ELSE 2 END * interval '1 day'",
        )
        .execute(&pool)
        .await
        .unwrap();
        let day = |d: &str| Some(format!("2026-01-{d}T00:00:00Z").parse().unwrap());

        let entries = all(
            &pool,
            AuditFilter {
                from: day("02"),
                to: day("03"),
                ..AuditFilter::default()
            },
        )
        .await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].typed_username.as_deref(), Some("second"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn pages_follow_an_offset_or_an_id(pool: PgPool) {
        for name in ["a", "b", "c"] {
            publish(&pool, failed(name), None).await;
        }
        let store = PostgresAuditLogStore::new(pool.clone());
        let filter = AuditFilter::default();
        let names = |entries: &[AuditEntry]| -> Vec<String> {
            entries
                .iter()
                .filter_map(|e| e.typed_username.clone())
                .collect()
        };

        let first = store.list(&filter, None, 0, 2).await.unwrap();
        assert_eq!(names(&first), ["c", "b"]);
        assert_eq!(
            names(&store.list(&filter, None, 2, 2).await.unwrap()),
            ["a"]
        );
        publish(&pool, failed("d"), None).await;
        assert_eq!(
            names(&store.list(&filter, Some(first[1].id), 0, 2).await.unwrap()),
            ["a"]
        );
    }
}
