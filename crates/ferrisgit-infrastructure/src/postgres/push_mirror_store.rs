use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::push_mirror::{
    PushMirror, PushMirrorFields, PushMirrorStorePort, SecretChange,
};
use ferrisgit_domain::secret_encryption::SecretEncryptorPort;
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::infra;
use crate::postgres::secret_context;

pub struct PostgresPushMirrorStore {
    pool: PgPool,
    encryptor: Arc<dyn SecretEncryptorPort>,
}

impl PostgresPushMirrorStore {
    pub fn new(pool: PgPool, encryptor: Arc<dyn SecretEncryptorPort>) -> Self {
        Self { pool, encryptor }
    }
}

/// Every column but the password, which only [`PushMirrorStorePort::password`] reads. A macro, so that each query
/// stays a fixed string.
macro_rules! columns {
    () => {
        "id, repository_id, url, username, password_encrypted IS NOT NULL AS has_password, branches, tags, \
         releases_only, force_push, active, last_run_at, last_success_at, last_error, created_at, updated_at"
    };
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    repository_id: Uuid,
    url: String,
    username: Option<String>,
    has_password: bool,
    branches: Vec<String>,
    tags: Vec<String>,
    releases_only: bool,
    force_push: bool,
    active: bool,
    last_run_at: Option<DateTime<Utc>>,
    last_success_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<Row> for PushMirror {
    fn from(row: Row) -> Self {
        PushMirror {
            id: row.id,
            repository_id: row.repository_id,
            url: row.url,
            username: row.username,
            has_password: row.has_password,
            branches: row.branches,
            tags: row.tags,
            releases_only: row.releases_only,
            force_push: row.force_push,
            active: row.active,
            last_run_at: row.last_run_at,
            last_success_at: row.last_success_at,
            last_error: row.last_error,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

impl PostgresPushMirrorStore {
    fn encrypt(&self, id: Uuid, change: &SecretChange) -> Result<Option<Vec<u8>>, DomainError> {
        match change {
            SecretChange::Set(password) => Ok(Some(
                self.encryptor
                    .encrypt(password, &secret_context::push_mirror(id))?,
            )),
            SecretChange::Keep | SecretChange::Clear => Ok(None),
        }
    }
}

#[async_trait]
impl PushMirrorStorePort for PostgresPushMirrorStore {
    async fn list(&self, repository_id: Uuid) -> Result<Vec<PushMirror>, DomainError> {
        let rows: Vec<Row> = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM push_mirrors WHERE repository_id = $1 ORDER BY created_at, id"
        ))
        .bind(repository_id)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn find(&self, id: Uuid) -> Result<Option<PushMirror>, DomainError> {
        let row: Option<Row> = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM push_mirrors WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        Ok(row.map(Into::into))
    }

    async fn create(
        &self,
        repository_id: Uuid,
        fields: PushMirrorFields,
    ) -> Result<PushMirror, DomainError> {
        let id = Uuid::new_v4();
        let password = self.encrypt(id, &fields.password)?;
        let row: Row = sqlx::query_as(concat!("INSERT INTO push_mirrors (repository_id, url, username, password_encrypted, branches, tags, releases_only, \
             force_push, active, id) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING ", columns!()))
        .bind(repository_id)
        .bind(fields.url)
        .bind(fields.username)
        .bind(password)
        .bind(fields.branches)
        .bind(fields.tags)
        .bind(fields.releases_only)
        .bind(fields.force_push)
        .bind(fields.active)
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .map_err(infra)?;
        Ok(row.into())
    }

    async fn update(
        &self,
        id: Uuid,
        fields: PushMirrorFields,
    ) -> Result<Option<PushMirror>, DomainError> {
        let password = self.encrypt(id, &fields.password)?;
        let keep = fields.password == SecretChange::Keep;
        let row: Option<Row> = sqlx::query_as(concat!("UPDATE push_mirrors SET url = $2, username = $3, \
             password_encrypted = CASE WHEN $10 THEN password_encrypted ELSE $4 END, branches = $5, tags = $6, \
             releases_only = $7, force_push = $8, active = $9, updated_at = now() WHERE id = $1 RETURNING ", columns!()))
        .bind(id)
        .bind(fields.url)
        .bind(fields.username)
        .bind(password)
        .bind(fields.branches)
        .bind(fields.tags)
        .bind(fields.releases_only)
        .bind(fields.force_push)
        .bind(fields.active)
        .bind(keep)
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        Ok(row.map(Into::into))
    }

    async fn delete(&self, id: Uuid) -> Result<bool, DomainError> {
        let result = sqlx::query("DELETE FROM push_mirrors WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(infra)?;
        Ok(result.rows_affected() > 0)
    }

    async fn password(&self, id: Uuid) -> Result<Option<String>, DomainError> {
        let encrypted: Option<Option<Vec<u8>>> =
            sqlx::query_scalar("SELECT password_encrypted FROM push_mirrors WHERE id = $1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(infra)?;
        encrypted
            .flatten()
            .map(|bytes| {
                self.encryptor
                    .decrypt(&bytes, &secret_context::push_mirror(id))
            })
            .transpose()
    }

    async fn record_run(
        &self,
        id: Uuid,
        at: DateTime<Utc>,
        result: Result<(), String>,
    ) -> Result<Option<PushMirror>, DomainError> {
        let error = result.err();
        let row: Option<Row> = sqlx::query_as(concat!("UPDATE push_mirrors SET last_run_at = $2, last_error = $3, \
             last_success_at = CASE WHEN $3 IS NULL THEN $2 ELSE last_success_at END WHERE id = $1 RETURNING ", columns!()))
        .bind(id)
        .bind(at)
        .bind(error)
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        Ok(row.map(Into::into))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aes_gcm_encryptor::AesGcmSecretEncryptor;
    use crate::postgres::test_support::{micros, seed_owned_repository};

    fn store(pool: PgPool) -> PostgresPushMirrorStore {
        PostgresPushMirrorStore::new(pool, Arc::new(AesGcmSecretEncryptor::new(&[7u8; 32])))
    }

    fn fields(password: SecretChange) -> PushMirrorFields {
        PushMirrorFields {
            url: "https://git.example.com/team/app.git".to_string(),
            username: Some("bot".to_string()),
            password,
            branches: vec!["main".to_string()],
            tags: vec!["v*".to_string()],
            releases_only: false,
            force_push: false,
            active: true,
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_mirror_round_trips_with_its_password_encrypted(pool: PgPool) {
        let (_, repository_id) = seed_owned_repository(&pool, "florian").await;
        let store = store(pool.clone());

        let created = store
            .create(
                repository_id,
                fields(SecretChange::Set("s3cret".to_string())),
            )
            .await
            .unwrap();
        assert!(created.has_password);
        assert_eq!(created.branches, vec!["main"]);
        assert_eq!(store.find(created.id).await.unwrap(), Some(created.clone()));
        assert_eq!(
            store.list(repository_id).await.unwrap(),
            vec![created.clone()]
        );
        assert_eq!(
            store.password(created.id).await.unwrap().as_deref(),
            Some("s3cret")
        );
        let raw: Vec<u8> =
            sqlx::query_scalar("SELECT password_encrypted FROM push_mirrors WHERE id = $1")
                .bind(created.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("s3cret"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_update_keeps_replaces_or_clears_the_password(pool: PgPool) {
        let (_, repository_id) = seed_owned_repository(&pool, "florian").await;
        let store = store(pool);
        let mirror = store
            .create(repository_id, fields(SecretChange::Set("one".to_string())))
            .await
            .unwrap();

        let mut kept = fields(SecretChange::Keep);
        kept.branches = vec!["main".to_string(), "release/*".to_string()];
        let updated = store.update(mirror.id, kept).await.unwrap().unwrap();
        assert_eq!(updated.branches, vec!["main", "release/*"]);
        assert_eq!(
            store.password(mirror.id).await.unwrap().as_deref(),
            Some("one")
        );

        store
            .update(mirror.id, fields(SecretChange::Set("two".to_string())))
            .await
            .unwrap();
        assert_eq!(
            store.password(mirror.id).await.unwrap().as_deref(),
            Some("two")
        );

        let cleared = store
            .update(mirror.id, fields(SecretChange::Clear))
            .await
            .unwrap()
            .unwrap();
        assert!(!cleared.has_password);
        assert_eq!(store.password(mirror.id).await.unwrap(), None);

        assert!(
            store
                .update(Uuid::new_v4(), fields(SecretChange::Keep))
                .await
                .unwrap()
                .is_none()
        );
        assert!(store.delete(mirror.id).await.unwrap());
        assert!(!store.delete(mirror.id).await.unwrap());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_run_records_its_error_and_a_success_clears_it(pool: PgPool) {
        let (_, repository_id) = seed_owned_repository(&pool, "florian").await;
        let store = store(pool);
        let mirror = store
            .create(repository_id, fields(SecretChange::Keep))
            .await
            .unwrap();
        let first = micros(Utc::now());

        let failed = store
            .record_run(mirror.id, first, Err("the remote has diverged".to_string()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(failed.last_run_at, Some(first));
        assert_eq!(
            failed.last_error.as_deref(),
            Some("the remote has diverged")
        );
        assert_eq!(failed.last_success_at, None);

        let second = micros(Utc::now());
        let succeeded = store
            .record_run(mirror.id, second, Ok(()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(succeeded.last_error, None);
        assert_eq!(succeeded.last_success_at, Some(second));
    }
}
