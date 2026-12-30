use crate::error::infra;
use crate::postgres::secret_context;
use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::merge_executor::MergeMethod;
use ferrisgit_domain::secret_encryption::SecretEncryptorPort;
use ferrisgit_domain::settings::{
    CiVariable, NewCiVariable, RepositorySettings, RepositorySettingsStorePort,
    RepositorySettingsUpdate,
};
use sqlx::PgPool;
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

pub struct PostgresRepositorySettingsStore {
    pool: PgPool,
    encryptor: Arc<dyn SecretEncryptorPort>,
}

impl PostgresRepositorySettingsStore {
    pub fn new(pool: PgPool, encryptor: Arc<dyn SecretEncryptorPort>) -> Self {
        Self { pool, encryptor }
    }
}

/// Longer than any job runs, even on a runner that lets them run for as long as it can.
const FORMER_VALUES_KEPT_DAYS: i32 = 7;

/// Keeps the masked value `key` is about to lose, for the logs of the jobs that were given it, and forgets the ones no
/// job can still have.
async fn keep_former_value(
    tx: &mut sqlx::PgTransaction<'_>,
    repository_id: Uuid,
    key: &str,
) -> Result<(), DomainError> {
    sqlx::query(
        "DELETE FROM former_ci_secrets WHERE replaced_at < now() - make_interval(days => $1)",
    )
    .bind(FORMER_VALUES_KEPT_DAYS)
    .execute(&mut **tx)
    .await
    .map_err(infra)?;
    sqlx::query(
        "INSERT INTO former_ci_secrets (repository_id, key, encrypted_value) \
         SELECT repository_id, key, encrypted_value FROM repository_ci_variables \
         WHERE repository_id = $1 AND key = $2 AND masked",
    )
    .bind(repository_id)
    .bind(key)
    .execute(&mut **tx)
    .await
    .map_err(infra)?;
    Ok(())
}

struct SettingsRow {
    repository_id: Uuid,
    pipeline_file_path: String,
    ci_enabled: bool,
    required_approvals: i32,
    pipeline_must_succeed: bool,
    default_merge_method: String,
}

impl TryFrom<SettingsRow> for RepositorySettings {
    type Error = DomainError;

    fn try_from(row: SettingsRow) -> Result<Self, DomainError> {
        Ok(RepositorySettings {
            repository_id: row.repository_id,
            pipeline_file_path: row.pipeline_file_path,
            ci_enabled: row.ci_enabled,
            required_approvals: row.required_approvals,
            pipeline_must_succeed: row.pipeline_must_succeed,
            default_merge_method: MergeMethod::parse(&row.default_merge_method)?,
        })
    }
}

#[async_trait]
impl RepositorySettingsStorePort for PostgresRepositorySettingsStore {
    async fn get_or_create_default(
        &self,
        repository_id: Uuid,
    ) -> Result<RepositorySettings, DomainError> {
        sqlx::query_as!(
            SettingsRow,
            "INSERT INTO repository_settings (repository_id) VALUES ($1) ON CONFLICT (repository_id) DO UPDATE SET repository_id = $1 RETURNING repository_id, pipeline_file_path, ci_enabled, required_approvals, pipeline_must_succeed, default_merge_method",
            repository_id
        )
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?
        .try_into()
    }

    async fn update(
        &self,
        repository_id: Uuid,
        update: RepositorySettingsUpdate,
    ) -> Result<RepositorySettings, DomainError> {
        self.get_or_create_default(repository_id).await?;
        sqlx::query_as!(
            SettingsRow,
            "UPDATE repository_settings SET pipeline_file_path = COALESCE($1, pipeline_file_path), ci_enabled = COALESCE($2, ci_enabled), required_approvals = COALESCE($3, required_approvals), pipeline_must_succeed = COALESCE($4, pipeline_must_succeed), default_merge_method = COALESCE($5, default_merge_method) WHERE repository_id = $6 RETURNING repository_id, pipeline_file_path, ci_enabled, required_approvals, pipeline_must_succeed, default_merge_method",
            update.pipeline_file_path,
            update.ci_enabled,
            update.required_approvals,
            update.pipeline_must_succeed,
            update.default_merge_method.map(|method| method.as_str()),
            repository_id,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?
        .try_into()
    }

    async fn list_ci_variables(&self, repository_id: Uuid) -> Result<Vec<CiVariable>, DomainError> {
        sqlx::query_as!(CiVariable, "SELECT id, repository_id, key, masked, protected FROM repository_ci_variables WHERE repository_id = $1 ORDER BY key", repository_id)
            .fetch_all(&self.pool)
            .await
            .map_err(infra)
    }

    async fn set_ci_variable(
        &self,
        new_variable: NewCiVariable,
    ) -> Result<CiVariable, DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        keep_former_value(&mut tx, new_variable.repository_id, &new_variable.key).await?;
        let encrypted_value = self.encryptor.encrypt(
            &new_variable.plaintext_value,
            &secret_context::ci_variable(new_variable.repository_id, &new_variable.key),
        )?;
        let variable = sqlx::query_as!(
            CiVariable,
            r#"
            INSERT INTO repository_ci_variables (repository_id, key, encrypted_value, masked, protected)
            VALUES ($1, $2, $3, $4, COALESCE($5, true))
            ON CONFLICT (repository_id, key) DO UPDATE
            SET encrypted_value = $3, masked = $4, protected = COALESCE($5, repository_ci_variables.protected)
            WHERE $4 OR NOT repository_ci_variables.masked
            RETURNING id, repository_id, key, masked, protected
            "#,
            new_variable.repository_id,
            new_variable.key,
            encrypted_value,
            new_variable.masked,
            new_variable.protected,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(infra)?
        .ok_or_else(|| {
            DomainError::Conflict(
                "a secret already has this name: delete it first to make it a plain variable"
                    .to_string(),
            )
        })?;
        tx.commit().await.map_err(infra)?;
        Ok(variable)
    }

    async fn set_ci_secret(
        &self,
        repository_id: Uuid,
        key: &str,
        plaintext_value: &str,
        protected: Option<bool>,
    ) -> Result<CiVariable, DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        keep_former_value(&mut tx, repository_id, key).await?;
        let encrypted_value = self.encryptor.encrypt(
            plaintext_value,
            &secret_context::ci_variable(repository_id, key),
        )?;
        let variable = sqlx::query_as!(
            CiVariable,
            r#"
            INSERT INTO repository_ci_variables (repository_id, key, encrypted_value, masked, protected)
            VALUES ($1, $2, $3, true, COALESCE($4, true))
            ON CONFLICT (repository_id, key) DO UPDATE
            SET encrypted_value = $3, protected = COALESCE($4, repository_ci_variables.protected)
            WHERE repository_ci_variables.masked
            RETURNING id, repository_id, key, masked, protected
            "#,
            repository_id,
            key,
            encrypted_value,
            protected,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(infra)?
        .ok_or_else(|| {
            DomainError::Conflict(
                "a plain variable already has this name: delete it first to make it a secret"
                    .to_string(),
            )
        })?;
        tx.commit().await.map_err(infra)?;
        Ok(variable)
    }

    async fn set_ci_variable_protection(
        &self,
        id: Uuid,
        repository_id: Uuid,
        protected: bool,
    ) -> Result<CiVariable, DomainError> {
        sqlx::query_as!(
            CiVariable,
            r#"
            UPDATE repository_ci_variables SET protected = $3
            WHERE id = $1 AND repository_id = $2
            RETURNING id, repository_id, key, masked, protected
            "#,
            id,
            repository_id,
            protected,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?
        .ok_or_else(|| DomainError::NotFound("ci variable".to_string()))
    }

    async fn delete_ci_secret(&self, repository_id: Uuid, key: &str) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        keep_former_value(&mut tx, repository_id, key).await?;
        let result = sqlx::query!(
            "DELETE FROM repository_ci_variables WHERE repository_id = $1 AND key = $2 AND masked",
            repository_id,
            key
        )
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("ci secret".to_string()));
        }
        tx.commit().await.map_err(infra)
    }

    async fn delete_ci_variable(&self, id: Uuid, repository_id: Uuid) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        let key: Option<String> = sqlx::query_scalar(
            "SELECT key FROM repository_ci_variables WHERE id = $1 AND repository_id = $2",
        )
        .bind(id)
        .bind(repository_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(infra)?;
        if let Some(key) = key {
            keep_former_value(&mut tx, repository_id, &key).await?;
        }
        let result = sqlx::query!(
            "DELETE FROM repository_ci_variables WHERE id = $1 AND repository_id = $2",
            id,
            repository_id
        )
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::NotFound("ci variable".to_string()));
        }
        tx.commit().await.map_err(infra)
    }

    async fn former_masked_values(&self, repository_id: Uuid) -> Result<Vec<String>, DomainError> {
        let rows: Vec<(String, Vec<u8>)> = sqlx::query_as(
            "SELECT key, encrypted_value FROM former_ci_secrets \
             WHERE repository_id = $1 AND replaced_at > now() - make_interval(days => $2) ORDER BY id",
        )
        .bind(repository_id)
        .bind(FORMER_VALUES_KEPT_DAYS)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.iter()
            .map(|(key, value)| {
                let context = secret_context::ci_variable(repository_id, key);
                self.encryptor.decrypt(value, &context)
            })
            .collect()
    }

    async fn resolve_ci_variables_plaintext(
        &self,
        repository_id: Uuid,
    ) -> Result<BTreeMap<String, String>, DomainError> {
        let rows = sqlx::query!(
            "SELECT key, encrypted_value FROM repository_ci_variables WHERE repository_id = $1",
            repository_id
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        let mut result = BTreeMap::new();
        for row in rows {
            let value = self.encryptor.decrypt(
                &row.encrypted_value,
                &secret_context::ci_variable(repository_id, &row.key),
            )?;
            result.insert(row.key, value);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::test_support::seed_owned_repository;

    struct FakeEncryptor;
    impl SecretEncryptorPort for FakeEncryptor {
        fn encrypt(&self, plaintext: &str, _: &str) -> Result<Vec<u8>, DomainError> {
            Ok(plaintext.as_bytes().to_vec())
        }
        fn decrypt(&self, ciphertext: &[u8], _: &str) -> Result<String, DomainError> {
            Ok(String::from_utf8(ciphertext.to_vec()).unwrap())
        }
    }

    async fn seed_repository(pool: &PgPool) -> Uuid {
        seed_owned_repository(pool, "florian").await.1
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn get_or_create_default_returns_sane_defaults(pool: PgPool) {
        let repository_id = seed_repository(&pool).await;
        let store = PostgresRepositorySettingsStore::new(pool, Arc::new(FakeEncryptor));

        let settings = store.get_or_create_default(repository_id).await.unwrap();
        assert_eq!(settings.pipeline_file_path, ".ferrisgit-ci.yml");
        assert!(settings.ci_enabled);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn required_approvals_defaults_to_zero_and_can_be_updated(pool: PgPool) {
        let repository_id = seed_repository(&pool).await;
        let store = PostgresRepositorySettingsStore::new(pool, Arc::new(FakeEncryptor));

        let defaults = store.get_or_create_default(repository_id).await.unwrap();
        assert_eq!(defaults.required_approvals, 0);

        let updated = store
            .update(
                repository_id,
                RepositorySettingsUpdate {
                    required_approvals: Some(2),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.required_approvals, 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_default_merge_method_starts_as_a_merge_commit_and_can_be_changed(pool: PgPool) {
        let repository_id = seed_repository(&pool).await;
        let store = PostgresRepositorySettingsStore::new(pool, Arc::new(FakeEncryptor));

        let defaults = store.get_or_create_default(repository_id).await.unwrap();
        assert_eq!(defaults.default_merge_method, MergeMethod::Merge);

        let updated = store
            .update(
                repository_id,
                RepositorySettingsUpdate {
                    default_merge_method: Some(MergeMethod::Squash),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.default_merge_method, MergeMethod::Squash);
        let kept = store
            .update(repository_id, RepositorySettingsUpdate::default())
            .await
            .unwrap();
        assert_eq!(kept.default_merge_method, MergeMethod::Squash);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn setting_a_ci_variable_then_resolving_it_returns_the_plaintext(pool: PgPool) {
        let repository_id = seed_repository(&pool).await;
        let store = PostgresRepositorySettingsStore::new(pool, Arc::new(FakeEncryptor));

        store
            .set_ci_variable(NewCiVariable {
                repository_id,
                key: "API_KEY".to_string(),
                plaintext_value: "secret-123".to_string(),
                masked: true,
                protected: None,
            })
            .await
            .unwrap();

        let resolved = store
            .resolve_ci_variables_plaintext(repository_id)
            .await
            .unwrap();
        assert_eq!(resolved.get("API_KEY"), Some(&"secret-123".to_string()));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn listing_ci_variables_never_exposes_the_value(pool: PgPool) {
        let repository_id = seed_repository(&pool).await;
        let store = PostgresRepositorySettingsStore::new(pool, Arc::new(FakeEncryptor));
        store
            .set_ci_variable(NewCiVariable {
                repository_id,
                key: "API_KEY".to_string(),
                plaintext_value: "secret-123".to_string(),
                masked: true,
                protected: None,
            })
            .await
            .unwrap();

        let listed = store.list_ci_variables(repository_id).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].key, "API_KEY");
        // `CiVariable` has no value field at all, so this holds at compile time too.
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn setting_the_same_key_twice_overwrites_the_value(pool: PgPool) {
        let repository_id = seed_repository(&pool).await;
        let store = PostgresRepositorySettingsStore::new(pool, Arc::new(FakeEncryptor));
        store
            .set_ci_variable(NewCiVariable {
                repository_id,
                key: "API_KEY".to_string(),
                plaintext_value: "old".to_string(),
                masked: true,
                protected: None,
            })
            .await
            .unwrap();
        store
            .set_ci_variable(NewCiVariable {
                repository_id,
                key: "API_KEY".to_string(),
                plaintext_value: "new".to_string(),
                masked: true,
                protected: None,
            })
            .await
            .unwrap();

        let resolved = store
            .resolve_ci_variables_plaintext(repository_id)
            .await
            .unwrap();
        assert_eq!(resolved.get("API_KEY"), Some(&"new".to_string()));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_variable_starts_protected_and_keeps_its_protection_when_replaced(pool: PgPool) {
        let repository_id = seed_repository(&pool).await;
        let store = PostgresRepositorySettingsStore::new(pool, Arc::new(FakeEncryptor));
        let set = async |protected| {
            store
                .set_ci_variable(NewCiVariable {
                    repository_id,
                    key: "PLAIN".to_string(),
                    plaintext_value: "v".to_string(),
                    masked: false,
                    protected,
                })
                .await
                .unwrap()
                .protected
        };
        let set_secret = async |protected| {
            store
                .set_ci_secret(repository_id, "SECRET", "v", protected)
                .await
                .unwrap()
                .protected
        };

        assert!(set(None).await);
        assert!(!set(Some(false)).await);
        assert!(!set(None).await);
        assert!(set(Some(true)).await);
        assert!(set_secret(None).await);
        assert!(!set_secret(Some(false)).await);
        assert!(!set_secret(None).await);

        let secret = store.list_ci_variables(repository_id).await.unwrap()[1].clone();
        assert_eq!((secret.key.as_str(), secret.protected), ("SECRET", false));
        let changed = store
            .set_ci_variable_protection(secret.id, repository_id, true)
            .await
            .unwrap();
        assert!(changed.protected && changed.masked);
        let elsewhere = store
            .set_ci_variable_protection(secret.id, Uuid::new_v4(), false)
            .await;
        assert!(matches!(elsewhere, Err(DomainError::NotFound(_))));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_masked_value_is_remembered_for_a_while_after_it_changes(pool: PgPool) {
        let repository_id = seed_repository(&pool).await;
        let store = PostgresRepositorySettingsStore::new(pool.clone(), Arc::new(FakeEncryptor));
        let set = |key: &str, value: &str, masked| {
            store.set_ci_variable(NewCiVariable {
                repository_id,
                key: key.to_string(),
                plaintext_value: value.to_string(),
                masked,
                protected: None,
            })
        };
        set("API_KEY", "first", true).await.unwrap();
        set("PLAIN", "visible", false).await.unwrap();
        let former = || async { store.former_masked_values(repository_id).await.unwrap() };
        assert!(former().await.is_empty());

        let key = set("API_KEY", "second", true).await.unwrap();
        set("PLAIN", "changed", false).await.unwrap();
        store
            .delete_ci_variable(key.id, repository_id)
            .await
            .unwrap();
        assert_eq!(former().await, ["first", "second"]);

        sqlx::query("UPDATE former_ci_secrets SET replaced_at = now() - interval '8 days'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(former().await.is_empty());
        set("OTHER", "value", true).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM former_ci_secrets")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }
}
