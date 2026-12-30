use async_trait::async_trait;
use uuid::Uuid;

use crate::error::DomainError;

/// The content of a file as it arrives, so that a large one is never whole in memory.
#[async_trait]
pub trait IncomingFile: Send {
    /// `None` at the end.
    async fn next_piece(&mut self) -> Result<Option<bytes::Bytes>, DomainError>;
}

/// Where the bytes of release attachments live, separate from `ReleaseStorePort` which keeps the metadata rows pointing
/// at them. Callers use both.
#[async_trait]
pub trait ReleaseAssetStoragePort: Send + Sync {
    /// Writes `file` and returns the `disk_path`, relative to `STORAGE_ROOT`, to store in the metadata row, and the size.
    /// A file that breaks off leaves nothing behind.
    async fn write(
        &self,
        repository_id: Uuid,
        release_id: Uuid,
        asset_id: Uuid,
        sanitized_filename: &str,
        file: &mut dyn IncomingFile,
    ) -> Result<(String, u64), DomainError>;
    /// Maps a stored `disk_path` to a filesystem path. No I/O, can't fail.
    fn absolute_path(&self, disk_path: &str) -> std::path::PathBuf;
    async fn delete(&self, disk_path: &str) -> Result<(), DomainError>;
    /// Best-effort cleanup for a deleted repository. Everything is namespaced by `repository_id`, so there's no need to list
    /// `release_assets`.
    async fn delete_all_for_repository(&self, repository_id: Uuid) -> Result<(), DomainError>;
}
