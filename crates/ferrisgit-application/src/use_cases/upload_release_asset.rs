use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::release::{NewReleaseAsset, ReleaseAsset, ReleaseStorePort};
use ferrisgit_domain::release_asset_storage::{IncomingFile, ReleaseAssetStoragePort};
use uuid::Uuid;

pub struct UploadReleaseAssetUseCase {
    releases: Arc<dyn ReleaseStorePort>,
    asset_storage: Arc<dyn ReleaseAssetStoragePort>,
}

impl UploadReleaseAssetUseCase {
    pub fn new(
        releases: Arc<dyn ReleaseStorePort>,
        asset_storage: Arc<dyn ReleaseAssetStoragePort>,
    ) -> Self {
        Self {
            releases,
            asset_storage,
        }
    }

    /// One generated id is used for both the file on disk and the row.
    pub async fn execute(
        &self,
        repository_id: Uuid,
        release_id: Uuid,
        filename: String,
        content_type: String,
        file: &mut dyn IncomingFile,
        uploaded_by: Uuid,
    ) -> Result<ReleaseAsset, DomainError> {
        let asset_id = Uuid::new_v4();
        let (disk_path, size) = self
            .asset_storage
            .write(repository_id, release_id, asset_id, &filename, file)
            .await?;
        let asset = self
            .releases
            .create_asset(NewReleaseAsset {
                id: asset_id,
                release_id,
                filename,
                content_type,
                size_bytes: size as i64,
                disk_path: disk_path.clone(),
                uploaded_by,
            })
            .await;
        if asset.is_err()
            && let Err(err) = self.asset_storage.delete(&disk_path).await
        {
            tracing::warn!(error = %err, disk_path, "a file that belongs to no release is left on the disk");
        }
        asset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_support::{FakeReleases, FakeStorage};

    struct Hello(bool);

    #[async_trait::async_trait]
    impl IncomingFile for Hello {
        async fn next_piece(&mut self) -> Result<Option<bytes::Bytes>, DomainError> {
            let first = std::mem::take(&mut self.0);
            Ok(first.then(|| bytes::Bytes::from_static(b"hello")))
        }
    }

    #[tokio::test]
    async fn uploading_an_asset_writes_the_file_then_the_row_with_the_same_id() {
        let releases = Arc::new(FakeReleases::empty());
        let storage = Arc::new(FakeStorage::new());
        let use_case = UploadReleaseAssetUseCase::new(releases.clone(), storage.clone());
        let repository_id = Uuid::new_v4();
        let release_id = Uuid::new_v4();

        let asset = use_case
            .execute(
                repository_id,
                release_id,
                "binary.tar.gz".to_string(),
                "application/gzip".to_string(),
                &mut Hello(true),
                Uuid::new_v4(),
            )
            .await
            .unwrap();

        let writes = storage.writes();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].0, repository_id);
        assert_eq!(writes[0].1, release_id);
        assert_eq!(
            writes[0].2, asset.id,
            "the id used to build the disk file name must be the same id the returned asset carries"
        );

        let rows = releases.assets_snapshot();
        assert_eq!(rows[0].id, asset.id);
        assert_eq!(asset.size_bytes, 5);
    }
}
