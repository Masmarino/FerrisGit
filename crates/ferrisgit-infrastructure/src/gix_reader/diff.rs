use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

use gix::prelude::ObjectIdExt;

use super::limits::{MAX_TEXT_BYTES, WalkBudget, load};
use super::{
    DiffLineKindRaw, DiffLineRaw, FileChangeKindRaw, FileDiffRaw, GitReadError,
    GixRepositoryReader, HunkRaw, commit_by_sha, history::resolve_commit_in, open,
};

/// What a whole diff loads and holds at most. The files that come once it is spent are named and not compared.
const MAX_DIFF_BYTES: u64 = 32 * 1024 * 1024;
const MAX_DIFF_LINES: usize = 400_000;
/// Comparing two files that share nothing takes a time that grows with the square of their size. Past this, `similar`
/// settles for a coarser diff, still a right one.
const MAX_DIFF_TIME: Duration = Duration::from_secs(10);
const MAX_FILE_DIFF_TIME: Duration = Duration::from_secs(2);

impl GixRepositoryReader {
    /// The files that differ between two commits, sorted. `Ok(None)` when a revision doesn't exist or isn't a commit, or
    /// when there are too many to tell.
    /// Folders whose tree is the same on both sides aren't entered, so that a small change in a large repository stays
    /// cheap: a push waits for this.
    pub fn changed_paths(
        &self,
        disk_path: &Path,
        base: &str,
        head: &str,
    ) -> Result<Option<Vec<String>>, GitReadError> {
        let repo = open(disk_path)?;
        let tree_of = |sha: &str| {
            commit_by_sha(&repo, sha)
                .map(|commit| commit.tree_id().map(|id| id.detach()))
                .transpose()
                .map_err(GitReadError::other)
        };
        let (Some(base_tree), Some(head_tree)) = (tree_of(base)?, tree_of(head)?) else {
            return Ok(None);
        };
        match changed_files(&repo, base_tree, head_tree) {
            Ok(files) => Ok(Some(files.into_keys().collect())),
            Err(GitReadError::TooLarge(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Refuses a merge that `git merge-tree` would take too much memory for: it goes through every folder that differs from
    /// the common ancestor, on either side, without a limit of its own. `base` is that ancestor when it isn't computed. A
    /// revision that doesn't resolve, or no ancestor, is left for git to report.
    pub fn check_merge(
        &self,
        disk_path: &Path,
        base: Option<&str>,
        ours: &str,
        theirs: &str,
    ) -> Result<(), GitReadError> {
        let repo = open(disk_path)?;
        let (Some(ours), Some(theirs)) = (
            resolve_commit_in(&repo, ours),
            resolve_commit_in(&repo, theirs),
        ) else {
            return Ok(());
        };
        let bases: Vec<gix::ObjectId> = match base {
            Some(base) => resolve_commit_in(&repo, base).into_iter().collect(),
            None => repo
                .merge_bases_many(ours, &[theirs])
                .map_err(GitReadError::other)?
                .into_iter()
                .map(|id| id.detach())
                .collect(),
        };
        let tree_of = |id: gix::ObjectId| commit_tree(id.attach(&repo));
        let mut budget = WalkBudget::for_git();
        for base in bases {
            for side in [ours, theirs] {
                collect_changed_files(
                    &repo,
                    (Some(tree_of(base)?), Some(tree_of(side)?)),
                    ("", 0),
                    &mut budget,
                    &mut |_, _| {},
                )?;
            }
        }
        Ok(())
    }

    /// Refuses a commit that `git read-tree` would take too much memory for: it lists every file.
    pub fn check_tree(&self, disk_path: &Path, revision: &str) -> Result<(), GitReadError> {
        let repo = open(disk_path)?;
        let Some(commit) = resolve_commit_in(&repo, revision) else {
            return Ok(());
        };
        let mut budget = WalkBudget::for_git();
        let mut folders = vec![(commit_tree(commit.attach(&repo))?, 0usize, 0usize)];
        while let Some((folder, prefix, depth)) = folders.pop() {
            budget.depth(depth)?;
            for entry in repo.find_tree(folder).map_err(GitReadError::other)?.iter() {
                budget.entry()?;
                let entry = entry.map_err(GitReadError::other)?;
                let length = prefix + 1 + entry.filename().len();
                budget.path(length)?;
                if entry.mode().is_tree() {
                    folders.push((entry.oid().to_owned(), length, depth + 1));
                }
            }
        }
        Ok(())
    }

    /// Diffs the merge base of the two branches against the source tip. Line diffs come from `similar`. Both sides are
    /// chosen by whoever pushes, so every step is bounded (see `limits`).
    pub fn diff_branches(
        &self,
        disk_path: &Path,
        source_branch: &str,
        target_branch: &str,
    ) -> Result<Vec<FileDiffRaw>, GitReadError> {
        let repo = open(disk_path)?;
        let branch_tip = |branch: &str| {
            repo.find_reference(&format!("refs/heads/{branch}"))
                .map_err(GitReadError::other)?
                .peel_to_id()
                .map_err(GitReadError::other)
        };
        let source_id = branch_tip(source_branch)?;
        let target_id = branch_tip(target_branch)?;
        // Branches with unrelated histories have no merge base to diff against.
        let merge_base_id = repo
            .merge_base(source_id, target_id)
            .map_err(GitReadError::other)?
            .ok_or_else(|| {
                GitReadError::other(format!(
                    "{source_branch} and {target_branch} have no common ancestor"
                ))
            })?;

        let changed = changed_files(&repo, commit_tree(merge_base_id)?, commit_tree(source_id)?)?;
        let deadline = Instant::now() + MAX_DIFF_TIME;
        let mut bytes_left = MAX_DIFF_BYTES;
        let mut lines_left = MAX_DIFF_LINES;
        let mut diffs = Vec::new();
        for (path, FileIds { old, new }) in changed {
            // Only its mode changed.
            if old == new {
                continue;
            }
            let mut size = 0;
            let mut largest = 0;
            let mut submodule = false;
            for id in [old, new].into_iter().flatten() {
                match repo.try_find_header(id).map_err(GitReadError::other)? {
                    Some(header) => {
                        size += header.size();
                        largest = largest.max(header.size());
                    }
                    // The commit of another repository.
                    None => submodule = true,
                }
            }
            let not_compared = |path| FileDiffRaw {
                path,
                change: FileChangeKindRaw::TooLarge,
                hunks: vec![],
            };
            if submodule || largest > MAX_TEXT_BYTES || size > bytes_left {
                diffs.push(not_compared(path));
                continue;
            }
            bytes_left -= size;
            let read = |id: Option<gix::ObjectId>| id.map(|id| load(&repo, id)).transpose();
            let (old_content, new_content) = (read(old)?, read(new)?);
            let change = match (old, new) {
                (None, _) => FileChangeKindRaw::Added,
                (_, None) => FileChangeKindRaw::Deleted,
                _ => FileChangeKindRaw::Modified,
            };

            let is_binary = [&old_content, &new_content]
                .iter()
                .filter_map(|c| c.as_ref())
                .any(|c| c.contains(&0));
            if is_binary {
                diffs.push(FileDiffRaw {
                    path,
                    change: FileChangeKindRaw::Binary,
                    hunks: vec![],
                });
                continue;
            }

            let lines_of = |content: &Option<Vec<u8>>| {
                content
                    .iter()
                    .flatten()
                    .filter(|byte| **byte == b'\n')
                    .count()
                    + 1
            };
            let line_count = lines_of(&old_content) + lines_of(&new_content);
            if line_count > lines_left {
                diffs.push(not_compared(path));
                continue;
            }
            lines_left -= line_count;

            let old_text = old_content
                .as_deref()
                .map(String::from_utf8_lossy)
                .unwrap_or_default();
            let new_text = new_content
                .as_deref()
                .map(String::from_utf8_lossy)
                .unwrap_or_default();
            let text_diff = similar::TextDiff::configure()
                .deadline(deadline.min(Instant::now() + MAX_FILE_DIFF_TIME))
                .diff_lines(old_text.as_ref(), new_text.as_ref());
            let lines: Vec<DiffLineRaw> = text_diff
                .iter_all_changes()
                .map(|change| {
                    let kind = match change.tag() {
                        similar::ChangeTag::Equal => DiffLineKindRaw::Context,
                        similar::ChangeTag::Insert => DiffLineKindRaw::Added,
                        similar::ChangeTag::Delete => DiffLineKindRaw::Removed,
                    };
                    DiffLineRaw {
                        kind,
                        content: change.to_string(),
                        old_line: change.old_index().map(|i| i as u32 + 1),
                        new_line: change.new_index().map(|i| i as u32 + 1),
                    }
                })
                .collect();
            diffs.push(FileDiffRaw {
                path,
                change,
                hunks: vec![HunkRaw { lines }],
            });
        }
        Ok(diffs)
    }
}

type TreeEntry = (gix::ObjectId, gix::objs::tree::EntryMode);

/// A file on both sides of a comparison, `None` where it isn't there.
#[derive(Default)]
struct FileIds {
    old: Option<gix::ObjectId>,
    new: Option<gix::ObjectId>,
}

/// The files that differ between two trees, by path.
fn changed_files(
    repo: &gix::Repository,
    old: gix::ObjectId,
    new: gix::ObjectId,
) -> Result<BTreeMap<String, FileIds>, GitReadError> {
    let mut files = BTreeMap::new();
    collect_changed_files(
        repo,
        (Some(old), Some(new)),
        ("", 0),
        &mut WalkBudget::new(),
        &mut |path, ids| {
            files.insert(path, ids);
        },
    )?;
    Ok(files)
}

/// What a tree holds, by name. `None` is a folder that isn't there.
fn tree_entries(
    repo: &gix::Repository,
    tree: Option<gix::ObjectId>,
    budget: &mut WalkBudget,
) -> Result<BTreeMap<String, TreeEntry>, GitReadError> {
    let mut entries = BTreeMap::new();
    let Some(tree) = tree else {
        return Ok(entries);
    };
    let tree = repo
        .find_object(tree)
        .map_err(GitReadError::other)?
        .into_tree();
    for entry in tree.iter() {
        budget.entry()?;
        let entry = entry.map_err(GitReadError::other)?;
        entries.insert(
            entry.filename().to_string(),
            (entry.oid().to_owned(), entry.mode()),
        );
    }
    Ok(entries)
}

/// A folder missing on one side counts as empty, so that all it holds on the other side is listed. Folders that are the
/// same on both sides aren't entered.
fn collect_changed_files(
    repo: &gix::Repository,
    (old_tree, new_tree): (Option<gix::ObjectId>, Option<gix::ObjectId>),
    (prefix, depth): (&str, usize),
    budget: &mut WalkBudget,
    found: &mut dyn FnMut(String, FileIds),
) -> Result<(), GitReadError> {
    budget.depth(depth)?;
    let old_entries = tree_entries(repo, old_tree, budget)?;
    let new_entries = tree_entries(repo, new_tree, budget)?;
    let names: BTreeSet<&String> = old_entries.keys().chain(new_entries.keys()).collect();
    for name in names {
        let old = old_entries.get(name);
        let new = new_entries.get(name);
        if old == new {
            continue;
        }
        budget.path(prefix.len() + 1 + name.len())?;
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let folder_of =
            |side: Option<&TreeEntry>| side.filter(|(_, mode)| mode.is_tree()).map(|(id, _)| *id);
        let folders = (folder_of(old), folder_of(new));
        if folders != (None, None) {
            collect_changed_files(repo, folders, (&path, depth + 1), budget, found)?;
        }
        // A file on either side has changed, even when a folder took its place.
        let file_of =
            |side: Option<&TreeEntry>| side.filter(|(_, mode)| !mode.is_tree()).map(|(id, _)| *id);
        let ids = FileIds {
            old: file_of(old),
            new: file_of(new),
        };
        if ids.old.is_some() || ids.new.is_some() {
            found(path, ids);
        }
    }
    Ok(())
}

fn commit_tree(id: gix::Id<'_>) -> Result<gix::ObjectId, GitReadError> {
    Ok(id
        .object()
        .map_err(GitReadError::other)?
        .into_commit()
        .tree_id()
        .map_err(GitReadError::other)?
        .detach())
}
