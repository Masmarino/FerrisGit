//! Shared plumbing for the adapters that drive the `git` binary.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use ferrisgit_domain::error::DomainError;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::Semaphore;

use crate::error::infra;

/// What a `git` command may take. Whoever can push chooses what it works on, so it is stopped rather than waited for.
const TIMEOUT: Duration = Duration::from_secs(120);
const MAX_MEMORY_BYTES: u64 = 1024 * 1024 * 1024;
/// For serving and receiving whole repositories: git keeps something for each object it sends.
pub(crate) const MAX_TRANSFER_MEMORY_BYTES: u64 = 2 * MAX_MEMORY_BYTES;

/// How long a command waits for its turn before its caller is told to come back later.
const TURN_TIMEOUT: Duration = Duration::from_secs(60);

/// How many run at once. The others wait for their turn.
static PLACES: Semaphore = Semaphore::const_new(8);

/// Has git read the objects as they are: with `refs/replace/`, another one can be read under the id of the first.
pub(crate) const NO_REPLACEMENTS: (&str, &str) = ("GIT_NO_REPLACE_OBJECTS", "1");

pub(crate) struct GitOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl GitOutput {
    pub fn stdout_trimmed(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim().to_string()
    }

    /// Not `.trim()`: a root file name ending in whitespace (possible via a raw push) would get renamed
    /// on the next save_page.
    pub fn stdout_without_final_newline(&self) -> String {
        let text = String::from_utf8_lossy(&self.stdout);
        text.strip_suffix('\n').unwrap_or(&text).to_string()
    }
}

/// Same name and email for author and committer, as the environment variables git reads.
pub(crate) fn identity_env<'a>(name: &'a str, email: &'a str) -> [(&'a str, &'a str); 4] {
    [
        ("GIT_AUTHOR_NAME", name),
        ("GIT_AUTHOR_EMAIL", email),
        ("GIT_COMMITTER_NAME", name),
        ("GIT_COMMITTER_EMAIL", email),
    ]
}

/// The most each process of the command may take, those that git starts itself included.
#[cfg(target_os = "linux")]
pub(crate) fn limit_memory(command: &mut Command, bytes: u64) {
    let limit = libc::rlimit {
        rlim_cur: bytes as libc::rlim_t,
        rlim_max: bytes as libc::rlim_t,
    };
    // Safety: between fork and exec only `setrlimit` is called, which is async-signal-safe, on a copied value. Packs are
    // mapped read-only, which this limit doesn't count.
    unsafe {
        command.pre_exec(move || match libc::setrlimit(libc::RLIMIT_DATA, &limit) {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        });
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn limit_memory(_command: &mut Command, _bytes: u64) {}

/// A failing exit status is reported in the output; failing to run git at all, or in time, is an error.
pub(crate) async fn run(
    repo_path: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    stdin: Option<&[u8]>,
) -> Result<GitOutput, DomainError> {
    let _place = tokio::time::timeout(TURN_TIMEOUT, PLACES.acquire())
        .await
        .map_err(|_| {
            DomainError::ServiceUnavailable("the server is busy, try again later".to_string())
        })?
        .map_err(infra)?;
    tokio::time::timeout(TIMEOUT, run_now(repo_path, args, env, stdin))
        .await
        .map_err(|_| {
            DomainError::Infrastructure(format!(
                "git {} was stopped after {} seconds",
                args.first().unwrap_or(&""),
                TIMEOUT.as_secs()
            ))
        })?
}

async fn run_now(
    repo_path: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    stdin: Option<&[u8]>,
) -> Result<GitOutput, DomainError> {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(repo_path)
        .envs([NO_REPLACEMENTS])
        .envs(env.iter().copied())
        .kill_on_drop(true);
    limit_memory(&mut command, MAX_MEMORY_BYTES);
    let output = match stdin {
        None => command.output().await.map_err(infra)?,
        Some(data) => {
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(infra)?;
            let mut pipe = child.stdin.take().expect("stdin was piped");
            pipe.write_all(data).await.map_err(infra)?;
            // Dropping the pipe closes it, so git sees EOF.
            drop(pipe);
            child.wait_with_output().await.map_err(infra)?
        }
    };
    Ok(GitOutput {
        success: output.status.success(),
        code: output.status.code(),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
    })
}

/// A short or full hex object id. Keeps arbitrary input out of the argument list: `git ls-tree --help`
/// exits 0 and prints help.
pub(crate) fn is_plausible_commit_sha(value: &str) -> bool {
    (7..=40).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Git starts others, that do the work: they have the same limit.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn the_memory_limit_holds_for_what_the_command_starts() {
        let mut command = Command::new("sh");
        command.args(["-c", "sh -c 'ulimit -d'"]);
        limit_memory(&mut command, MAX_TRANSFER_MEMORY_BYTES);

        let output = command.output().await.unwrap();

        let kilobytes = (MAX_TRANSFER_MEMORY_BYTES / 1024).to_string();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), kilobytes);
    }

    #[test]
    fn is_plausible_commit_sha_accepts_short_and_full_lowercase_hex_and_rejects_everything_else() {
        assert!(is_plausible_commit_sha("abc1234"));
        assert!(is_plausible_commit_sha(&"a".repeat(40)));
        assert!(!is_plausible_commit_sha("abc123"), "too short");
        assert!(!is_plausible_commit_sha(&"a".repeat(41)), "too long");
        assert!(
            !is_plausible_commit_sha("ABC1234"),
            "uppercase hex must be rejected"
        );
        assert!(
            !is_plausible_commit_sha("main"),
            "a branch name is not a sha"
        );
        assert!(
            !is_plausible_commit_sha("--upload-pack=x"),
            "must not look like a flag"
        );
    }
}
