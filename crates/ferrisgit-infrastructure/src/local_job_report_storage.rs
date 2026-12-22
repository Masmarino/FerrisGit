use std::path::PathBuf;

use crate::error::infra;
use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job_reports::{JobReportStoragePort, ReportEncoding};
use uuid::Uuid;

/// Each report at `job-reports/<repository id>/<report id>.<json|xml|info>` under the storage root.
pub struct LocalJobReportStorage {
    storage_root: PathBuf,
}

impl LocalJobReportStorage {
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
impl JobReportStoragePort for LocalJobReportStorage {
    fn disk_path(&self, repository_id: Uuid, report_id: Uuid, encoding: ReportEncoding) -> String {
        format!(
            "job-reports/{repository_id}/{report_id}.{}",
            encoding.extension()
        )
    }

    fn absolute_path(&self, disk_path: &str) -> PathBuf {
        self.storage_root.join(disk_path)
    }

    async fn write(&self, disk_path: &str, content: &[u8]) -> Result<(), DomainError> {
        let file = self.absolute_path(disk_path);
        if let Some(folder) = file.parent() {
            tokio::fs::create_dir_all(folder).await.map_err(infra)?;
        }
        // Written beside, then renamed: a reader never sees half a report.
        let partial = file.with_extension(format!("{}.part", Uuid::new_v4()));
        if let Err(e) = tokio::fs::write(&partial, content).await {
            tokio::fs::remove_file(&partial).await.ok();
            return Err(infra(e));
        }
        tokio::fs::rename(&partial, &file).await.map_err(infra)
    }

    async fn delete(&self, disk_path: &str) -> Result<(), DomainError> {
        ignore_not_found(tokio::fs::remove_file(self.absolute_path(disk_path)).await)
    }

    async fn delete_all_for_repository(&self, repository_id: Uuid) -> Result<(), DomainError> {
        let folder = self
            .storage_root
            .join(format!("job-reports/{repository_id}"));
        ignore_not_found(tokio::fs::remove_dir_all(folder).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_report_lives_under_its_repository_and_goes_with_it() {
        let root = tempfile::tempdir().unwrap();
        let storage = LocalJobReportStorage::new(root.path().to_path_buf());
        let (repository, report) = (Uuid::new_v4(), Uuid::new_v4());

        let disk_path = storage.disk_path(repository, report, ReportEncoding::Text);
        assert_eq!(disk_path, format!("job-reports/{repository}/{report}.info"));
        storage
            .write(&disk_path, b"SF:a\nend_of_record\n")
            .await
            .unwrap();
        let file = storage.absolute_path(&disk_path);
        assert_eq!(std::fs::read(&file).unwrap(), b"SF:a\nend_of_record\n");
        assert_eq!(
            std::fs::read_dir(file.parent().unwrap()).unwrap().count(),
            1
        );

        storage.delete(&disk_path).await.unwrap();
        assert!(!file.exists());
        storage.delete(&disk_path).await.unwrap();

        storage.write(&disk_path, b"x").await.unwrap();
        storage.delete_all_for_repository(repository).await.unwrap();
        assert!(!file.exists());
        storage
            .delete_all_for_repository(Uuid::new_v4())
            .await
            .unwrap();
    }
}
