#[cfg(test)]
mod tests;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::language::Language;
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::user::{NewUser, Theme, User, UserRepositoryPort};
use sqlx::PgPool;
use uuid::Uuid;

use super::repository_row::RepositoryRow;
use crate::error::{conflict_on_duplicate, infra};

pub struct PostgresUserRepository {
    pool: PgPool,
}

impl PostgresUserRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// WHERE clause over `users u` for an admin who can sign in: no pending invitation or password reset (either
/// leaves the password unusable). A fixed string, never built from input.
const ACTIVE_ADMIN: &str = "u.is_admin \
     AND NOT EXISTS (SELECT 1 FROM user_invitations i WHERE i.user_id = u.id) \
     AND NOT EXISTS (SELECT 1 FROM password_reset_tokens r WHERE r.user_id = u.id)";

/// Prefix of the Maintainer-rule queries in `delete`: every group where `$1` is a direct Maintainer, walked
/// up to its root. A fixed string, never built from input.
const MAINTAINED_CHAINS: &str = "WITH RECURSIVE chain(root, id, parent_group_id, name, depth) AS ( \
       SELECT g.id, g.id, g.parent_group_id, g.name, 0 FROM groups g \
       WHERE g.id IN (SELECT m.group_id FROM group_members m WHERE m.user_id = $1 AND m.role = 'maintainer') \
     UNION ALL \
       SELECT c.root, g.id, g.parent_group_id, g.name, c.depth + 1 FROM groups g JOIN chain c ON g.id = c.parent_group_id)";

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    username: String,
    email: String,
    password_hash: String,
    is_admin: bool,
    created_at: DateTime<Utc>,
}

impl From<UserRow> for User {
    fn from(row: UserRow) -> Self {
        User {
            id: row.id,
            username: row.username,
            email: row.email,
            password_hash: row.password_hash,
            is_admin: row.is_admin,
            created_at: row.created_at,
        }
    }
}

#[async_trait]
impl UserRepositoryPort for PostgresUserRepository {
    async fn find_by_username(&self, username: &str) -> Result<Option<User>, DomainError> {
        sqlx::query_as!(User, "SELECT id, username, email, password_hash, is_admin, created_at FROM users WHERE username = $1", username)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<User>, DomainError> {
        sqlx::query_as!(User, "SELECT id, username, email, password_hash, is_admin, created_at FROM users WHERE id = $1", id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)
    }

    async fn create(&self, new_user: NewUser) -> Result<User, DomainError> {
        sqlx::query_as!(
            User,
            "INSERT INTO users (username, email, password_hash, is_admin) VALUES ($1, $2, $3, $4) RETURNING id, username, email, password_hash, is_admin, created_at",
            new_user.username,
            new_user.email,
            new_user.password_hash,
            new_user.is_admin,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(conflict_on_duplicate(|| {
            "username or email already in use".to_string()
        }))
    }

    async fn count(&self) -> Result<i64, DomainError> {
        sqlx::query_scalar!("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .map(|count| count.unwrap_or(0))
            .map_err(infra)
    }

    async fn update_email(&self, user_id: Uuid, email: String) -> Result<User, DomainError> {
        sqlx::query_as!(User, "UPDATE users SET email = $1 WHERE id = $2 RETURNING id, username, email, password_hash, is_admin, created_at", email, user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(conflict_on_duplicate(|| "email already in use".to_string()))?
            .ok_or_else(|| DomainError::NotFound("user".to_string()))
    }

    async fn update_password_hash(
        &self,
        user_id: Uuid,
        password_hash: String,
    ) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "UPDATE users SET password_hash = $1 WHERE id = $2",
            password_hash,
            user_id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("user".to_string()));
        }
        Ok(())
    }

    async fn set_username_and_password_hash(
        &self,
        user_id: Uuid,
        username: String,
        password_hash: String,
    ) -> Result<(), DomainError> {
        let result =
            sqlx::query("UPDATE users SET username = $1, password_hash = $2 WHERE id = $3")
                .bind(username)
                .bind(password_hash)
                .bind(user_id)
                .execute(&self.pool)
                .await
                .map_err(conflict_on_duplicate(|| {
                    "username already taken".to_string()
                }))?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("user".to_string()));
        }
        Ok(())
    }

    /// Counts only admins who can sign in, so one with a pending invitation or reset can't let the real last admin step down.
    async fn count_admins(&self) -> Result<i64, DomainError> {
        sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM users u WHERE {ACTIVE_ADMIN}"
        )))
        .fetch_one(&self.pool)
        .await
        .map_err(infra)
    }

    /// A demotion locks every active admin row in id order, so concurrent demotions run one after the other and
    /// the second re-reads the admin set. The fixed order avoids a deadlock (Postgres would abort one with a 500).
    /// Promotions take no lock, and demoting an admin who can't sign in yet is always allowed.
    async fn set_admin(&self, user_id: Uuid, is_admin: bool) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        if !is_admin {
            let admins: Vec<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT u.id FROM users u WHERE {ACTIVE_ADMIN} ORDER BY u.id FOR UPDATE OF u"
            )))
            .fetch_all(&mut *tx)
            .await
            .map_err(infra)?;
            if admins == [user_id] {
                return Err(DomainError::Conflict(
                    "cannot remove the last administrator".to_string(),
                ));
            }
        }
        let result = sqlx::query("UPDATE users SET is_admin = $1 WHERE id = $2")
            .bind(is_admin)
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("user".to_string()));
        }
        tx.commit().await.map_err(infra)
    }

    /// One transaction, every refusal before any write. Locks the target and all active admins in id order (same
    /// as `set_admin`, so no deadlock with a demotion), then the Maintainer grants of the affected chains FOR UPDATE:
    /// with FOR SHARE, two Maintainers deleted at once would each share-lock the other's grant and deadlock on the
    /// cascade. Then personal repos are deleted (rows only, the caller cleans up the disk), group repos go to the heir
    /// and the user row cascades away. Runtime queries, since `ACTIVE_ADMIN` is spliced in.
    async fn delete(&self, user_id: Uuid, heir_id: Uuid) -> Result<Vec<Repository>, DomainError> {
        if heir_id == user_id {
            return Err(DomainError::Validation(
                "a deleted user's group repositories cannot go to that same user".to_string(),
            ));
        }
        let mut tx = self.pool.begin().await.map_err(infra)?;
        let locked: Vec<(Uuid, bool)> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT u.id, ({ACTIVE_ADMIN}) FROM users u WHERE u.id = $1 OR ({ACTIVE_ADMIN}) ORDER BY u.id FOR UPDATE OF u")))
            .bind(user_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(infra)?;
        let Some(&(_, target_is_active_admin)) = locked.iter().find(|(id, _)| *id == user_id)
        else {
            return Err(DomainError::NotFound("user".to_string()));
        };
        if target_is_active_admin
            && locked
                .iter()
                .filter(|(_, is_active_admin)| *is_active_admin)
                .count()
                == 1
        {
            return Err(DomainError::Conflict(
                "cannot remove the last administrator".to_string(),
            ));
        }

        // Lock first, then check: the check's snapshot then comes after any change the lock waited for.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "{MAINTAINED_CHAINS} SELECT m.group_id FROM group_members m WHERE m.group_id IN (SELECT id FROM chain) AND m.role = 'maintainer' \
             ORDER BY m.group_id, m.user_id FOR UPDATE OF m"
        )))
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        let orphaned_groups: Vec<(Uuid, String, bool)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{MAINTAINED_CHAINS}, flagged AS ( \
                SELECT c.root, c.name, c.depth, \
                       EXISTS (SELECT 1 FROM group_members m WHERE m.group_id = c.id AND m.role = 'maintainer' AND m.user_id <> $1) AS has_other, \
                       EXISTS (SELECT 1 FROM group_members m WHERE m.group_id = c.id AND m.user_id NOT IN ($1, $2)) AS has_members \
                FROM chain c) \
             SELECT root, string_agg(name, '/' ORDER BY depth DESC), bool_or(has_members) \
             FROM flagged GROUP BY root HAVING NOT bool_or(has_other) ORDER BY 2"
        )))
        .bind(user_id)
        .bind(heir_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(infra)?;
        if let Some((_, path, _)) = orphaned_groups.iter().find(|(_, _, members)| *members) {
            return Err(DomainError::Conflict(format!(
                "the user is the last maintainer of the group {path}; promote another member first"
            )));
        }
        // Nobody else is there to be promoted.
        sqlx::query(
            "INSERT INTO group_members (group_id, user_id, role) SELECT unnest($1::uuid[]), $2, 'maintainer' \
             ON CONFLICT (group_id, user_id) DO UPDATE SET role = 'maintainer'",
        )
        .bind(orphaned_groups.iter().map(|(id, ..)| *id).collect::<Vec<_>>())
        .bind(heir_id)
        .execute(&mut *tx)
        .await
        .map_err(infra)?;

        let deleted: Vec<RepositoryRow> = sqlx::query_as(
            "DELETE FROM repositories WHERE owner_id = $1 AND group_id IS NULL RETURNING id, owner_id, name, group_id, description, disk_path, visibility, created_at",
        )
        .bind(user_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(infra)?;
        let deleted = deleted
            .into_iter()
            .map(Repository::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        sqlx::query(
            "UPDATE repositories SET owner_id = $2 WHERE owner_id = $1 AND group_id IS NOT NULL",
        )
        .bind(user_id)
        .bind(heir_id)
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(infra)?;
        tx.commit().await.map_err(infra)?;
        Ok(deleted)
    }

    /// Same search semantics as `PostgresRepositoryStore::search`.
    async fn search(&self, query: &str, limit: i64) -> Result<Vec<User>, DomainError> {
        sqlx::query_as!(
            User,
            "SELECT id, username, email, password_hash, is_admin, created_at FROM users \
             WHERE search_vector @@ websearch_to_tsquery('simple', $1) \
             ORDER BY ts_rank_cd(search_vector, websearch_to_tsquery('simple', $1)) DESC, id \
             LIMIT $2",
            query,
            limit,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)
    }

    async fn find_by_username_ignore_case(
        &self,
        username: &str,
    ) -> Result<Option<User>, DomainError> {
        sqlx::query_as::<_, UserRow>("SELECT id, username, email, password_hash, is_admin, created_at FROM users WHERE lower(username) = lower($1)")
            .bind(username)
            .fetch_optional(&self.pool)
            .await
            .map(|row| row.map(User::from))
            .map_err(infra)
    }

    async fn find_by_email_ignore_case(&self, email: &str) -> Result<Option<User>, DomainError> {
        sqlx::query_as::<_, UserRow>("SELECT id, username, email, password_hash, is_admin, created_at FROM users WHERE lower(email) = lower($1)")
            .bind(email)
            .fetch_optional(&self.pool)
            .await
            .map(|row| row.map(User::from))
            .map_err(infra)
    }

    async fn list(&self, limit: i64) -> Result<Vec<User>, DomainError> {
        sqlx::query_as::<_, UserRow>("SELECT id, username, email, password_hash, is_admin, created_at FROM users ORDER BY created_at, id LIMIT $1")
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map(|rows| rows.into_iter().map(User::from).collect())
            .map_err(infra)
    }

    async fn get_token_epoch(&self, user_id: Uuid) -> Result<i32, DomainError> {
        sqlx::query_scalar!("SELECT token_epoch FROM users WHERE id = $1", user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?
            .ok_or_else(|| DomainError::NotFound("user".to_string()))
    }

    async fn bump_token_epoch(&self, user_id: Uuid) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "UPDATE users SET token_epoch = token_epoch + 1 WHERE id = $1",
            user_id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("user".to_string()));
        }
        Ok(())
    }

    async fn language(&self, user_id: Uuid) -> Result<Option<Language>, DomainError> {
        let row = sqlx::query!("SELECT language FROM users WHERE id = $1", user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?
            .ok_or_else(|| DomainError::NotFound("user".to_string()))?;
        row.language.as_deref().map(Language::parse).transpose()
    }

    async fn set_language(
        &self,
        user_id: Uuid,
        language: Option<Language>,
    ) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "UPDATE users SET language = $1 WHERE id = $2",
            language.map(Language::code),
            user_id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("user".to_string()));
        }
        Ok(())
    }

    async fn last_language(&self, user_id: Uuid) -> Result<Option<Language>, DomainError> {
        let row = sqlx::query!("SELECT last_language FROM users WHERE id = $1", user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?
            .ok_or_else(|| DomainError::NotFound("user".to_string()))?;
        row.last_language
            .as_deref()
            .map(Language::parse)
            .transpose()
    }

    async fn set_last_language(
        &self,
        user_id: Uuid,
        language: Language,
    ) -> Result<(), DomainError> {
        // Runs at every sign-in, and there is seldom anything to write.
        sqlx::query!(
            "UPDATE users SET last_language = $1 WHERE id = $2 AND last_language IS DISTINCT FROM $1",
            language.code(),
            user_id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(())
    }

    async fn theme(&self, user_id: Uuid) -> Result<Option<Theme>, DomainError> {
        let row = sqlx::query!("SELECT theme FROM users WHERE id = $1", user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?
            .ok_or_else(|| DomainError::NotFound("user".to_string()))?;
        row.theme.as_deref().map(Theme::parse).transpose()
    }

    async fn set_theme(&self, user_id: Uuid, theme: Theme) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "UPDATE users SET theme = $1 WHERE id = $2",
            theme.as_str(),
            user_id
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("user".to_string()));
        }
        Ok(())
    }
}
