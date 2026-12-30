//! Read-only access to bare repositories through `gix`, split by what is read.

mod diff;
mod graph;
mod history;
mod languages;
mod limits;
mod refs;
mod tree;
mod wiki;

#[cfg(test)]
mod tests;

use schemars::JsonSchema;
use std::collections::BTreeSet;
use std::fmt::Display;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use ferrisgit_domain::error::DomainError;
use serde::Serialize;
use tokio::sync::Semaphore;

pub use limits::MAX_TEXT_BYTES;
pub use refs::MAX_REFS;

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommitInfo {
    pub sha: String,
    pub message: String,
    pub author_name: String,
    pub author_email: String,
    pub committed_at: DateTime<Utc>,
}

/// What a branch has over another.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BranchComparison {
    pub commits: Vec<CommitInfo>,
    /// Commits of the other branch it doesn't have.
    pub behind: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TreeEntryInfo {
    pub name: String,
    pub is_dir: bool,
    pub last_commit: Option<CommitInfo>,
}

#[derive(Debug, Clone, Serialize, PartialEq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContributorInfo {
    pub name: String,
    pub email: String,
    pub commit_count: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LanguageStat {
    pub name: String,
    pub bytes: u64,
    pub percentage: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchInfoRaw {
    pub name: String,
    pub tip_sha: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInfoRaw {
    pub name: String,
    pub target_sha: String,
    pub object_sha: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BranchGraph {
    pub default_branch: String,
    /// Newest first, along the first parents.
    pub commits: Vec<GraphCommit>,
    pub branches: Vec<BranchLane>,
    /// Branches with commits of their own, `branches` only has the latest ones.
    pub open_branch_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphCommit {
    #[serde(flatten)]
    pub commit: CommitInfo,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BranchLane {
    /// `null` for a branch deleted once merged.
    pub name: Option<String>,
    /// Newest first.
    pub commits: Vec<CommitInfo>,
    pub fork_sha: Option<String>,
    /// The commit of the default branch that merged it.
    pub merge_sha: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WikiPageInfoRaw {
    pub slug: String,
}

#[derive(Debug, Clone)]
pub struct WikiPageContentRaw {
    pub content: String,
    pub head_sha: String,
}

#[derive(Debug, Clone)]
pub struct WikiRevisionRaw {
    pub commit_sha: String,
    pub author_name: String,
    pub author_email: String,
    pub committed_at: DateTime<Utc>,
    pub message: String,
}

#[derive(Debug, thiserror::Error)]
pub enum GitReadError {
    #[error("failed to open repository: {0}")]
    Open(String),
    #[error("git read error: {0}")]
    Other(String),
    /// What the repository holds costs too much to read (see `limits`): its owner's doing, not a failure of the server.
    #[error("{0}")]
    TooLarge(String),
}

impl GitReadError {
    fn other(error: impl Display) -> Self {
        Self::Other(error.to_string())
    }
}

impl From<GitReadError> for DomainError {
    fn from(error: GitReadError) -> Self {
        match error {
            GitReadError::TooLarge(reason) => DomainError::Validation(reason),
            other => DomainError::Infrastructure(other.to_string()),
        }
    }
}

/// How many reads run at once: each one has limits, on the memory it takes among others, and they add up.
static READ_PLACES: Semaphore = Semaphore::const_new(16);
/// How long a read waits for its turn before its caller is told to come back later.
const READ_TURN_TIMEOUT: Duration = Duration::from_secs(30);

/// Runs a read off the async executor: it is synchronous disk work, and once deadlocked a `#[sqlx::test]` runtime.
/// Every read goes through here.
pub async fn reading<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, GitReadError> + Send + 'static,
) -> Result<T, DomainError> {
    let place = tokio::time::timeout(READ_TURN_TIMEOUT, READ_PLACES.acquire())
        .await
        .map_err(|_| {
            DomainError::ServiceUnavailable("the server is busy, try again later".to_string())
        })?
        .map_err(crate::error::infra)?;
    // The place goes with the work, which nothing stops: a client that leaves doesn't make room for another read.
    let work = move || {
        let _place = place;
        work()
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(crate::error::infra)?
        .map_err(DomainError::from)
}

#[derive(Debug, Clone, PartialEq)]
pub enum FileChangeKindRaw {
    Added,
    Modified,
    Deleted,
    Binary,
    /// Not compared: too large on its own, or once the files before it are.
    TooLarge,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DiffLineKindRaw {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffLineRaw {
    pub kind: DiffLineKindRaw,
    pub content: String,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HunkRaw {
    pub lines: Vec<DiffLineRaw>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileDiffRaw {
    pub path: String,
    pub change: FileChangeKindRaw,
    pub hunks: Vec<HunkRaw>,
}

/// When a repository was last worked on.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Activity {
    pub days: BTreeSet<NaiveDate>,
    pub last_commit_at: Option<DateTime<Utc>>,
}

pub struct GixRepositoryReader;

fn open(disk_path: &Path) -> Result<gix::Repository, GitReadError> {
    let options = gix::open::Options::default().config_overrides([
        format!("gitoxide.objects.allocLimit={}", limits::MAX_OBJECT_BYTES),
        // Reads the objects as they are, whatever `refs/replace/` says.
        "core.useReplaceRefs=false".to_string(),
    ]);
    gix::open_opts(disk_path, options).map_err(|e| GitReadError::Open(e.to_string()))
}

/// The commit with this full 40-character hex id. A malformed id, an unknown object or a non-commit all
/// give `None`, so a bad sha doesn't turn into a 500.
fn commit_by_sha<'repo>(repo: &'repo gix::Repository, sha: &str) -> Option<gix::Commit<'repo>> {
    let id = gix::ObjectId::from_hex(sha.as_bytes()).ok()?;
    repo.find_object(id).ok()?.try_into_commit().ok()
}

fn newest_first_walk(
    repo: &gix::Repository,
    starts: impl IntoIterator<Item = gix::ObjectId>,
) -> Result<gix::revision::Walk<'_>, GitReadError> {
    repo.rev_walk(starts)
        .sorting(gix::revision::walk::Sorting::ByCommitTime(
            gix::traverse::commit::simple::CommitTimeOrder::NewestFirst,
        ))
        .all()
        .map_err(GitReadError::other)
}

/// The history of `tip` without what `other` already has.
fn commits_missing_from(
    repo: &gix::Repository,
    tip: gix::ObjectId,
    other: gix::ObjectId,
) -> Result<gix::revision::Walk<'_>, GitReadError> {
    repo.rev_walk([tip])
        .with_hidden([other])
        .sorting(gix::revision::walk::Sorting::ByCommitTime(
            gix::traverse::commit::simple::CommitTimeOrder::NewestFirst,
        ))
        .all()
        .map_err(GitReadError::other)
}

fn walked_commit<'repo>(
    info: Result<gix::revision::walk::Info<'repo>, impl Display>,
) -> Result<gix::Commit<'repo>, GitReadError> {
    info.map_err(GitReadError::other)?
        .object()
        .map_err(GitReadError::other)
}

/// Git sets no length for these, and a page shows many of them.
const MAX_SUMMARY_BYTES: usize = 1000;
const MAX_AUTHOR_BYTES: usize = 255;

fn commit_info(commit: &gix::Commit<'_>) -> Result<CommitInfo, GitReadError> {
    let decoded = commit.decode().map_err(GitReadError::other)?;
    let author = decoded.author().map_err(GitReadError::other)?;
    let seconds = author.time().map_err(GitReadError::other)?.seconds;
    Ok(CommitInfo {
        sha: commit.id.to_string(),
        message: limits::shorten(decoded.message().summary().to_string(), MAX_SUMMARY_BYTES),
        author_name: limits::shorten(author.name.to_string(), MAX_AUTHOR_BYTES),
        author_email: limits::shorten(author.email.to_string(), MAX_AUTHOR_BYTES),
        committed_at: DateTime::from_timestamp(seconds, 0).unwrap_or_default(),
    })
}

fn id_at_path(tree: &gix::Tree<'_>, path: &str) -> Result<Option<gix::ObjectId>, GitReadError> {
    Ok(tree
        .lookup_entry_by_path(path)
        .map_err(GitReadError::other)?
        .map(|entry| entry.object_id()))
}
