//! Jobs that run directly on this machine, without a container, and the hooks of its owner.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::sync::watch;
use uuid::Uuid;

use crate::client::{ClaimedJob, RunnerClient};
use crate::log::JobLog;
use crate::process::{self, Interrupt, Interruption, Outcome, Program};

/// How often the server is asked whether it still wants the job.
const CANCELLATION_POLL: Duration = Duration::from_secs(3);
/// A hook that never ends would keep the runner from its next job.
const HOOK_LIMIT: Duration = Duration::from_secs(10 * 60);

/// Watches for what stops a job before its end, and tells its programs: the server no longer wants it, it took longer than
/// `limit`, or the runner is asked to stop. Never ends by itself: it is dropped with the job.
pub async fn watch_for_interruption(
    client: &RunnerClient,
    job_id: Uuid,
    limit: Duration,
    mut stop: watch::Receiver<bool>,
    interrupt: watch::Sender<Option<Interruption>>,
) -> Infallible {
    let deadline = tokio::time::Instant::now() + limit;
    let reason = loop {
        tokio::select! {
            () = tokio::time::sleep_until(deadline) => break Interruption::TookTooLong,
            Ok(_) = stop.wait_for(|stop| *stop) => break Interruption::RunnerStopped,
            () = tokio::time::sleep(CANCELLATION_POLL) => {
                if let Ok(false) = client.wants(job_id).await {
                    break Interruption::Canceled;
                }
            }
        }
    };
    interrupt.send_replace(Some(reason));
    std::future::pending().await
}

/// Runs the job's script in its folder. `sh`, the commands chained with `&&` as in a container; PowerShell on Windows.
pub async fn run_script(
    job: &ClaimedJob,
    workdir: &Path,
    variables: BTreeMap<String, String>,
    log: &JobLog<'_>,
    interrupt: Interrupt,
) -> Outcome {
    if !cfg!(windows) {
        let program = Program::new("sh", &["-c", &job.script.join(" && ")]);
        return process::run(program, job.id, workdir, variables, log, interrupt).await;
    }
    // Beside the folder, not in it: the job's files are the repository's only.
    let script = workdir.with_extension("ps1");
    // With the byte order mark: Windows PowerShell reads the file in the system's old code page otherwise.
    let content = format!("\u{feff}{}", powershell_script(&job.script));
    if let Err(err) = std::fs::write(&script, content) {
        log.line(&format!("failed to write the script: {err}"))
            .await;
        return Outcome::Failed;
    }
    let outcome = process::run(
        Program::powershell(&script),
        job.id,
        workdir,
        variables,
        log,
        interrupt,
    )
    .await;
    let _ = std::fs::remove_file(&script);
    outcome
}

/// The commands one after the other, stopping at the first that fails: PowerShell itself only stops for its own, not for
/// a program that returns an error. The error is written on one line, as PowerShell would cut it at the width of the
/// window, and a masked value cut in two is no longer recognized.
fn powershell_script(commands: &[String]) -> String {
    let mut script = String::from(
        "$ErrorActionPreference = 'Stop'\r\n\
         $ProgressPreference = 'SilentlyContinue'\r\n\
         try { [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false } catch { }\r\n\
         try {\r\n",
    );
    for command in commands {
        script.push_str("$global:LASTEXITCODE = 0\r\n");
        script.push_str(command);
        script.push_str("\r\nif ($global:LASTEXITCODE -ne 0) { exit $global:LASTEXITCODE }\r\n");
    }
    script.push_str(
        "} catch {\r\n\
         [Console]::Error.WriteLine($_.ToString())\r\n\
         [Console]::Error.WriteLine($_.InvocationInfo.PositionMessage)\r\n\
         exit 1\r\n\
         }\r\n\
         exit 0\r\n",
    );
    script
}

/// When a hook runs.
#[derive(Clone, Copy)]
pub enum Hook {
    Before,
    After { status: &'static str },
}

/// Runs a hook of the machine's owner, its output in the job's log. False when the job has to fail for it. It knows the
/// job by the variables below; those of the pipeline don't reach it, so that a pipeline file can't change what it does.
pub async fn run_hook(
    path: &Path,
    hook: Hook,
    job: &ClaimedJob,
    workdir: &Path,
    log: &JobLog<'_>,
) -> bool {
    let mut variables = vec![
        ("FERRISGIT_JOB_NAME", job.name.clone()),
        ("FERRISGIT_JOB_STAGE", job.stage.clone()),
        (
            "FERRISGIT_JOB_REPOSITORY",
            format!("{}/{}", job.repository_owner, job.repository_name),
        ),
        ("FERRISGIT_JOB_COMMIT", job.commit_sha.clone()),
        ("FERRISGIT_JOB_DIR", workdir.display().to_string()),
    ];
    let moment = match hook {
        Hook::Before => "before",
        Hook::After { status } => {
            variables.push(("FERRISGIT_JOB_STATUS", status.to_string()));
            "after"
        }
    };
    let is_powershell = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ps1"));
    let program = if cfg!(windows) && is_powershell {
        Program::powershell(path)
    } else {
        Program::new(path, &[])
    };
    // Not in the job's folder: a program the job left there could be run in place of one the hook calls.
    let folder: PathBuf = path.parent().unwrap_or(Path::new("/")).to_path_buf();
    let (limit, interrupt) = watch::channel(None);
    let run = process::run(
        program,
        job.id,
        &folder,
        variables
            .into_iter()
            .map(|(name, value)| (name.to_string(), value)),
        log,
        Interrupt::new(interrupt),
    );
    let mut run = std::pin::pin!(run);
    let outcome = tokio::select! {
        outcome = &mut run => outcome,
        () = tokio::time::sleep(HOOK_LIMIT) => {
            limit.send_replace(Some(Interruption::TookTooLong));
            run.await
        }
    };
    let failure = match outcome {
        Outcome::Succeeded => return true,
        Outcome::Failed => "failed",
        Outcome::Interrupted(_) => "was stopped after 10 minutes",
    };
    log.line(&format!(
        "The hook this runner runs {moment} each job {failure}, so the job fails."
    ))
    .await;
    false
}
