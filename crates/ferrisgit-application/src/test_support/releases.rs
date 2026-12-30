use std::cmp::Reverse;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::Utc;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::release::{
    NewRelease, NewReleaseAsset, Release, ReleaseAsset, ReleaseStorePort, ReleaseUpdate,
};
use ferrisgit_domain::release_asset_storage::ReleaseAssetStoragePort;
use ferrisgit_domain::tag::TagCreatorPort;
use uuid::Uuid;

use super::{filter_in, find_in};

pub struct FakeReleases {
    releases: Mutex<Vec<Release>>,
    assets: Mutex<Vec<ReleaseAsset>>,
    deleted_release_ids: Mutex<Vec<(Uuid, Uuid)>>,
    deleted_asset_ids: Mutex<Vec<(Uuid, Uuid)>>,
}

impl FakeReleases {
    pub fn new(releases: Vec<Release>) -> Self {
        Self {
            releases: Mutex::new(releases),
            assets: Mutex::new(vec![]),
            deleted_release_ids: Mutex::new(vec![]),
            deleted_asset_ids: Mutex::new(vec![]),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn with_assets(self, assets: Vec<ReleaseAsset>) -> Self {
        *self.assets.lock().unwrap() = assets;
        self
    }

    pub fn get(&self, id: Uuid) -> Option<Release> {
        find_in(&self.releases, |r| r.id == id)
    }

    pub fn snapshot(&self) -> Vec<Release> {
        self.releases.lock().unwrap().clone()
    }

    pub fn assets_snapshot(&self) -> Vec<ReleaseAsset> {
        self.assets.lock().unwrap().clone()
    }

    pub fn deleted_release_ids(&self) -> Vec<(Uuid, Uuid)> {
        self.deleted_release_ids.lock().unwrap().clone()
    }

    pub fn deleted_asset_ids(&self) -> Vec<(Uuid, Uuid)> {
        self.deleted_asset_ids.lock().unwrap().clone()
    }
}

#[async_trait]
impl ReleaseStorePort for FakeReleases {
    async fn create(&self, new_release: NewRelease) -> Result<Release, DomainError> {
        let mut releases = self.releases.lock().unwrap();
        if releases.iter().any(|r| {
            r.repository_id == new_release.repository_id && r.tag_name == new_release.tag_name
        }) {
            return Err(DomainError::Conflict(format!(
                "a release for tag '{}' already exists",
                new_release.tag_name
            )));
        }
        let release = Release {
            id: Uuid::new_v4(),
            repository_id: new_release.repository_id,
            tag_name: new_release.tag_name,
            title: new_release.title,
            notes: new_release.notes,
            draft: new_release.draft,
            prerelease: new_release.prerelease,
            author_id: Some(new_release.author_id),
            created_at: Utc::now(),
            published_at: if new_release.draft {
                None
            } else {
                Some(Utc::now())
            },
        };
        releases.push(release.clone());
        Ok(release)
    }

    async fn list_for_repository(
        &self,
        repository_id: Uuid,
        include_drafts: bool,
        _page: ferrisgit_domain::text_limits::Page,
    ) -> Result<Vec<Release>, DomainError> {
        let mut releases: Vec<Release> = filter_in(&self.releases, |r| {
            r.repository_id == repository_id && (!r.draft || include_drafts)
        });
        releases.sort_by_key(|r| Reverse(r.published_at.unwrap_or(r.created_at)));
        Ok(releases)
    }

    async fn find_by_tag_name(
        &self,
        repository_id: Uuid,
        tag_name: &str,
    ) -> Result<Option<Release>, DomainError> {
        Ok(find_in(&self.releases, |r| {
            r.repository_id == repository_id && r.tag_name == tag_name
        }))
    }

    async fn update(
        &self,
        id: Uuid,
        repository_id: Uuid,
        update: ReleaseUpdate,
    ) -> Result<Release, DomainError> {
        let mut releases = self.releases.lock().unwrap();
        let release = releases
            .iter_mut()
            .find(|r| r.id == id && r.repository_id == repository_id)
            .ok_or_else(|| DomainError::NotFound("release".to_string()))?;
        if let Some(title) = update.title {
            release.title = title;
        }
        if let Some(notes) = update.notes {
            release.notes = notes;
        }
        if let Some(prerelease) = update.prerelease {
            release.prerelease = prerelease;
        }
        Ok(release.clone())
    }

    async fn publish(&self, id: Uuid, repository_id: Uuid) -> Result<Release, DomainError> {
        let mut releases = self.releases.lock().unwrap();
        let release = releases
            .iter_mut()
            .find(|r| r.id == id && r.repository_id == repository_id)
            .ok_or_else(|| DomainError::NotFound("release".to_string()))?;
        release.draft = false;
        release.published_at = release.published_at.or(Some(Utc::now()));
        Ok(release.clone())
    }

    async fn delete(&self, id: Uuid, repository_id: Uuid) -> Result<(), DomainError> {
        let mut releases = self.releases.lock().unwrap();
        let before = releases.len();
        releases.retain(|r| !(r.id == id && r.repository_id == repository_id));
        if releases.len() == before {
            return Err(DomainError::NotFound("release".to_string()));
        }
        self.deleted_release_ids
            .lock()
            .unwrap()
            .push((id, repository_id));
        Ok(())
    }

    async fn create_asset(&self, new_asset: NewReleaseAsset) -> Result<ReleaseAsset, DomainError> {
        let asset = ReleaseAsset {
            id: new_asset.id,
            release_id: new_asset.release_id,
            filename: new_asset.filename,
            content_type: new_asset.content_type,
            size_bytes: new_asset.size_bytes,
            disk_path: new_asset.disk_path,
            uploaded_by: Some(new_asset.uploaded_by),
            created_at: Utc::now(),
        };
        self.assets.lock().unwrap().push(asset.clone());
        Ok(asset)
    }

    async fn list_assets(&self, release_id: Uuid) -> Result<Vec<ReleaseAsset>, DomainError> {
        let mut assets: Vec<ReleaseAsset> = filter_in(&self.assets, |a| a.release_id == release_id);
        assets.sort_by_key(|a| a.created_at);
        Ok(assets)
    }

    async fn find_asset(
        &self,
        id: Uuid,
        release_id: Uuid,
    ) -> Result<Option<ReleaseAsset>, DomainError> {
        Ok(find_in(&self.assets, |a| {
            a.id == id && a.release_id == release_id
        }))
    }

    async fn delete_asset(&self, id: Uuid, release_id: Uuid) -> Result<(), DomainError> {
        let mut assets = self.assets.lock().unwrap();
        let before = assets.len();
        assets.retain(|a| !(a.id == id && a.release_id == release_id));
        if assets.len() == before {
            return Err(DomainError::NotFound("release asset".to_string()));
        }
        self.deleted_asset_ids
            .lock()
            .unwrap()
            .push((id, release_id));
        Ok(())
    }
}

pub struct FakeStorage {
    writes: Mutex<Vec<(Uuid, Uuid, Uuid, String)>>,
    deleted: Mutex<Vec<String>>,
    deleted_for_repository: Mutex<Vec<Uuid>>,
    fail_deletes: bool,
}

impl FakeStorage {
    pub fn new() -> Self {
        Self {
            writes: Mutex::new(vec![]),
            deleted: Mutex::new(vec![]),
            deleted_for_repository: Mutex::new(vec![]),
            fail_deletes: false,
        }
    }

    /// Makes `delete` and `delete_all_for_repository` fail with an `Infrastructure` error.
    pub fn failing() -> Self {
        Self {
            fail_deletes: true,
            ..Self::new()
        }
    }

    pub fn writes(&self) -> Vec<(Uuid, Uuid, Uuid, String)> {
        self.writes.lock().unwrap().clone()
    }

    pub fn deleted(&self) -> Vec<String> {
        self.deleted.lock().unwrap().clone()
    }

    pub fn deleted_for_repository(&self) -> Vec<Uuid> {
        self.deleted_for_repository.lock().unwrap().clone()
    }
}

impl Default for FakeStorage {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ReleaseAssetStoragePort for FakeStorage {
    async fn write(
        &self,
        repository_id: Uuid,
        release_id: Uuid,
        asset_id: Uuid,
        sanitized_filename: &str,
        file: &mut dyn ferrisgit_domain::release_asset_storage::IncomingFile,
    ) -> Result<(String, u64), DomainError> {
        let mut size = 0;
        while let Some(piece) = file.next_piece().await? {
            size += piece.len() as u64;
        }
        self.writes.lock().unwrap().push((
            repository_id,
            release_id,
            asset_id,
            sanitized_filename.to_string(),
        ));
        let disk_path =
            format!("release-assets/{repository_id}/{release_id}/{asset_id}-{sanitized_filename}");
        Ok((disk_path, size))
    }

    fn absolute_path(&self, disk_path: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(disk_path)
    }

    async fn delete(&self, disk_path: &str) -> Result<(), DomainError> {
        if self.fail_deletes {
            return Err(DomainError::Infrastructure("disk error".to_string()));
        }
        self.deleted.lock().unwrap().push(disk_path.to_string());
        Ok(())
    }

    async fn delete_all_for_repository(&self, repository_id: Uuid) -> Result<(), DomainError> {
        if self.fail_deletes {
            return Err(DomainError::Infrastructure("disk error".to_string()));
        }
        self.deleted_for_repository
            .lock()
            .unwrap()
            .push(repository_id);
        Ok(())
    }
}

#[derive(Default)]
pub struct FakeTagCreator {
    created: Mutex<Vec<(String, String, String)>>,
    deleted: Mutex<Vec<(String, String)>>,
}

impl FakeTagCreator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn created(&self) -> Vec<(String, String, String)> {
        self.created.lock().unwrap().clone()
    }

    pub fn deleted(&self) -> Vec<(String, String)> {
        self.deleted.lock().unwrap().clone()
    }
}

#[async_trait]
impl TagCreatorPort for FakeTagCreator {
    async fn create_tag(
        &self,
        repository_disk_path: &str,
        tag_name: &str,
        target_commit_sha: &str,
    ) -> Result<(), DomainError> {
        self.created.lock().unwrap().push((
            repository_disk_path.to_string(),
            tag_name.to_string(),
            target_commit_sha.to_string(),
        ));
        Ok(())
    }

    async fn delete_tag(
        &self,
        repository_disk_path: &str,
        tag_name: &str,
    ) -> Result<(), DomainError> {
        self.deleted
            .lock()
            .unwrap()
            .push((repository_disk_path.to_string(), tag_name.to_string()));
        Ok(())
    }
}
