use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::email::{EmailPort, SmtpSecurity, SmtpSettings, SmtpSettingsPort};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::health::{
    DatabaseHealth, HealthCheckPort, StorageHealth, StorageHealthCheckPort,
};
use ferrisgit_domain::metrics_snapshot::{MetricsSnapshot, MetricsSnapshotRepositoryPort};
use ferrisgit_domain::public_pages::{
    PublicPagesSettings, PublicPagesSettingsPort, PublicPagesSettingsUpdate,
};
use ferrisgit_domain::settings::{
    ExecutionEngine, SystemSettings, SystemSettingsStorePort, SystemSettingsUpdate,
};
use ferrisgit_domain::storage_size::DirectorySizePort;

use super::filter_in;

/// `update` applies every field and keeps the `None` / `Some(None)` / `Some(Some(v))` distinction of the nested options.
pub struct FakeSystemSettings(Mutex<SystemSettings>);

impl FakeSystemSettings {
    pub fn new(settings: SystemSettings) -> Self {
        Self(Mutex::new(settings))
    }
}

impl Default for FakeSystemSettings {
    fn default() -> Self {
        Self::new(SystemSettings {
            execution_engine: ExecutionEngine::DockerRunners,
            k8s_namespace: None,
            k8s_cache_storage_class: None,
            runner_registration_token: None,
            log_retention_days: None,
            max_concurrent_jobs: None,
            jwt_ttl_hours: 12,
            max_push_size_mb: 500,
            max_artifact_size_mb: 100,
            max_repository_size_mb: None,
            max_repositories_per_user: None,
        })
    }
}

#[async_trait]
impl SystemSettingsStorePort for FakeSystemSettings {
    async fn get(&self) -> Result<SystemSettings, DomainError> {
        Ok(self.0.lock().unwrap().clone())
    }

    async fn update(&self, update: SystemSettingsUpdate) -> Result<SystemSettings, DomainError> {
        let mut settings = self.0.lock().unwrap();
        if let Some(execution_engine) = update.execution_engine {
            settings.execution_engine = execution_engine;
        }
        if let Some(k8s_namespace) = update.k8s_namespace {
            settings.k8s_namespace = k8s_namespace;
        }
        if let Some(k8s_cache_storage_class) = update.k8s_cache_storage_class {
            settings.k8s_cache_storage_class = k8s_cache_storage_class;
        }
        if let Some(runner_registration_token) = update.runner_registration_token {
            settings.runner_registration_token = runner_registration_token;
        }
        if let Some(log_retention_days) = update.log_retention_days {
            settings.log_retention_days = log_retention_days;
        }
        if let Some(max_concurrent_jobs) = update.max_concurrent_jobs {
            settings.max_concurrent_jobs = max_concurrent_jobs;
        }
        if let Some(jwt_ttl_hours) = update.jwt_ttl_hours {
            settings.jwt_ttl_hours = jwt_ttl_hours;
        }
        if let Some(max_push_size_mb) = update.max_push_size_mb {
            settings.max_push_size_mb = max_push_size_mb;
        }
        if let Some(max_artifact_size_mb) = update.max_artifact_size_mb {
            settings.max_artifact_size_mb = max_artifact_size_mb;
        }
        if let Some(size) = update.max_repository_size_mb {
            settings.max_repository_size_mb = size;
        }
        if let Some(count) = update.max_repositories_per_user {
            settings.max_repositories_per_user = count;
        }
        Ok(settings.clone())
    }
}

pub struct FakeMetricsSnapshots(Mutex<Vec<MetricsSnapshot>>);

impl FakeMetricsSnapshots {
    pub fn empty() -> Self {
        Self(Mutex::new(vec![]))
    }

    pub fn snapshot(&self) -> Vec<MetricsSnapshot> {
        self.0.lock().unwrap().clone()
    }
}

impl Default for FakeMetricsSnapshots {
    fn default() -> Self {
        Self::empty()
    }
}

#[async_trait]
impl MetricsSnapshotRepositoryPort for FakeMetricsSnapshots {
    async fn save(&self, snapshot: &MetricsSnapshot) -> Result<(), DomainError> {
        self.0.lock().unwrap().push(snapshot.clone());
        Ok(())
    }

    async fn list_since(&self, since: DateTime<Utc>) -> Result<Vec<MetricsSnapshot>, DomainError> {
        Ok(filter_in(&self.0, |s| s.recorded_at >= since))
    }
}

/// Maps each `disk_path` to a size. A path with no entry reports 0, like `GitBackend::directory_size` on an empty bare
/// repo.
pub struct FakeDirectorySize(HashMap<String, u64>);

impl FakeDirectorySize {
    pub fn new(sizes: HashMap<String, u64>) -> Self {
        Self(sizes)
    }
}

impl DirectorySizePort for FakeDirectorySize {
    fn directory_size(&self, disk_path: &str) -> std::io::Result<u64> {
        Ok(*self.0.get(disk_path).unwrap_or(&0))
    }
}

pub struct FakeHealthCheck(DatabaseHealth);

impl FakeHealthCheck {
    pub fn new(health: DatabaseHealth) -> Self {
        Self(health)
    }
}

#[async_trait]
impl HealthCheckPort for FakeHealthCheck {
    async fn check(&self) -> DatabaseHealth {
        self.0.clone()
    }
}

pub struct FakeStorageHealthCheck(StorageHealth);

impl FakeStorageHealthCheck {
    pub fn new(health: StorageHealth) -> Self {
        Self(health)
    }
}

#[async_trait]
impl StorageHealthCheckPort for FakeStorageHealthCheck {
    async fn check(&self) -> StorageHealth {
        self.0.clone()
    }
}

/// Mail settings that are either there or never were configured.
pub struct FakeSmtpSettings(Mutex<Option<SmtpSettings>>);

impl FakeSmtpSettings {
    pub fn configured() -> Self {
        Self(Mutex::new(Some(SmtpSettings {
            host: "smtp.example.com".to_string(),
            port: 587,
            security: SmtpSecurity::StartTls,
            username: String::new(),
            password: None,
            from_address: "noreply@example.com".to_string(),
            from_name: "FerrisGit".to_string(),
        })))
    }

    pub fn unconfigured() -> Self {
        Self(Mutex::new(None))
    }
}

#[async_trait]
impl SmtpSettingsPort for FakeSmtpSettings {
    async fn get(&self) -> Result<Option<SmtpSettings>, DomainError> {
        Ok(self.0.lock().unwrap().clone())
    }

    async fn save(&self, settings: &SmtpSettings) -> Result<(), DomainError> {
        *self.0.lock().unwrap() = Some(settings.clone());
        Ok(())
    }
}

/// A mail port that records what it was asked to send, and can be told to refuse everything.
#[derive(Default)]
pub struct FakeEmail {
    sent: Mutex<Vec<(String, String, String)>>,
    fail: std::sync::atomic::AtomicBool,
}

impl FakeEmail {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn refuse_everything(&self) {
        self.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn recover(&self) {
        self.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// `(to, subject, text body)` of everything delivered.
    pub fn sent(&self) -> Vec<(String, String, String)> {
        self.sent.lock().unwrap().clone()
    }
}

#[async_trait]
impl EmailPort for FakeEmail {
    async fn send(
        &self,
        to: &str,
        subject: &str,
        text_body: &str,
        _html_body: &str,
    ) -> Result<(), DomainError> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(DomainError::Infrastructure("smtp down".to_string()));
        }
        self.sent.lock().unwrap().push((
            to.to_string(),
            subject.to_string(),
            text_body.to_string(),
        ));
        Ok(())
    }
}

pub struct FakePublicPagesSettings(Mutex<PublicPagesSettings>);

impl FakePublicPagesSettings {
    pub fn new(settings: PublicPagesSettings) -> Self {
        Self(Mutex::new(settings))
    }
}

#[async_trait]
impl PublicPagesSettingsPort for FakePublicPagesSettings {
    async fn get(&self) -> Result<PublicPagesSettings, DomainError> {
        Ok(*self.0.lock().unwrap())
    }

    async fn update(
        &self,
        update: PublicPagesSettingsUpdate,
    ) -> Result<PublicPagesSettings, DomainError> {
        let mut settings = self.0.lock().unwrap();
        if let Some(enabled) = update.public_pages_enabled {
            settings.public_pages_enabled = enabled;
        }
        if let Some(enabled) = update.seo_indexing_enabled {
            settings.seo_indexing_enabled = enabled;
        }
        Ok(*settings)
    }
}
