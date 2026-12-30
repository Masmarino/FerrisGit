use std::path::{Path, PathBuf};

/// Where the jobs run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Executor {
    /// Each one in a Docker container.
    Docker,
    /// Directly on this machine, as the user that runs the runner.
    Host,
}

impl Executor {
    pub fn as_str(self) -> &'static str {
        match self {
            Executor::Docker => "docker",
            Executor::Host => "host",
        }
    }

    fn parse(value: &str) -> Result<Self, String> {
        match value.trim() {
            "" | "docker" => Ok(Executor::Docker),
            "host" => Ok(Executor::Host),
            other => Err(format!(
                "FERRISGIT_RUNNER_EXECUTOR is docker or host, not {other}"
            )),
        }
    }
}

pub struct RunnerConfig {
    pub server_url: String,
    pub token: String,
    pub tags: Vec<String>,
    pub poll_interval_secs: u64,
    pub workdir_root: PathBuf,
    pub executor: Executor,
    /// Programs of the machine's owner, run before and after each job.
    pub before_job: Option<PathBuf>,
    pub after_job: Option<PathBuf>,
}

impl RunnerConfig {
    pub fn from_env() -> Self {
        Self {
            server_url: std::env::var("FERRISGIT_SERVER_URL")
                .expect("FERRISGIT_SERVER_URL must be set"),
            token: std::env::var("FERRISGIT_RUNNER_TOKEN")
                .expect("FERRISGIT_RUNNER_TOKEN must be set"),
            tags: parse_tags(&std::env::var("FERRISGIT_RUNNER_TAGS").unwrap_or_default()),
            poll_interval_secs: std::env::var("FERRISGIT_POLL_INTERVAL_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5),
            workdir_root: std::env::var_os("FERRISGIT_WORKDIR_ROOT")
                .map_or_else(default_workdir_root, PathBuf::from),
            executor: Executor::parse(
                &std::env::var("FERRISGIT_RUNNER_EXECUTOR").unwrap_or_default(),
            )
            .unwrap_or_else(|reason| panic!("{reason}")),
            before_job: hook("FERRISGIT_HOOK_BEFORE_JOB"),
            after_job: hook("FERRISGIT_HOOK_AFTER_JOB"),
        }
    }
}

/// Where the folders of the jobs go. The default one is in a folder that every user of the machine can write to: it has
/// to be this user's, and closed to the others, or one of them could read a job's files or slip some in.
pub fn prepare_workdir_root(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    #[cfg(unix)]
    if root == default_workdir_root() {
        close_to_others(root)?;
    }
    Ok(())
}

#[cfg(unix)]
fn close_to_others(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // Not through a link, which could name any other folder.
    let found = std::fs::symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != nix::unistd::geteuid().as_raw() {
        return Err(std::io::Error::other(format!(
            "{} is not a folder of the user the runner runs as: remove it, or set FERRISGIT_WORKDIR_ROOT",
            folder.display()
        )));
    }
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

fn default_workdir_root() -> PathBuf {
    if cfg!(windows) {
        std::env::temp_dir().join("ferrisgit-runner")
    } else {
        PathBuf::from("/tmp/ferrisgit-runner")
    }
}

/// A hook that isn't there stops the runner at once, rather than every job later.
fn hook(variable: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os(variable).filter(|value| !value.is_empty())?);
    assert!(
        path.is_absolute() && path.is_file(),
        "{variable} must be the absolute path of a file, and {} isn't one",
        path.display()
    );
    Some(path)
}

fn parse_tags(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_folder_of_the_jobs_is_closed_and_is_not_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("jobs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o777)).unwrap();

        close_to_others(&folder).unwrap();
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);

        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        assert!(close_to_others(&link).is_err());
    }

    #[test]
    fn parse_tags_splits_trims_and_drops_empty_entries() {
        assert_eq!(
            parse_tags("docker, linux ,,arm64"),
            vec!["docker", "linux", "arm64"]
        );
        assert_eq!(parse_tags(""), Vec::<String>::new());
    }

    #[test]
    fn jobs_run_in_docker_unless_told_otherwise_and_a_typo_is_refused() {
        assert_eq!(Executor::parse(""), Ok(Executor::Docker));
        assert_eq!(Executor::parse("docker"), Ok(Executor::Docker));
        assert_eq!(Executor::parse("host"), Ok(Executor::Host));
        assert!(Executor::parse("Hsot").is_err());
    }
}
