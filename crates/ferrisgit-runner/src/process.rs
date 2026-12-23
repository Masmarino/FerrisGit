//! A program of a job on this machine, and everything it starts: when it ends, or has to stop, nothing of it is left.
//!
//! On Windows a job object holds them all. On Unix a process group does, except those that leave it, as daemons do: they
//! are found by the variable every process of the job inherits. macOS hides the variables of its own programs, so there
//! the descendants of the program are looked for too, which only finds those whose parents still run. A process that a service of the system starts on the job's
//! behalf (launchd, the task scheduler) inherits nothing from it, and is out of reach.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

#[cfg(windows)]
use process_wrap::tokio::JobObject;
#[cfg(unix)]
use process_wrap::tokio::ProcessGroup;
use process_wrap::tokio::{CommandWrap, KillOnDrop};
use tokio::sync::watch;
use uuid::Uuid;

use crate::log::JobLog;

/// Marks every process of a job.
const JOB_VARIABLE: &str = "FERRISGIT_JOB_ID";
/// How long the log may stay still once the program is over, when something out of reach still holds its output.
const QUIET_OUTPUT: Duration = Duration::from_secs(10);

/// Why a job has to stop before its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    Canceled,
    RunnerStopped,
    TookTooLong,
}

/// Tells the programs of a job to stop. Holds `None` until then.
#[derive(Clone)]
pub struct Interrupt(watch::Receiver<Option<Interruption>>);

impl Interrupt {
    pub fn new(receiver: watch::Receiver<Option<Interruption>>) -> Self {
        Self(receiver)
    }

    /// Returns once the job has to stop, and never if nothing can tell it to any more.
    pub async fn requested(&mut self) -> Interruption {
        let requested = self.0.wait_for(Option::is_some).await.ok().and_then(|r| *r);
        match requested {
            Some(interruption) => interruption,
            None => std::future::pending().await,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    Failed,
    Interrupted(Interruption),
}

pub struct Program {
    pub path: PathBuf,
    pub args: Vec<String>,
}

impl Program {
    pub fn new(path: impl Into<PathBuf>, args: &[&str]) -> Self {
        Self {
            path: path.into(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
        }
    }

    /// A PowerShell script. Windows PowerShell, as every Windows has it.
    pub fn powershell(script: &Path) -> Self {
        let mut program = Self::new(
            "powershell.exe",
            &[
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ],
        );
        program.args.push(script.display().to_string());
        program
    }
}

/// Runs `program` for a job, its output in the log, until it ends or has to stop; then stops all it started. It gets the
/// runner's environment without the runner's own settings, its token first of them, and `variables`.
pub async fn run(
    program: Program,
    job_id: Uuid,
    folder: &Path,
    variables: impl IntoIterator<Item = (String, String)>,
    log: &JobLog<'_>,
    mut interrupt: Interrupt,
) -> Outcome {
    let mut command = CommandWrap::with_new(&program.path, |command| {
        command
            .args(&program.args)
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (name, _) in std::env::vars_os() {
            if is_a_runner_setting(&name.to_string_lossy()) {
                command.env_remove(name);
            }
        }
        command
            .envs(variables)
            .env(JOB_VARIABLE, job_id.to_string());
    });
    command.wrap(KillOnDrop);
    #[cfg(unix)]
    command.wrap(ProcessGroup::leader());
    #[cfg(windows)]
    command.wrap(JobObject);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            log.line(&format!(
                "failed to start {}: {err}",
                program.path.display()
            ))
            .await;
            return Outcome::Failed;
        }
    };
    let stdout = child.stdout().take().expect("stdout piped");
    let stderr = child.stderr().take().expect("stderr piped");
    let mut output = std::pin::pin!(async {
        tokio::join!(log.forward(stdout), log.forward(stderr));
    });

    let mut output_over = false;
    let outcome = loop {
        tokio::select! {
            // The program itself, not what it leaves running: that is stopped, not waited for.
            status = child.inner_mut().wait() => break match status {
                Ok(status) if status.success() => Outcome::Succeeded,
                _ => Outcome::Failed,
            },
            interruption = interrupt.requested() => break Outcome::Interrupted(interruption),
            () = &mut output, if !output_over => output_over = true,
        }
    };

    #[cfg(unix)]
    let descendants = descendants(child.inner().id()).await;
    // Fails when nothing is left to stop.
    let _ = child.start_kill();
    #[cfg(unix)]
    stop_strays(job_id, descendants).await;
    let _ = child.inner_mut().wait().await;
    while !output_over {
        let sent = log.sent();
        output_over = tokio::time::timeout(QUIET_OUTPUT, &mut output)
            .await
            .is_ok()
            || log.sent() == sent;
    }
    outcome
}

fn is_a_runner_setting(name: &str) -> bool {
    name.to_ascii_uppercase().starts_with("FERRISGIT_")
}

/// Stops the processes of the job that left its group. Looks again until none is left: one may start another meanwhile.
#[cfg(unix)]
async fn stop_strays(job_id: Uuid, descendants: Vec<i32>) {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;

    for pid in descendants {
        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
    }
    for _ in 0..20 {
        let strays = marked_processes(&format!("{JOB_VARIABLE}={job_id}")).await;
        if strays.is_empty() {
            return;
        }
        for pid in strays {
            let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tracing::error!(%job_id, "some processes of the job could not be stopped");
}

/// The processes that have `mark` in their environment. A process that ended has none left, even before its parent
/// takes note.
#[cfg(target_os = "linux")]
async fn marked_processes(mark: &str) -> Vec<i32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|pid: &i32| {
            std::fs::read(format!("/proc/{pid}/environ")).is_ok_and(|environment| {
                environment
                    .split(|byte| *byte == 0)
                    .any(|variable| variable == mark.as_bytes())
            })
        })
        .collect()
}

#[cfg(all(unix, not(target_os = "linux")))]
async fn marked_processes(mark: &str) -> Vec<i32> {
    // `-E` adds the environment to the command, for the processes this user may look into.
    let listed = tokio::process::Command::new("/bin/ps")
        .args(["-axEww", "-o", "pid=,command="])
        .stdin(Stdio::null())
        .output()
        .await;
    let Ok(listed) = listed else {
        return Vec::new();
    };
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter(|line| line.split(' ').any(|word| word == mark))
        .filter_map(|line| line.split_whitespace().next()?.parse().ok())
        .collect()
}

/// The processes started by `root`, and by those in turn, as long as the ones between still run.
#[cfg(all(unix, not(target_os = "linux")))]
async fn descendants(root: Option<u32>) -> Vec<i32> {
    let listed = tokio::process::Command::new("/bin/ps")
        .args(["-axo", "pid=,ppid="])
        .stdin(Stdio::null())
        .output()
        .await;
    match (root.and_then(|root| i32::try_from(root).ok()), listed) {
        (Some(root), Ok(listed)) => descendants_in(root, &String::from_utf8_lossy(&listed.stdout)),
        _ => Vec::new(),
    }
}

/// Their variables are enough there.
#[cfg(target_os = "linux")]
async fn descendants(_root: Option<u32>) -> Vec<i32> {
    Vec::new()
}

/// Reads a list of processes, each with its parent.
#[cfg(any(test, all(unix, not(target_os = "linux"))))]
fn descendants_in(root: i32, processes: &str) -> Vec<i32> {
    let parents: Vec<(i32, i32)> = processes
        .lines()
        .filter_map(|line| {
            let mut ids = line.split_whitespace().map(str::parse);
            Some((ids.next()?.ok()?, ids.next()?.ok()?))
        })
        .collect();
    let mut found = vec![root];
    let mut next = 0;
    while let Some(&parent) = found.get(next) {
        found.extend(
            parents
                .iter()
                .filter(|(pid, of)| *of == parent && !found.contains(pid))
                .map(|(pid, _)| *pid)
                .collect::<Vec<_>>(),
        );
        next += 1;
    }
    found.split_off(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descendants_are_found_through_the_processes_between() {
        let processes = "  1  0\n 10  1\n 11 10\n 12 11\n 20  1\n 13 10\n";
        assert_eq!(descendants_in(10, processes), vec![11, 13, 12]);
        assert_eq!(descendants_in(12, processes), Vec::<i32>::new());
    }

    #[test]
    fn the_settings_of_the_runner_are_told_from_other_variables() {
        assert!(is_a_runner_setting("FERRISGIT_RUNNER_TOKEN"));
        assert!(
            is_a_runner_setting("Ferrisgit_Runner_Token"),
            "Windows ignores case"
        );
        assert!(!is_a_runner_setting("PATH"));
    }
}
