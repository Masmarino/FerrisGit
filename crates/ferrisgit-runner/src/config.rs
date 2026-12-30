use std::path::{Path, PathBuf};
use std::time::Duration;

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
    pub limits: JobLimits,
}

/// What one job may take of the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobLimits {
    /// Past it, the job is stopped and fails.
    pub time: Duration,
    /// As `docker run --memory` and `--cpus` take them, `None` for no limit. A job without a container has none.
    pub memory: Option<String>,
    pub cpus: Option<String>,
}

const DEFAULT_JOB_TIMEOUT_MINUTES: u64 = 6 * 60;

impl JobLimits {
    fn parse(minutes: &str, memory: &str, cpus: &str) -> Result<Self, String> {
        let minutes = match minutes.trim() {
            "" => DEFAULT_JOB_TIMEOUT_MINUTES,
            minutes => minutes
                .parse()
                .ok()
                .filter(|minutes| (1..=60 * 24 * 7).contains(minutes))
                .ok_or("FERRISGIT_JOB_TIMEOUT_MINUTES is a number of minutes, a week at most")?,
        };
        let memory = Some(memory.trim()).filter(|memory| !memory.is_empty());
        let number = memory.map(|memory| memory.trim_end_matches(['b', 'k', 'm', 'g']));
        if number.is_some_and(|number| number.parse::<u64>().is_err()) {
            return Err("FERRISGIT_JOB_MEMORY is a size such as 512m or 4g".to_string());
        }
        let cpus = Some(cpus.trim()).filter(|cpus| !cpus.is_empty());
        if cpus.is_some_and(|cpus| !cpus.parse::<f64>().is_ok_and(|cpus| cpus > 0.0)) {
            return Err(
                "FERRISGIT_JOB_CPUS is a number of processors such as 2 or 1.5".to_string(),
            );
        }
        Ok(Self {
            time: Duration::from_secs(minutes * 60),
            memory: memory.map(str::to_string),
            cpus: cpus.map(str::to_string),
        })
    }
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
            limits: JobLimits::parse(
                &std::env::var("FERRISGIT_JOB_TIMEOUT_MINUTES").unwrap_or_default(),
                &std::env::var("FERRISGIT_JOB_MEMORY").unwrap_or_default(),
                &std::env::var("FERRISGIT_JOB_CPUS").unwrap_or_default(),
            )
            .unwrap_or_else(|reason| panic!("{reason}")),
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
    fn a_job_has_six_hours_unless_told_otherwise_and_a_typo_is_refused() {
        let default = JobLimits::parse("", "", "").unwrap();
        assert_eq!(default.time, Duration::from_secs(6 * 60 * 60));
        assert_eq!((default.memory, default.cpus), (None, None));
        let set = JobLimits::parse("30", "4g", "1.5").unwrap();
        assert_eq!(set.time, Duration::from_secs(30 * 60));
        assert_eq!(
            (set.memory.as_deref(), set.cpus.as_deref()),
            (Some("4g"), Some("1.5"))
        );
        for (minutes, memory, cpus) in [
            ("0", "", ""),
            ("1h", "", ""),
            ("", "lots", ""),
            ("", "", "0"),
        ] {
            assert!(JobLimits::parse(minutes, memory, cpus).is_err());
        }
    }

    #[test]
    fn jobs_run_in_docker_unless_told_otherwise_and_a_typo_is_refused() {
        assert_eq!(Executor::parse(""), Ok(Executor::Docker));
        assert_eq!(Executor::parse("docker"), Ok(Executor::Docker));
        assert_eq!(Executor::parse("host"), Ok(Executor::Host));
        assert!(Executor::parse("Hsot").is_err());
    }
}
