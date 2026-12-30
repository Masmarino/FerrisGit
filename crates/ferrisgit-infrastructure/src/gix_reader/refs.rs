use std::path::Path;

use super::{BranchInfoRaw, GitReadError, GixRepositoryReader, TagInfoRaw, open};

/// The branches and tags a repository can have. Nearly every page reads them all.
pub const MAX_REFS: usize = 20_000;

/// A tag can name another tag, and so on without end.
const MAX_NESTED_TAGS: usize = 10;

/// What a branch or a tag names in the end. The id of a tag when it is nested too deep.
fn peel(
    repo: &gix::Repository,
    reference: &mut gix::Reference<'_>,
) -> Result<gix::ObjectId, GitReadError> {
    let Some(id) = reference.try_id() else {
        return Ok(reference
            .peel_to_id()
            .map_err(GitReadError::other)?
            .detach());
    };
    let mut id = id.detach();
    for _ in 0..MAX_NESTED_TAGS {
        if repo.find_header(id).map_err(GitReadError::other)?.kind() != gix::object::Kind::Tag {
            break;
        }
        id = repo
            .find_tag(id)
            .map_err(GitReadError::other)?
            .target_id()
            .map_err(GitReadError::other)?
            .detach();
    }
    Ok(id)
}

impl GixRepositoryReader {
    /// Refuses `created` more branches and tags than the repository can have.
    pub fn check_room_for_refs(
        &self,
        disk_path: &Path,
        created: usize,
    ) -> Result<(), GitReadError> {
        let repo = open(disk_path)?;
        let references = repo.references().map_err(GitReadError::other)?;
        let branches = references.local_branches().map_err(GitReadError::other)?;
        let tags = references.tags().map_err(GitReadError::other)?;
        let present = branches.chain(tags).take(MAX_REFS + 1).count();
        if created > 0 && present + created > MAX_REFS {
            return Err(GitReadError::TooLarge(format!(
                "a repository has {MAX_REFS} branches and tags at most: delete some first"
            )));
        }
        Ok(())
    }

    pub fn list_branches(&self, disk_path: &Path) -> Result<Vec<BranchInfoRaw>, GitReadError> {
        let repo = open(disk_path)?;
        let default_branch_name = repo
            .head_name()
            .map_err(GitReadError::other)?
            .map(|name| name.shorten().to_string());

        let Ok(references) = repo.references() else {
            return Ok(Vec::new());
        };
        let Ok(local_branches) = references.local_branches() else {
            return Ok(Vec::new());
        };

        let mut branches = Vec::new();
        for reference in local_branches {
            let mut reference = reference.map_err(GitReadError::other)?;
            let name = reference.name().shorten().to_string();
            let tip_sha = peel(&repo, &mut reference)?.to_string();
            let is_default = default_branch_name.as_deref() == Some(name.as_str());
            branches.push(BranchInfoRaw {
                name,
                tip_sha,
                is_default,
            });
        }
        Ok(branches)
    }

    pub fn list_tags(&self, disk_path: &Path) -> Result<Vec<TagInfoRaw>, GitReadError> {
        let repo = open(disk_path)?;
        let Ok(references) = repo.references() else {
            return Ok(Vec::new());
        };
        let Ok(tags) = references.tags() else {
            return Ok(Vec::new());
        };

        let mut result = Vec::new();
        for reference in tags {
            let mut reference = reference.map_err(GitReadError::other)?;
            let name = reference.name().shorten().to_string();
            let object_sha = reference
                .try_id()
                .map(|id| id.to_string())
                .unwrap_or_default();
            let target_sha = peel(&repo, &mut reference)?.to_string();
            result.push(TagInfoRaw {
                name,
                target_sha,
                object_sha,
            });
        }
        Ok(result)
    }
}
