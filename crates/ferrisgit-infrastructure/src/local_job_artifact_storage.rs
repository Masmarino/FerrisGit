use std::path::PathBuf;

use crate::error::infra;
use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job_artifacts::JobArtifactStoragePort;
use uuid::Uuid;

/// Each job's archive at `job-artifacts/<repository id>/<job id>.tar.gz` under the storage root.
pub struct LocalJobArtifactStorage {
    storage_root: PathBuf,
}

impl LocalJobArtifactStorage {
    pub fn new(storage_root: PathBuf) -> Self {
        Self { storage_root }
    }
}

fn ignore_not_found(result: std::io::Result<()>) -> Result<(), DomainError> {
    match result {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(infra(e)),
        _ => Ok(()),
    }
}

#[async_trait]
impl JobArtifactStoragePort for LocalJobArtifactStorage {
    fn disk_path(&self, repository_id: Uuid, job_id: Uuid) -> String {
        format!("job-artifacts/{repository_id}/{job_id}.tar.gz")
    }

    fn absolute_path(&self, disk_path: &str) -> PathBuf {
        self.storage_root.join(disk_path)
    }

    async fn delete(&self, disk_path: &str) -> Result<(), DomainError> {
        ignore_not_found(tokio::fs::remove_file(self.absolute_path(disk_path)).await)
    }

    async fn delete_all_for_repository(&self, repository_id: Uuid) -> Result<(), DomainError> {
        let folder = self
            .storage_root
            .join(format!("job-artifacts/{repository_id}"));
        ignore_not_found(tokio::fs::remove_dir_all(folder).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_archive_lives_under_its_repository_and_goes_with_it() {
        let root = tempfile::tempdir().unwrap();
        let storage = LocalJobArtifactStorage::new(root.path().to_path_buf());
        let (repository, job) = (Uuid::new_v4(), Uuid::new_v4());

        let disk_path = storage.disk_path(repository, job);
        assert_eq!(
            disk_path,
            format!("job-artifacts/{repository}/{job}.tar.gz")
        );
        let file = storage.absolute_path(&disk_path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"archive").unwrap();

        storage.delete(&disk_path).await.unwrap();
        assert!(!file.exists());
        storage.delete(&disk_path).await.unwrap();

        std::fs::write(&file, b"archive").unwrap();
        storage.delete_all_for_repository(repository).await.unwrap();
        assert!(!file.exists());
        storage
            .delete_all_for_repository(Uuid::new_v4())
            .await
            .unwrap();
    }
}
