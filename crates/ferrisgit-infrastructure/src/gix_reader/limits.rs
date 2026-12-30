//! What reading a repository may cost. Whoever can push chooses its content, and a few kilobytes of pack can hold ten
//! billion paths (a tree that names another one ten times, ten levels deep) or gigabytes of the same byte. Everything
//! that walks folders or loads files goes through these limits.

use super::GitReadError;

/// The largest file that is shown, compared or parsed.
pub const MAX_TEXT_BYTES: u64 = 1024 * 1024;

/// The most memory a single object may take, folders included. The last line of defence: `MAX_TEXT_BYTES` comes first.
pub(super) const MAX_OBJECT_BYTES: usize = 64 * 1024 * 1024;

const MAX_ENTRIES: usize = 200_000;
/// All the paths a walk keeps: a name has no maximum length in Git.
const MAX_PATH_BYTES: usize = 32 * 1024 * 1024;
/// The walks call themselves for each folder, so this also keeps them off the end of the stack.
const MAX_DEPTH: usize = 128;

/// What is left of a walk through folders.
pub(super) struct WalkBudget {
    entries: usize,
    path_bytes: usize,
}

impl WalkBudget {
    pub(super) fn new() -> Self {
        Self::with_entries(MAX_ENTRIES)
    }

    pub(super) fn with_entries(entries: usize) -> Self {
        Self {
            entries,
            path_bytes: MAX_PATH_BYTES,
        }
    }

    /// For what a `git` command is about to go through: nothing is kept here, and git takes less memory for a file.
    pub(super) fn for_git() -> Self {
        Self {
            entries: 1_000_000,
            path_bytes: 4 * MAX_PATH_BYTES,
        }
    }

    /// To call on every entry, folders included, whether it is kept or not.
    pub(super) fn entry(&mut self) -> Result<(), GitReadError> {
        self.entries = self.entries.checked_sub(1).ok_or_else(too_many_files)?;
        Ok(())
    }

    /// To call before building a path.
    pub(super) fn path(&mut self, bytes: usize) -> Result<(), GitReadError> {
        self.path_bytes = self
            .path_bytes
            .checked_sub(bytes)
            .ok_or_else(too_many_files)?;
        Ok(())
    }

    pub(super) fn depth(&self, depth: usize) -> Result<(), GitReadError> {
        if depth > MAX_DEPTH {
            return Err(GitReadError::TooLarge(format!(
                "folders are nested more than {MAX_DEPTH} levels deep"
            )));
        }
        Ok(())
    }
}

/// The start of `text`, `max_bytes` at most, with an ellipsis when it was cut.
pub(super) fn shorten(mut text: String, max_bytes: usize) -> String {
    if text.len() > max_bytes {
        text.truncate(text.floor_char_boundary(max_bytes));
        text.push('…');
    }
    text
}

fn too_many_files() -> GitReadError {
    GitReadError::TooLarge("there are too many files to go through".to_string())
}

/// The object, unless it is larger than `MAX_TEXT_BYTES`: its size is read from its header, without loading it.
pub(super) fn text_object(
    repo: &gix::Repository,
    id: gix::ObjectId,
) -> Result<Vec<u8>, GitReadError> {
    if object_size(repo, id)? > MAX_TEXT_BYTES {
        return Err(GitReadError::TooLarge(
            "the file is larger than 1 MiB".to_string(),
        ));
    }
    load(repo, id)
}

pub(super) fn object_size(repo: &gix::Repository, id: gix::ObjectId) -> Result<u64, GitReadError> {
    Ok(repo.find_header(id).map_err(GitReadError::other)?.size())
}

pub(super) fn load(repo: &gix::Repository, id: gix::ObjectId) -> Result<Vec<u8>, GitReadError> {
    let mut object = repo.find_object(id).map_err(GitReadError::other)?;
    Ok(std::mem::take(&mut object.data))
}
