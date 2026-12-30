use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::{OwnedSemaphorePermit, mpsc};

use crate::git_cli::{MAX_TRANSFER_MEMORY_BYTES, NO_REPLACEMENTS, limit_memory};

#[derive(Debug, thiserror::Error)]
pub enum GitBackendError {
    #[error("git command failed to start: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("malformed CGI response from git http-backend")]
    MalformedCgiResponse,
    #[error("git http-backend timed out")]
    Timeout,
}

pub struct SmartHttpRequest {
    pub path_info: String,
    pub method: String,
    pub query_string: String,
    pub content_type: String,
    /// The body is compressed: `git` does it for a fetch that names many commits.
    pub gzip: bool,
    pub body: Bytes,
    /// Kept until the answer has been sent, or given up.
    pub places: Vec<OwnedSemaphorePermit>,
}

pub struct SmartHttpResponse {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: SmartHttpBody,
}

/// The answer of `git http-backend`, as it comes: a clone can be larger than the memory. A piece is read once the one
/// before it is taken, and git is stopped when nobody takes them any more.
pub struct SmartHttpBody {
    chunks: mpsc::Receiver<Bytes>,
    complete: Arc<AtomicBool>,
}

impl SmartHttpBody {
    /// `None` at the end, an error when the answer was cut before it.
    async fn next(&mut self) -> Option<std::io::Result<Bytes>> {
        match self.chunks.recv().await {
            Some(chunk) => Some(Ok(chunk)),
            None if self.complete.swap(true, Ordering::AcqRel) => None,
            None => Some(Err(std::io::Error::other("the answer of git was cut"))),
        }
    }

    pub async fn read_all(mut self) -> std::io::Result<Vec<u8>> {
        let mut whole = Vec::new();
        while let Some(chunk) = self.next().await {
            whole.extend_from_slice(&chunk?);
        }
        Ok(whole)
    }

    pub fn into_stream(self) -> impl futures::Stream<Item = std::io::Result<Bytes>> + Send {
        futures::stream::unfold(self, |mut body| async move {
            body.next().await.map(|chunk| (chunk, body))
        })
    }
}

/// Long on purpose: this only stops a hung git (corrupt repository, disk trouble), and storing a large push takes minutes.
const GIT_SILENCE: Duration = Duration::from_secs(600);
/// A client that stops reading gives its place back.
const CLIENT_SILENCE: Duration = Duration::from_secs(60);
/// Longer than any request that writes to a repository.
pub const LEFTOVER_AGE: Duration = Duration::from_secs(3 * 60 * 60);
const MAX_ANSWER_TIME: Duration = Duration::from_secs(2 * 60 * 60);
const MAX_CGI_HEADER_BYTES: usize = 64 * 1024;
const CHUNK_BYTES: usize = 64 * 1024;

pub struct GitBackend {
    storage_root: PathBuf,
}

/// Where the merge commits of merge request pipelines are kept, one ref per merge request.
pub const MERGE_REQUEST_REFS: &str = "refs/merge-requests";

/// Git configuration for every smart-HTTP request, as `GIT_CONFIG_*` variables so that existing repositories need no
/// change. The merge request refs are hidden: clients don't see them, but a runner can still fetch the merge commit a
/// pipeline runs on by its id, since it is the tip of one of them.
///
/// Only branches and tags are pushed: receive-pack refuses an update of a hidden ref. The others would escape the
/// protected branches (`refs/replace/`), or pass for something else (a branch named `HEAD` or `refs/heads/main`). The last
/// line that matches a ref wins.
const SMART_HTTP_CONFIG: [(&str, &str); 19] = [
    ("core.useReplaceRefs", "false"),
    ("uploadpack.hideRefs", MERGE_REQUEST_REFS),
    ("uploadpack.allowTipSHA1InWant", "true"),
    ("receive.hideRefs", "refs"),
    ("receive.hideRefs", "!refs/heads"),
    ("receive.hideRefs", "!refs/tags"),
    ("receive.hideRefs", "refs/heads/HEAD"),
    ("receive.hideRefs", "refs/heads/refs"),
    // Without these, preparing a clone takes one thread per core, each with as much memory as the largest files need.
    ("pack.threads", "2"),
    ("pack.windowMemory", "256m"),
    ("core.bigFileThreshold", "50m"),
    // Refuses objects made to trick the git of whoever clones. What only old tools got wrong is still accepted: it is in
    // the history of real projects.
    ("receive.fsckObjects", "true"),
    ("receive.fsck.zeroPaddedFilemode", "warn"),
    ("receive.fsck.missingSpaceBeforeDate", "warn"),
    ("receive.fsck.missingSpaceBeforeEmail", "warn"),
    ("receive.fsck.missingNameBeforeEmail", "warn"),
    ("receive.fsck.missingEmail", "warn"),
    ("receive.fsck.badTimezone", "warn"),
    ("receive.fsck.badDate", "warn"),
];

impl GitBackend {
    pub fn new(storage_root: PathBuf) -> Self {
        Self { storage_root }
    }

    pub fn init_bare_repo(&self, disk_path: &str) -> std::io::Result<()> {
        let full_path = self.storage_root.join(disk_path);
        std::fs::create_dir_all(&full_path)?;
        let status = std::process::Command::new("git")
            .args(["init", "--bare"])
            .arg(&full_path)
            .status()?;
        if !status.success() {
            return Err(std::io::Error::other("git init --bare failed"));
        }
        // http-backend answers git-receive-pack with a bare 403 unless http.receivepack is set.
        // Write access is checked upstream.
        let config_status = std::process::Command::new("git")
            .args(["config", "http.receivepack", "true"])
            .current_dir(&full_path)
            .status()?;
        if !config_status.success() {
            return Err(std::io::Error::other("git config http.receivepack failed"));
        }
        Ok(())
    }

    /// A first push rarely matches the default branch name from `init_bare_repo`, which leaves HEAD dangling
    /// and the repo looking empty (file browser, push pipelines). With exactly one branch, point HEAD at it.
    /// The wiki variant renames the branch instead.
    pub async fn heal_dangling_head(&self, disk_path: &str) -> std::io::Result<()> {
        let full_path = self.storage_root.join(disk_path);

        let symref = Command::new("git")
            .args(["symbolic-ref", "HEAD"])
            .current_dir(&full_path)
            .output()
            .await?;
        if !symref.status.success() {
            return Ok(());
        }
        let current_ref = String::from_utf8_lossy(&symref.stdout).trim().to_string();

        let resolves = Command::new("git")
            .args(["rev-parse", "--verify", "--quiet", &current_ref])
            .current_dir(&full_path)
            .status()
            .await?
            .success();
        if resolves {
            return Ok(());
        }

        let listing = Command::new("git")
            .args(["for-each-ref", "refs/heads/", "--format=%(refname)"])
            .current_dir(&full_path)
            .output()
            .await?;
        if !listing.status.success() {
            tracing::warn!(
                disk_path,
                "git for-each-ref failed while checking for a dangling repository HEAD"
            );
            return Ok(());
        }
        let listing = String::from_utf8_lossy(&listing.stdout);
        let branches: Vec<&str> = listing.lines().filter(|l| !l.is_empty()).collect();
        if branches.len() != 1 {
            return Ok(());
        }

        let retarget = Command::new("git")
            .args(["symbolic-ref", "HEAD", branches[0]])
            .current_dir(&full_path)
            .status()
            .await?;
        if !retarget.success() {
            tracing::warn!(
                disk_path,
                target = branches[0],
                "failed to repoint a dangling repository HEAD"
            );
        }
        Ok(())
    }

    /// Moves the bare repository at `from` to `to`, its wiki along when it has one, both relative to the storage root.
    /// Refuses to overwrite anything already at `to`.
    pub fn move_repo(&self, from: &str, to: &str) -> std::io::Result<()> {
        let move_dir = |from: &std::path::Path, to: &std::path::Path| -> std::io::Result<()> {
            if to.exists() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!("{} already exists", to.display()),
                ));
            }
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(from, to)
        };
        let (from_path, to_path) = (self.storage_root.join(from), self.storage_root.join(to));
        move_dir(&from_path, &to_path)?;
        let from_wiki = self
            .storage_root
            .join(ferrisgit_domain::wiki::wiki_disk_path_for(from));
        if from_wiki.exists() {
            let to_wiki = self
                .storage_root
                .join(ferrisgit_domain::wiki::wiki_disk_path_for(to));
            if let Err(err) = move_dir(&from_wiki, &to_wiki) {
                // Put the repository back, so it isn't split from its wiki.
                std::fs::rename(&to_path, &from_path)?;
                return Err(err);
            }
        }
        Ok(())
    }

    /// A missing path is fine: this is best-effort cleanup after the database row is gone.
    pub fn remove_bare_repo(&self, disk_path: &str) -> std::io::Result<()> {
        let full_path = self.storage_root.join(disk_path);
        match std::fs::remove_dir_all(&full_path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Removes what git leaves in the repositories when it is stopped halfway, once older than anything that still runs:
    /// a lock, which refuses every later write to the same ref, and the objects of a push that never ended. Returns how
    /// many.
    pub fn remove_leftovers(&self, older_than: Duration) -> std::io::Result<u64> {
        fn is_old(path: &Path, older_than: Duration) -> bool {
            let modified = std::fs::symlink_metadata(path).and_then(|metadata| metadata.modified());
            modified.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > older_than))
        }
        fn locks(folder: &Path, deep: bool, older_than: Duration) -> u64 {
            let mut removed = 0;
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    if deep {
                        removed += locks(&path, deep, older_than);
                    }
                } else if path
                    .extension()
                    .is_some_and(|extension| extension == "lock")
                    && is_old(&path, older_than)
                    && std::fs::remove_file(&path).is_ok()
                {
                    removed += 1;
                }
            }
            removed
        }
        fn unfinished_objects(repository: &Path, older_than: Duration) -> u64 {
            let objects = repository.join("objects");
            let mut removed = 0;
            for (folder, prefix) in [(objects.join("pack"), "tmp_"), (objects, "tmp_objdir-")] {
                for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if !entry.file_name().to_string_lossy().starts_with(prefix)
                        || !is_old(&path, older_than)
                    {
                        continue;
                    }
                    let gone = if path.is_dir() {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_file(&path)
                    };
                    removed += u64::from(gone.is_ok());
                }
            }
            removed
        }
        fn walk(folder: &Path, depth: usize, older_than: Duration) -> std::io::Result<u64> {
            let mut removed = 0;
            for entry in std::fs::read_dir(folder)? {
                let entry = entry?;
                let path = entry.path();
                if !entry.file_type()?.is_dir() {
                    continue;
                }
                if path.join("HEAD").is_file() && path.join("objects").is_dir() {
                    removed += locks(&path, false, older_than)
                        + locks(&path.join("refs"), true, older_than)
                        + unfinished_objects(&path, older_than);
                } else if depth > 0 {
                    // One that goes away meanwhile takes nothing from the others.
                    removed += walk(&path, depth - 1, older_than).unwrap_or(0);
                }
            }
            Ok(removed)
        }
        walk(&self.storage_root, 4, older_than)
    }

    /// Total size in bytes under `disk_path`, a plain walk like `du`.
    pub fn directory_size(&self, disk_path: &str) -> std::io::Result<u64> {
        fn walk(dir: &std::path::Path) -> std::io::Result<u64> {
            let mut total = 0u64;
            for entry in std::fs::read_dir(dir)? {
                let entry = entry?;
                let metadata = entry.metadata()?;
                if metadata.is_dir() {
                    total += walk(&entry.path())?;
                } else {
                    total += metadata.len();
                }
            }
            Ok(total)
        }
        walk(&self.storage_root.join(disk_path))
    }

    pub async fn handle_smart_http(
        &self,
        disk_path: &str,
        req: SmartHttpRequest,
    ) -> Result<SmartHttpResponse, GitBackendError> {
        let full_path = self.storage_root.join(disk_path);
        let mut command = Command::new("git");
        command
            .arg("http-backend")
            .env("GIT_PROJECT_ROOT", &self.storage_root)
            .env("GIT_HTTP_EXPORT_ALL", "1")
            .env("PATH_INFO", format!("/{disk_path}{}", req.path_info))
            .env("REQUEST_METHOD", &req.method)
            .env("QUERY_STRING", &req.query_string)
            .env("CONTENT_TYPE", &req.content_type)
            .env("GIT_CONFIG_COUNT", SMART_HTTP_CONFIG.len().to_string())
            .envs(
                SMART_HTTP_CONFIG
                    .iter()
                    .enumerate()
                    .flat_map(|(i, (key, value))| {
                        [
                            (format!("GIT_CONFIG_KEY_{i}"), key.to_string()),
                            (format!("GIT_CONFIG_VALUE_{i}"), value.to_string()),
                        ]
                    }),
            )
            .envs([NO_REPLACEMENTS])
            .envs(req.gzip.then_some(("HTTP_CONTENT_ENCODING", "gzip")))
            .current_dir(&full_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        limit_memory(&mut command, MAX_TRANSFER_MEMORY_BYTES);
        let mut child = command.spawn()?;

        let mut stdin = child.stdin.take().expect("stdin piped");
        let body = req.body;
        tokio::spawn(async move {
            let _ = stdin.write_all(&body).await;
        });

        // Read to the end whatever its length, or git would wait for it.
        let mut stderr = child.stderr.take().expect("stderr piped");
        let stderr_task = tokio::spawn(async move {
            let mut start = Vec::new();
            let _ = (&mut stderr)
                .take(CHUNK_BYTES as u64)
                .read_to_end(&mut start)
                .await;
            let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
            start
        });

        let mut stdout = child.stdout.take().expect("stdout piped");
        let mut raw = BytesMut::new();
        let header_end = loop {
            if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break at;
            }
            let read = tokio::time::timeout(GIT_SILENCE, stdout.read_buf(&mut raw))
                .await
                .map_err(|_| GitBackendError::Timeout)??;
            if read == 0 || raw.len() > MAX_CGI_HEADER_BYTES + CHUNK_BYTES {
                return Err(GitBackendError::MalformedCgiResponse);
            }
        };
        let header = raw.split_to(header_end);
        let (status, content_type, headers) = parse_cgi_header(&header)?;
        let first = raw.split_off(4).freeze();

        let (sender, chunks) = mpsc::channel(4);
        let complete = Arc::new(AtomicBool::new(false));
        let (done, disk_path, places) = (complete.clone(), disk_path.to_string(), req.places);
        tokio::spawn(async move {
            let _places = places;
            let send = async |chunk: Bytes| {
                matches!(
                    tokio::time::timeout(CLIENT_SILENCE, sender.send(chunk)).await,
                    Ok(Ok(()))
                )
            };
            // Returning early drops the child, which stops it.
            let forward = async {
                if !first.is_empty() && !send(first).await {
                    return;
                }
                loop {
                    let mut chunk = BytesMut::with_capacity(CHUNK_BYTES);
                    match tokio::time::timeout(GIT_SILENCE, stdout.read_buf(&mut chunk)).await {
                        Ok(Ok(0)) => break,
                        Ok(Ok(_)) if send(chunk.freeze()).await => {}
                        _ => return,
                    }
                }
                let stderr = stderr_task.await.unwrap_or_default();
                match child.wait().await {
                    Ok(status) if status.success() => {}
                    status => tracing::warn!(
                        disk_path,
                        exit_status = ?status,
                        stderr = %String::from_utf8_lossy(&stderr),
                        "git http-backend exited with non-success status"
                    ),
                }
                done.store(true, Ordering::Release);
            };
            if tokio::time::timeout(MAX_ANSWER_TIME, forward)
                .await
                .is_err()
            {
                tracing::warn!("an answer to a git client took too long and was cut");
            }
        });

        Ok(SmartHttpResponse {
            status,
            content_type,
            headers,
            body: SmartHttpBody { chunks, complete },
        })
    }
}

impl ferrisgit_domain::storage_size::DirectorySizePort for GitBackend {
    fn directory_size(&self, disk_path: &str) -> std::io::Result<u64> {
        GitBackend::directory_size(self, disk_path)
    }
}

/// The status, the content type and every header of a CGI answer.
type CgiHeader = (u16, String, Vec<(String, String)>);

fn parse_cgi_header(header: &[u8]) -> Result<CgiHeader, GitBackendError> {
    let header_text =
        std::str::from_utf8(header).map_err(|_| GitBackendError::MalformedCgiResponse)?;

    let mut status = 200u16;
    let mut content_type = String::from("application/octet-stream");
    let mut headers = Vec::new();
    for line in header_text.lines() {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim();
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "status" => {
                    status = value
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(200)
                }
                "content-type" => {
                    content_type = value.to_string();
                    headers.push((name.to_string(), value.to_string()));
                }
                _ => headers.push((name.to_string(), value.to_string())),
            }
        }
    }
    Ok((status, content_type, headers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_git::{git_stdout, git_stdout_untrimmed, git_succeeds, push_one_commit};

    #[tokio::test]
    async fn info_refs_against_a_freshly_initialized_bare_repo_advertises_upload_pack() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();

        let response = backend
            .handle_smart_http(
                "owner/repo.git",
                SmartHttpRequest {
                    path_info: "/info/refs".to_string(),
                    method: "GET".to_string(),
                    query_string: "service=git-upload-pack".to_string(),
                    content_type: String::new(),
                    gzip: false,
                    body: Bytes::new(),
                    places: vec![],
                },
            )
            .await
            .unwrap();

        assert_eq!(response.status, 200);
        assert!(
            response
                .content_type
                .contains("git-upload-pack-advertisement")
        );
        let body = response.body.read_all().await.unwrap();
        assert!(body.starts_with(b"001e# service=git-upload-pack\n"));
    }

    /// stderr used to be piped but never read, so a failing upload-pack that wrote a lot could block forever.
    #[tokio::test]
    async fn smart_http_drains_stderr_and_completes_when_git_reports_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();

        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            backend.handle_smart_http(
                "owner/repo.git",
                SmartHttpRequest {
                    path_info: "/git-upload-pack".to_string(),
                    method: "POST".to_string(),
                    query_string: String::new(),
                    content_type: "application/x-git-upload-pack-request".to_string(),
                    gzip: false,
                    body: Bytes::from_static(b"this is not a valid git pack protocol request"),
                    places: vec![],
                },
            ),
        )
        .await
        .expect("handle_smart_http must not hang even when git writes to stderr and fails");

        // Either outcome is fine, the point is not hanging.
        let _ = result;
    }

    /// parse_cgi_response used to drop Expires/Pragma/Cache-Control, which info/refs responses need for
    /// intermediate caches.
    #[tokio::test]
    async fn info_refs_response_forwards_cache_control_headers_from_git_http_backend() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();

        let response = backend
            .handle_smart_http(
                "owner/repo.git",
                SmartHttpRequest {
                    path_info: "/info/refs".to_string(),
                    method: "GET".to_string(),
                    query_string: "service=git-upload-pack".to_string(),
                    content_type: String::new(),
                    gzip: false,
                    body: Bytes::new(),
                    places: vec![],
                },
            )
            .await
            .unwrap();

        let header_names: Vec<&str> = response
            .headers
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert!(
            header_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case("cache-control")),
            "headers were: {header_names:?}"
        );
    }

    /// A first push to a branch other than the initial HEAD target left HEAD dangling. The odd branch name
    /// keeps the test independent of the host's git defaults.
    #[tokio::test]
    async fn heal_dangling_head_repoints_head_to_the_sole_pushed_branch() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();
        let repo_path = tmp.path().join("owner/repo.git");

        push_one_commit(&repo_path, "pushed-branch", "file.txt", "hello");

        assert!(
            !git_succeeds(&repo_path, &["rev-parse", "--verify", "--quiet", "HEAD"]),
            "HEAD must be dangling before healing, or this test isn't exercising the bug"
        );

        backend.heal_dangling_head("owner/repo.git").await.unwrap();

        assert_eq!(
            git_stdout(&repo_path, &["symbolic-ref", "HEAD"]),
            "refs/heads/pushed-branch"
        );
        assert_eq!(
            git_stdout_untrimmed(&repo_path, &["cat-file", "-p", "HEAD:file.txt"]),
            "hello"
        );
    }

    #[tokio::test]
    async fn heal_dangling_head_is_a_no_op_when_head_already_resolves() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();
        let repo_path = tmp.path().join("owner/repo.git");

        let head = git_stdout(&repo_path, &["symbolic-ref", "HEAD"]);
        let default_branch = head.trim_start_matches("refs/heads/");
        push_one_commit(&repo_path, default_branch, "file.txt", "hello");
        assert!(
            git_succeeds(&repo_path, &["rev-parse", "--verify", "--quiet", "HEAD"]),
            "HEAD must already resolve, or this test isn't exercising the no-op path"
        );

        backend.heal_dangling_head("owner/repo.git").await.unwrap();

        assert_eq!(
            git_stdout(&repo_path, &["symbolic-ref", "HEAD"]),
            format!("refs/heads/{default_branch}"),
            "healing an already-healthy HEAD must not move it"
        );
    }

    #[tokio::test]
    async fn heal_dangling_head_leaves_head_alone_when_the_repo_genuinely_has_no_commits_yet() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();
        let repo_path = tmp.path().join("owner/repo.git");
        let before_target = git_stdout(&repo_path, &["symbolic-ref", "HEAD"]);

        backend.heal_dangling_head("owner/repo.git").await.unwrap();

        assert_eq!(
            git_stdout(&repo_path, &["symbolic-ref", "HEAD"]),
            before_target,
            "a genuinely empty repo has nothing to heal"
        );
    }

    #[tokio::test]
    async fn heal_dangling_head_leaves_head_alone_when_more_than_one_branch_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();
        let repo_path = tmp.path().join("owner/repo.git");

        push_one_commit(&repo_path, "branch-a", "a.txt", "a");
        push_one_commit(&repo_path, "branch-b", "b.txt", "b");
        let before_target = git_stdout(&repo_path, &["symbolic-ref", "HEAD"]);

        backend.heal_dangling_head("owner/repo.git").await.unwrap();

        assert_eq!(
            git_stdout(&repo_path, &["symbolic-ref", "HEAD"]),
            before_target,
            "ambiguous which branch should be default — must leave HEAD alone"
        );
        for branch in ["branch-a", "branch-b"] {
            assert!(
                git_succeeds(
                    &repo_path,
                    &[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{branch}"),
                    ]
                ),
                "{branch} must be untouched"
            );
        }
    }

    #[test]
    fn remove_bare_repo_deletes_the_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();
        assert!(tmp.path().join("owner/repo.git").exists());

        backend.remove_bare_repo("owner/repo.git").unwrap();

        assert!(!tmp.path().join("owner/repo.git").exists());
    }

    #[test]
    fn remove_bare_repo_is_idempotent_for_a_path_that_never_existed() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());

        backend.remove_bare_repo("owner/never-existed.git").unwrap();
    }

    #[test]
    fn directory_size_sums_every_file_recursively() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        std::fs::create_dir_all(tmp.path().join("owner/repo.git/objects/pack")).unwrap();
        std::fs::write(
            tmp.path().join("owner/repo.git/HEAD"),
            "ref: refs/heads/main\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("owner/repo.git/objects/pack/pack-abc.pack"),
            vec![0u8; 1000],
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("owner/repo.git/objects/pack/pack-abc.idx"),
            vec![0u8; 234],
        )
        .unwrap();

        let size = backend.directory_size("owner/repo.git").unwrap();

        assert_eq!(size, "ref: refs/heads/main\n".len() as u64 + 1000 + 234);
    }

    #[test]
    fn directory_size_is_zero_for_an_empty_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        std::fs::create_dir_all(tmp.path().join("owner/empty.git")).unwrap();

        assert_eq!(backend.directory_size("owner/empty.git").unwrap(), 0);
    }

    #[tokio::test]
    async fn an_answer_cut_before_its_end_is_an_error_and_not_a_short_answer() {
        let (sender, chunks) = mpsc::channel(4);
        sender.send(Bytes::from_static(b"start")).await.unwrap();
        drop(sender);
        let cut = SmartHttpBody {
            chunks,
            complete: Arc::new(AtomicBool::new(false)),
        };
        assert!(cut.read_all().await.is_err());
    }

    /// The place is held while the client reads, and given back when it goes away.
    #[tokio::test]
    async fn a_client_that_leaves_gives_its_place_back() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("owner/repo.git").unwrap();
        let places = Arc::new(tokio::sync::Semaphore::new(1));

        let response = backend
            .handle_smart_http(
                "owner/repo.git",
                SmartHttpRequest {
                    path_info: "/info/refs".to_string(),
                    method: "GET".to_string(),
                    query_string: "service=git-upload-pack".to_string(),
                    content_type: String::new(),
                    gzip: false,
                    body: Bytes::new(),
                    places: vec![places.clone().acquire_owned().await.unwrap()],
                },
            )
            .await
            .unwrap();
        drop(response);

        let _place = tokio::time::timeout(Duration::from_secs(10), places.acquire())
            .await
            .expect("the place is given back")
            .unwrap();
    }

    #[test]
    fn what_a_stopped_git_left_is_removed_once_old_and_nothing_else_is() {
        let tmp = tempfile::tempdir().unwrap();
        let backend = GitBackend::new(tmp.path().to_path_buf());
        backend.init_bare_repo("groups/one/repo.git").unwrap();
        let repository = tmp.path().join("groups/one/repo.git");
        let leftovers = [
            "packed-refs.lock",
            "refs/heads/feature/x.lock",
            "objects/pack/tmp_pack_ab",
            "objects/tmp_objdir-incoming-ab/file",
        ];
        let kept = [
            "refs/heads/feature/y",
            "objects/pack/pack-1.pack",
            "../../../other.lock",
        ];
        for file in leftovers.iter().chain(&kept) {
            let file = repository.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
        }

        assert_eq!(backend.remove_leftovers(LEFTOVER_AGE).unwrap(), 0);
        std::thread::sleep(Duration::from_millis(20));
        let removed = backend.remove_leftovers(Duration::from_millis(1)).unwrap();
        assert_eq!(removed, 4);
        for file in leftovers {
            assert!(!repository.join(file).exists(), "{file}");
        }
        for file in kept {
            assert!(repository.join(file).exists(), "{file}");
        }
        assert!(repository.join("HEAD").exists());
    }
}
