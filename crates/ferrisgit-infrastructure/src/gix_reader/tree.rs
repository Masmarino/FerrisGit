use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use super::limits::{WalkBudget, object_size, text_object};
use super::{
    GitReadError, GixRepositoryReader, TreeEntryInfo, commit_by_sha, commit_info,
    newest_first_walk, open, walked_commit,
};

/// Commits walked to find the one that last touched it. Past this `last_commit` is None, on
/// purpose: there is no full-history fallback.
const LAST_COMMIT_SEARCH_WINDOW: usize = 200;
/// A larger folder is listed without its last commits.
const MAX_ENTRIES_WITH_LAST_COMMIT: usize = 5_000;
/// Past this, the entries whose last commit isn't found yet are listed without it.
const LAST_COMMIT_SEARCH_TIME: Duration = Duration::from_secs(2);

impl GixRepositoryReader {
    /// `path` empty means the repo root, `revision` is a commit SHA already resolved by the caller. `Ok(None)` for
    /// an unresolvable revision, a missing path, or a path that is a file.
    pub fn list_tree_at_revision(
        &self,
        disk_path: &Path,
        revision: &str,
        path: &str,
    ) -> Result<Option<Vec<TreeEntryInfo>>, GitReadError> {
        self.list_tree_at_revision_with_window(disk_path, revision, path, LAST_COMMIT_SEARCH_WINDOW)
    }

    /// Same entries and order, but every `last_commit` is None (no history walk).
    pub fn list_tree_names_at_revision(
        &self,
        disk_path: &Path,
        revision: &str,
        path: &str,
    ) -> Result<Option<Vec<TreeEntryInfo>>, GitReadError> {
        self.list_tree_at_revision_with_window(disk_path, revision, path, 0)
    }

    /// With an explicit search window (0 skips the lookup), so tests can use a small one.
    pub fn list_tree_at_revision_with_window(
        &self,
        disk_path: &Path,
        revision: &str,
        path: &str,
        last_commit_window: usize,
    ) -> Result<Option<Vec<TreeEntryInfo>>, GitReadError> {
        let repo = open(disk_path)?;
        let Some(commit) = commit_by_sha(&repo, revision) else {
            return Ok(None);
        };
        let root_tree = commit.tree().map_err(GitReadError::other)?;

        let tree = if path.is_empty() {
            root_tree
        } else {
            let Some(entry) = root_tree
                .lookup_entry_by_path(path)
                .map_err(GitReadError::other)?
            else {
                return Ok(None);
            };
            if !entry.mode().is_tree() {
                return Ok(None);
            }
            let Ok(object) = entry.object() else {
                return Ok(None);
            };
            object.into_tree()
        };

        let mut budget = WalkBudget::new();
        let mut entries = Vec::new();
        for entry in tree.iter() {
            budget.entry()?;
            let entry = entry.map_err(GitReadError::other)?;
            budget.path(entry.filename().len())?;
            entries.push(TreeEntryInfo {
                name: entry.filename().to_string(),
                is_dir: entry.mode().is_tree(),
                last_commit: None,
            });
        }
        if last_commit_window > 0 && entries.len() <= MAX_ENTRIES_WITH_LAST_COMMIT {
            find_last_commits(&repo, commit.id, path, &mut entries, last_commit_window)?;
        }
        Ok(Some(entries))
    }

    /// The files of a commit at most `max_depth` folders down, breadth first so that a cut at `limit` keeps the shallow
    /// ones. Folders are listed too, with a trailing `/`, and those named in `skip` are listed without being entered.
    /// `Ok(None)` for a revision that does not resolve to a commit.
    pub fn list_files_at_revision(
        &self,
        disk_path: &Path,
        revision: &str,
        max_depth: usize,
        skip: &[&str],
        limit: usize,
    ) -> Result<Option<Vec<String>>, GitReadError> {
        let repo = open(disk_path)?;
        let Some(commit) = commit_by_sha(&repo, revision) else {
            return Ok(None);
        };
        let root = commit.tree().map_err(GitReadError::other)?;
        let mut budget = WalkBudget::new();
        let mut paths = Vec::new();
        let mut folders = std::collections::VecDeque::from([(String::new(), root.id, 0usize)]);
        while let Some((dir, tree_id, depth)) = folders.pop_front() {
            let tree = repo.find_tree(tree_id).map_err(GitReadError::other)?;
            for entry in tree.iter() {
                // What isn't listed, a submodule, counts too.
                if budget.entry().is_err() {
                    return Ok(Some(paths));
                }
                let entry = entry.map_err(GitReadError::other)?;
                let name = entry.filename().to_string();
                let path = if dir.is_empty() {
                    name.clone()
                } else {
                    format!("{dir}/{name}")
                };
                let mode = entry.mode();
                if mode.is_tree() {
                    if depth < max_depth && !skip.contains(&name.as_str()) {
                        folders.push_back((path.clone(), entry.oid().to_owned(), depth + 1));
                    }
                    paths.push(format!("{path}/"));
                } else if mode.is_blob() || mode.is_link() {
                    paths.push(path);
                }
                if paths.len() >= limit {
                    return Ok(Some(paths));
                }
            }
        }
        Ok(Some(paths))
    }

    /// The text of each path that is a UTF-8 file of at most `max_bytes`, read in a single opening of the repository. A
    /// file over the limit is measured from its object header and never loaded. A missing path, a folder, or a revision
    /// that does not resolve is left out.
    pub fn read_text_files_at_revision(
        &self,
        disk_path: &Path,
        revision: &str,
        paths: &[String],
        max_bytes: usize,
    ) -> Result<std::collections::BTreeMap<String, String>, GitReadError> {
        let mut texts = std::collections::BTreeMap::new();
        let repo = open(disk_path)?;
        let Some(commit) = commit_by_sha(&repo, revision) else {
            return Ok(texts);
        };
        let tree = commit.tree().map_err(GitReadError::other)?;
        for path in paths {
            let Some(entry) = tree
                .lookup_entry_by_path(path)
                .map_err(GitReadError::other)?
            else {
                continue;
            };
            if entry.mode().is_tree() {
                continue;
            }
            let id = entry.object_id();
            let size = repo.find_header(id).map_err(GitReadError::other)?.size();
            if size > max_bytes as u64 {
                continue;
            }
            let blob = repo.find_object(id).map_err(GitReadError::other)?;
            if let Ok(text) = String::from_utf8(blob.data.clone()) {
                texts.insert(path.clone(), text);
            }
        }
        Ok(texts)
    }

    /// `Ok(None)` for a missing file or a revision that doesn't exist or isn't a commit, so a malformed sha
    /// doesn't turn into a 500. A file over `MAX_TEXT_BYTES` is refused without being loaded.
    pub fn read_file_at_revision(
        &self,
        disk_path: &Path,
        revision: &str,
        path: &str,
    ) -> Result<Option<Vec<u8>>, GitReadError> {
        let repo = open(disk_path)?;
        let Some(blob_id) = file_blob_id(&repo, revision, path)? else {
            return Ok(None);
        };
        text_object(&repo, blob_id).map(Some)
    }

    /// Reads only the object header, so oversized blobs can be rejected before loading them. `Ok(None)` in the
    /// same cases as `read_file_at_revision`.
    pub fn blob_size_at_revision(
        &self,
        disk_path: &Path,
        revision: &str,
        path: &str,
    ) -> Result<Option<u64>, GitReadError> {
        let repo = open(disk_path)?;
        let Some(blob_id) = file_blob_id(&repo, revision, path)? else {
            return Ok(None);
        };
        object_size(&repo, blob_id).map(Some)
    }
}

/// `None` when the commit or the path is missing, or the path is a directory.
fn file_blob_id(
    repo: &gix::Repository,
    revision: &str,
    path: &str,
) -> Result<Option<gix::ObjectId>, GitReadError> {
    let Some(commit) = commit_by_sha(repo, revision) else {
        return Ok(None);
    };
    let tree = commit.tree().map_err(GitReadError::other)?;
    let Some(entry) = tree
        .lookup_entry_by_path(path)
        .map_err(GitReadError::other)?
    else {
        return Ok(None);
    };
    if entry.mode().is_tree() {
        return Ok(None);
    }
    Ok(Some(entry.object_id()))
}

/// Gives each entry of the folder `dir` the newest commit, among the `window` most recent, where it differs from the
/// commit's first parent (it always does in a root commit). One walk for the whole folder.
fn find_last_commits(
    repo: &gix::Repository,
    start_id: gix::ObjectId,
    dir: &str,
    entries: &mut [TreeEntryInfo],
    window: usize,
) -> Result<(), GitReadError> {
    let deadline = Instant::now() + LAST_COMMIT_SEARCH_TIME;
    let mut missing: HashMap<String, &mut TreeEntryInfo> = entries
        .iter_mut()
        .map(|entry| (entry.name.clone(), entry))
        .collect();
    for info in newest_first_walk(repo, [start_id])?.take(window) {
        if missing.is_empty() || Instant::now() > deadline {
            break;
        }
        let commit = walked_commit(info)?;
        let parent = match commit.parent_ids().next() {
            Some(parent_id) => {
                let Ok(parent_object) = repo.find_object(parent_id) else {
                    continue;
                };
                let Ok(parent_commit) = parent_object.try_into_commit() else {
                    continue;
                };
                Some(parent_commit)
            }
            None => None,
        };
        let current = folder_id(&commit, dir)?;
        let before = parent.map(|p| folder_id(&p, dir)).transpose()?.flatten();
        if current == before {
            continue;
        }
        let (current, before) = (entry_ids(repo, current)?, entry_ids(repo, before)?);
        let changed: Vec<String> = missing
            .keys()
            .filter(|name| current.get(*name) != before.get(*name))
            .cloned()
            .collect();
        if changed.is_empty() {
            continue;
        }
        let info = commit_info(&commit)?;
        for name in changed {
            if let Some(entry) = missing.remove(&name) {
                entry.last_commit = Some(info.clone());
            }
        }
    }
    Ok(())
}

/// The folder at `dir` in a commit, empty for its root. `None` when it isn't there, or isn't a folder.
fn folder_id(commit: &gix::Commit<'_>, dir: &str) -> Result<Option<gix::ObjectId>, GitReadError> {
    if dir.is_empty() {
        let id = commit.tree_id().map_err(GitReadError::other)?;
        return Ok(Some(id.detach()));
    }
    Ok(commit
        .tree()
        .map_err(GitReadError::other)?
        .lookup_entry_by_path(dir)
        .map_err(GitReadError::other)?
        .filter(|entry| entry.mode().is_tree())
        .map(|entry| entry.object_id()))
}

fn entry_ids(
    repo: &gix::Repository,
    folder: Option<gix::ObjectId>,
) -> Result<HashMap<String, gix::ObjectId>, GitReadError> {
    let mut budget = WalkBudget::new();
    let mut ids = HashMap::new();
    let Some(folder) = folder else {
        return Ok(ids);
    };
    for entry in repo.find_tree(folder).map_err(GitReadError::other)?.iter() {
        // Another commit's folder may be larger than the one listed. What is past the limit counts as absent.
        if budget.entry().is_err() {
            break;
        }
        let entry = entry.map_err(GitReadError::other)?;
        ids.insert(entry.filename().to_string(), entry.oid().to_owned());
    }
    Ok(ids)
}
