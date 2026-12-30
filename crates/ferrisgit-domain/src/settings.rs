use async_trait::async_trait;
use serde::Serialize;
use uuid::Uuid;

use crate::error::DomainError;
use crate::merge_executor::MergeMethod;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExecutionEngine {
    DockerRunners,
    /// Every job, whatever its tags.
    Kubernetes,
    /// A job with tags waits for a runner that has them all, the others run on Kubernetes.
    KubernetesAndRunners,
}

impl ExecutionEngine {
    /// Whether a job with these tags waits for a runner, rather than run on Kubernetes. The one place that says so.
    pub fn gives_to_runners(self, tags: &[String]) -> bool {
        match self {
            ExecutionEngine::DockerRunners => true,
            ExecutionEngine::Kubernetes => false,
            ExecutionEngine::KubernetesAndRunners => !tags.is_empty(),
        }
    }

    /// Why a job can't run on this engine, if it can't: without an image, only a runner's machine can run it.
    pub fn refuses(self, name: &str, image: Option<&str>, tags: &[String]) -> Option<String> {
        (image.is_none() && !self.gives_to_runners(tags)).then(|| {
            format!(
                "job '{name}' has no image, so only a host runner can run it, and this instance runs all its jobs on Kubernetes"
            )
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ExecutionEngine::DockerRunners => "docker-runners",
            ExecutionEngine::Kubernetes => "kubernetes",
            ExecutionEngine::KubernetesAndRunners => "kubernetes-and-runners",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "docker-runners" => Ok(ExecutionEngine::DockerRunners),
            "kubernetes" => Ok(ExecutionEngine::Kubernetes),
            "kubernetes-and-runners" => Ok(ExecutionEngine::KubernetesAndRunners),
            other => Err(DomainError::Validation(format!(
                "unknown execution engine: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemSettings {
    pub execution_engine: ExecutionEngine,
    pub k8s_namespace: Option<String>,
    pub k8s_cache_storage_class: Option<String>,
    pub runner_registration_token: Option<String>,
    pub log_retention_days: Option<i32>,
    pub max_concurrent_jobs: Option<i32>,
    pub jwt_ttl_hours: i32,
    pub max_push_size_mb: i32,
    /// The largest archive of artifacts a job may upload.
    pub max_artifact_size_mb: i32,
    /// What the Git data, the wiki, the release files and the artifacts of one repository may take together. `None` for
    /// no limit.
    pub max_repository_size_mb: Option<i32>,
    /// How many repositories one person may create, in groups too. `None` for no limit.
    pub max_repositories_per_user: Option<i32>,
}

/// `None` leaves a field alone. Clearing an optional field like `k8s_namespace` takes `Some(None)`, hence the nested
/// options.
#[derive(Debug, Default)]
pub struct SystemSettingsUpdate {
    pub execution_engine: Option<ExecutionEngine>,
    pub k8s_namespace: Option<Option<String>>,
    pub k8s_cache_storage_class: Option<Option<String>>,
    pub runner_registration_token: Option<Option<String>>,
    pub log_retention_days: Option<Option<i32>>,
    pub max_concurrent_jobs: Option<Option<i32>>,
    pub jwt_ttl_hours: Option<i32>,
    pub max_push_size_mb: Option<i32>,
    pub max_artifact_size_mb: Option<i32>,
    pub max_repository_size_mb: Option<Option<i32>>,
    pub max_repositories_per_user: Option<Option<i32>>,
}

#[async_trait]
pub trait SystemSettingsStorePort: Send + Sync {
    async fn get(&self) -> Result<SystemSettings, DomainError>;
    async fn update(&self, update: SystemSettingsUpdate) -> Result<SystemSettings, DomainError>;
}

#[derive(Debug, Clone, Serialize)]
pub struct RepositorySettings {
    pub repository_id: Uuid,
    pub pipeline_file_path: String,
    pub ci_enabled: bool,
    pub required_approvals: i32,
    /// A merge waits for the latest merge request pipeline, the one of the current source commit, to succeed.
    pub pipeline_must_succeed: bool,
    /// The merge method offered first, and used when a merge doesn't name one.
    pub default_merge_method: MergeMethod,
}

#[derive(Debug, Default)]
pub struct RepositorySettingsUpdate {
    pub pipeline_file_path: Option<String>,
    pub ci_enabled: Option<bool>,
    pub required_approvals: Option<i32>,
    pub pipeline_must_succeed: Option<bool>,
    pub default_merge_method: Option<MergeMethod>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CiVariable {
    pub id: Uuid,
    pub repository_id: Uuid,
    pub key: String,
    pub masked: bool,
    /// Only given to the jobs of protected branches, and of tags a Maintainer made.
    pub protected: bool,
}

/// Whether a shell can export `name`, which is what a CI variable name has to be: ASCII letters, digits and `_`, not
/// starting with a digit. The web form checks the same thing before sending (ci-variable-name.ts).
pub fn is_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub struct NewCiVariable {
    pub repository_id: Uuid,
    pub key: String,
    pub plaintext_value: String,
    pub masked: bool,
    /// `None` keeps what the variable has, and protects a new one.
    pub protected: Option<bool>,
}

#[async_trait]
pub trait RepositorySettingsStorePort: Send + Sync {
    async fn get_or_create_default(
        &self,
        repository_id: Uuid,
    ) -> Result<RepositorySettings, DomainError>;
    async fn update(
        &self,
        repository_id: Uuid,
        update: RepositorySettingsUpdate,
    ) -> Result<RepositorySettings, DomainError>;
    async fn list_ci_variables(&self, repository_id: Uuid) -> Result<Vec<CiVariable>, DomainError>;
    /// Creates or replaces. Refuses to turn a secret into a plain variable: a `Conflict`, leaving the secret as it was.
    async fn set_ci_variable(&self, new_variable: NewCiVariable)
    -> Result<CiVariable, DomainError>;
    async fn delete_ci_variable(&self, id: Uuid, repository_id: Uuid) -> Result<(), DomainError>;
    /// A secret is a masked CI variable, in the same list. Creates or replaces one, and a `Conflict` if a plain variable
    /// already has the name, which it leaves as it was. `protected` as in `NewCiVariable`.
    async fn set_ci_secret(
        &self,
        repository_id: Uuid,
        key: &str,
        plaintext_value: &str,
        protected: Option<bool>,
    ) -> Result<CiVariable, DomainError>;
    /// Changes who receives a variable, secret or not, without its value, which nobody can read back to send again.
    async fn set_ci_variable_protection(
        &self,
        id: Uuid,
        repository_id: Uuid,
        protected: bool,
    ) -> Result<CiVariable, DomainError>;
    /// A `NotFound` for a plain variable of that name, which stays.
    async fn delete_ci_secret(&self, repository_id: Uuid, key: &str) -> Result<(), DomainError>;
    /// Decrypts a repository's CI variables to inject into a job's environment. The only place plaintext is rebuilt.
    /// The masked values that were replaced or deleted a short time ago: a job that still runs may have been given them.
    async fn former_masked_values(&self, _repository_id: Uuid) -> Result<Vec<String>, DomainError> {
        Ok(vec![])
    }
    async fn resolve_ci_variables_plaintext(
        &self,
        repository_id: Uuid,
    ) -> Result<std::collections::BTreeMap<String, String>, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execution_engine_round_trips_through_its_string_form() {
        for (engine, name) in [
            (ExecutionEngine::DockerRunners, "docker-runners"),
            (ExecutionEngine::Kubernetes, "kubernetes"),
            (
                ExecutionEngine::KubernetesAndRunners,
                "kubernetes-and-runners",
            ),
        ] {
            assert_eq!(engine.as_str(), name);
            assert_eq!(ExecutionEngine::parse(name).unwrap(), engine);
        }
    }

    #[test]
    fn kubernetes_alone_refuses_a_job_without_an_image() {
        let tags = ["macos".to_string()];
        assert!(
            ExecutionEngine::Kubernetes
                .refuses("sign", None, &tags)
                .is_some_and(|reason| reason.contains("job 'sign' has no image"))
        );
        assert_eq!(
            ExecutionEngine::Kubernetes.refuses("sign", Some("alpine"), &tags),
            None
        );
        for engine in [
            ExecutionEngine::DockerRunners,
            ExecutionEngine::KubernetesAndRunners,
        ] {
            assert_eq!(engine.refuses("sign", None, &tags), None);
        }
    }

    #[test]
    fn tags_send_a_job_to_a_runner_only_when_both_engines_work() {
        let tags = ["macos".to_string()];
        assert!(ExecutionEngine::DockerRunners.gives_to_runners(&[]));
        assert!(ExecutionEngine::DockerRunners.gives_to_runners(&tags));
        assert!(!ExecutionEngine::Kubernetes.gives_to_runners(&[]));
        assert!(!ExecutionEngine::Kubernetes.gives_to_runners(&tags));
        assert!(!ExecutionEngine::KubernetesAndRunners.gives_to_runners(&[]));
        assert!(ExecutionEngine::KubernetesAndRunners.gives_to_runners(&tags));
    }

    #[test]
    fn an_env_name_is_letters_digits_and_underscores_with_no_digit_first() {
        for name in ["A", "_", "DATABASE_URL", "x1", "_9"] {
            assert!(is_env_name(name), "{name}");
        }
        for name in ["", "1A", "MY-VAR", "MY VAR", "A=B", "ÉTÉ", "A\n"] {
            assert!(!is_env_name(name), "{name:?}");
        }
    }

    #[test]
    fn parsing_an_unknown_engine_is_a_validation_error() {
        assert!(matches!(
            ExecutionEngine::parse("bogus"),
            Err(DomainError::Validation(_))
        ));
    }
}
