use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;
use tokio::sync::watch;
use uuid::Uuid;

use crate::artifacts;
use crate::client::{ClaimedJob, JobResultStatus, RunnerClient, build_clone_url, git_credentials};
use crate::config::{Executor, JobLimits, RunnerConfig, prepare_workdir_root};
use crate::host::{self, Hook};
use crate::log::JobLog;
use crate::process::{Interrupt, Interruption, Outcome};

/// Shared by a job and its Docker daemon: the daemon's socket, its `docker` client in `bin`, the client's configuration
/// and plugins (buildx, compose) in `config`.
const DOCKER_DIR: &str = "/ferrisgit-docker";

/// The job's Docker daemon, when it has one: the container and the volume it shares with the job.
pub struct JobDocker {
    pub container: String,
    pub volume: String,
}

impl JobDocker {
    pub fn for_job(job_id: Uuid) -> Self {
        Self {
            container: format!("ferrisgit-job-{job_id}-docker"),
            volume: format!("ferrisgit-job-{job_id}-docker"),
        }
    }
}

/// The job's own container, named so that it can be stopped.
fn container_of(job_id: Uuid) -> String {
    format!("ferrisgit-job-{job_id}")
}

/// Processes and threads of one job: enough for a parallel build, and an end to one that starts others without stopping.
const MAX_PROCESSES: &str = "8192";

/// `docker run` of the job. With a daemon, the job reaches it through the shared volume's socket, and finds the copied
/// client last on its `PATH`, so an image that has its own keeps it.
pub fn build_docker_run_args(
    container: &str,
    limits: &JobLimits,
    image: &str,
    workdir: &Path,
    env: &BTreeMap<String, String>,
    script: &[String],
    docker: Option<&JobDocker>,
) -> Vec<String> {
    let mut args = vec![
        "run".to_string(),
        "--rm".to_string(),
        "--name".to_string(),
        container.to_string(),
        "--pids-limit".to_string(),
        MAX_PROCESSES.to_string(),
        "-v".to_string(),
        format!("{}:/workspace", workdir.display()),
        "-w".to_string(),
        "/workspace".to_string(),
    ];
    for (option, limit) in [("--memory", &limits.memory), ("--cpus", &limits.cpus)] {
        if let Some(limit) = limit {
            args.extend([option.to_string(), limit.clone()]);
        }
    }
    for (key, value) in env {
        args.push("-e".to_string());
        args.push(format!("{key}={value}"));
    }
    let mut command = script.join(" && ");
    if let Some(docker) = docker {
        args.extend([
            "-v".to_string(),
            format!("{}:{DOCKER_DIR}", docker.volume),
            "-e".to_string(),
            format!("DOCKER_HOST=unix://{DOCKER_DIR}/docker.sock"),
            "-e".to_string(),
            format!("DOCKER_CONFIG={DOCKER_DIR}/config"),
        ]);
        command = format!("export PATH=\"$PATH:{DOCKER_DIR}/bin\" && {command}");
    }
    args.push(image.to_string());
    args.push("sh".to_string());
    args.push("-c".to_string());
    args.push(command);
    args
}

/// `docker run` of the job's daemon: Docker-in-Docker, privileged, listening on the shared volume's socket only, never on
/// the network. It copies its client into the volume first.
pub fn build_docker_daemon_args(daemon_image: &str, docker: &JobDocker) -> Vec<String> {
    vec![
        "run".to_string(),
        "-d".to_string(),
        "--privileged".to_string(),
        "--name".to_string(),
        docker.container.clone(),
        "-e".to_string(),
        "DOCKER_TLS_CERTDIR=".to_string(),
        "-v".to_string(),
        format!("{}:{DOCKER_DIR}", docker.volume),
        "--entrypoint".to_string(),
        "sh".to_string(),
        daemon_image.to_string(),
        "-c".to_string(),
        // The same as the Kubernetes engine's (`docker_daemon_command` in job_containers.rs); a test compares them.
        format!(
            "mkdir -p {DOCKER_DIR}/bin {DOCKER_DIR}/config/cli-plugins && cp /usr/local/bin/docker {DOCKER_DIR}/bin/docker && cp /usr/local/libexec/docker/cli-plugins/* {DOCKER_DIR}/config/cli-plugins/ && exec dockerd-entrypoint.sh dockerd --host=unix://{DOCKER_DIR}/docker.sock"
        ),
    ]
}

/// Removes `.git` from a fresh clone: steps only need the working tree, and nothing of how the runner got it.
pub fn strip_git_metadata(workdir: &Path) -> std::io::Result<()> {
    let git_dir = workdir.join(".git");
    match std::fs::remove_dir_all(&git_dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Runs a program of the runner itself, `git` or `docker`, its output in the job's log line by line.
async fn run_streamed(
    program: &str,
    args: &[String],
    env: &[(String, String)],
    cwd: &Path,
    log: &JobLog<'_>,
) -> bool {
    let mut child = match Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(env.iter().cloned())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            log.line(&format!("failed to start {program}: {err}")).await;
            return false;
        }
    };

    let stdout = child.stdout.take().expect("stdout piped");
    let stderr = child.stderr.take().expect("stderr piped");
    tokio::join!(log.forward(stdout), log.forward(stderr));

    matches!(child.wait().await, Ok(status) if status.success())
}

/// How a job ended, for the runner. The server only hears of a success or a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobEnd {
    Success,
    Failed,
    Canceled,
}

impl JobEnd {
    fn of(succeeded: bool) -> Self {
        if succeeded {
            JobEnd::Success
        } else {
            JobEnd::Failed
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            JobEnd::Success => "success",
            JobEnd::Failed => "failed",
            JobEnd::Canceled => "canceled",
        }
    }
}

/// Runs a claimed job from its folder to its end, between the hooks of the machine's owner. `stop` turns true when the
/// runner has to stop: a job on the machine is then stopped too.
pub async fn run_job(
    client: &RunnerClient,
    job: &ClaimedJob,
    config: &RunnerConfig,
    stop: watch::Receiver<bool>,
) -> JobResultStatus {
    let log = JobLog::new(client, job);
    let workdir = config.workdir_root.join(job.id.to_string());
    // Left by an earlier try at the same job, when the runner was killed during it.
    remove_workdir(&workdir, &log).await;
    if let Err(err) = create_workdir(&workdir, config.executor) {
        log.line(&format!("failed to create workdir: {err}")).await;
        return JobResultStatus::Failed;
    }

    let ready = match &config.before_job {
        Some(hook) => host::run_hook(hook, Hook::Before, job, &workdir, &log).await,
        None => true,
    };
    let mut end = match (ready, config.executor) {
        (false, _) => JobEnd::Failed,
        (true, Executor::Docker) => {
            run_in_docker(client, job, &config.limits, &workdir, &log, stop).await
        }
        (true, Executor::Host) => {
            run_on_host(client, job, &config.limits, &workdir, &log, stop).await
        }
    };
    if let Some(hook) = &config.after_job {
        let after = Hook::After {
            status: end.as_str(),
        };
        if !host::run_hook(hook, after, job, &workdir, &log).await && end == JobEnd::Success {
            end = JobEnd::Failed;
        }
    }
    remove_workdir(&workdir, &log).await;
    match end {
        JobEnd::Success => JobResultStatus::Success,
        JobEnd::Failed | JobEnd::Canceled => JobResultStatus::Failed,
    }
}

fn create_workdir(workdir: &Path, executor: Executor) -> std::io::Result<()> {
    if let Some(root) = workdir.parent() {
        prepare_workdir_root(root)?;
    }
    std::fs::create_dir(workdir)?;
    // Other users of the machine have no business in it. A container may run as any user, so there it stays open.
    #[cfg(unix)]
    if executor == Executor::Host {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(workdir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = executor;
    Ok(())
}

/// Removes the job's folder, if it is there. Tries for a few seconds: Windows keeps the files of a process that was just
/// stopped a little longer, and a job may have left folders without the right to write.
async fn remove_workdir(workdir: &Path, log: &JobLog<'_>) {
    let mut tries = 0;
    loop {
        match std::fs::remove_dir_all(workdir) {
            Ok(()) => return,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(err) if tries == 10 => {
                tracing::error!(error = %err, folder = %workdir.display(), "failed to remove a job's folder");
                log.line(&format!("failed to remove the job's folder: {err}"))
                    .await;
                return;
            }
            Err(_) => {}
        }
        tries += 1;
        #[cfg(unix)]
        make_folders_writable(workdir);
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
}

/// Never through a symbolic link, which could lead out of the job's folder.
#[cfg(unix)]
fn make_folders_writable(folder: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700));
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            make_folders_writable(&entry.path());
        }
    }
}

/// Whether the repository in `workdir` holds `commit_sha`, asked quietly so a miss leaves nothing in the job log.
async fn has_commit(workdir: &Path, commit_sha: &str) -> bool {
    Command::new("git")
        .args(["cat-file", "-e", &format!("{commit_sha}^{{commit}}")])
        .current_dir(workdir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|status| status.success())
}

/// `git` for the runner. Without the machine's credential helpers, whose accounts are not for the jobs.
fn git_args(args: &[&str]) -> Vec<String> {
    ["-c", "credential.helper=", "-c", "core.longpaths=true"]
        .iter()
        .chain(args)
        .map(|arg| arg.to_string())
        .collect()
}

/// Puts the files of the job's commit in `workdir`, and nothing of the clone they come from.
async fn check_out(
    client: &RunnerClient,
    job: &ClaimedJob,
    workdir: &Path,
    log: &JobLog<'_>,
) -> bool {
    let clone_url = build_clone_url(
        &client.server_url,
        &job.repository_owner,
        &job.repository_name,
    );
    let credentials = git_credentials(&client.server_url, &client.token);
    let clone = git_args(&["clone", &clone_url, "."]);
    if !run_streamed("git", &clone, &credentials, workdir, log).await {
        return false;
    }
    // A merge request pipeline runs on the merge of two branches, a commit no branch points to: the clone doesn't
    // have it, so it is fetched by its id.
    if !has_commit(workdir, &job.commit_sha).await {
        let fetch = git_args(&["fetch", "-q", "origin", &job.commit_sha]);
        if !run_streamed("git", &fetch, &credentials, workdir, log).await {
            return false;
        }
    }
    let checkout = git_args(&["checkout", &job.commit_sha]);
    if !run_streamed("git", &checkout, &[], workdir, log).await {
        return false;
    }

    if let Err(err) = strip_git_metadata(workdir) {
        log.line(&format!(
            "failed to strip git metadata from the workdir: {err}"
        ))
        .await;
        return false;
    }
    true
}

fn job_variables(job: &ClaimedJob) -> BTreeMap<String, String> {
    let mut variables = job.variables.clone();
    variables.extend(job.ci_variables.clone());
    variables
}

/// Runs a job in a container, and stops it when the server no longer wants it, or when it takes too long.
async fn run_in_docker(
    client: &RunnerClient,
    job: &ClaimedJob,
    limits: &JobLimits,
    workdir: &Path,
    log: &JobLog<'_>,
    stop: watch::Receiver<bool>,
) -> JobEnd {
    let Some(image) = &job.image else {
        log.line("This job has no image, and this runner only runs jobs in containers.")
            .await;
        return JobEnd::Failed;
    };
    // `docker` would take it for an option. The server refuses it too.
    if image.starts_with('-') {
        log.line("This job's image is not a valid name.").await;
        return JobEnd::Failed;
    }
    let container = container_of(job.id);
    let docker = job
        .docker_image
        .as_ref()
        .map(|image| (image, JobDocker::for_job(job.id)));
    // Left by an earlier try at the same job, when the runner was killed during it.
    remove_containers(&container, docker.as_ref().map(|(_, d)| d), workdir).await;

    let (sender, receiver) = watch::channel(None);
    let mut interrupted = Interrupt::new(receiver);
    let run = async {
        if !check_out(client, job, workdir, log).await {
            return false;
        }
        if let Some((daemon_image, docker)) = &docker
            && !start_docker_daemon(client, job.id, daemon_image, docker, workdir).await
        {
            return false;
        }
        let docker_args = build_docker_run_args(
            &container,
            limits,
            image,
            workdir,
            &job_variables(job),
            &job.script,
            docker.as_ref().map(|(_, docker)| docker),
        );
        run_streamed("docker", &docker_args, &[], workdir, log).await
    };
    let outcome = tokio::select! {
        succeeded = run => if succeeded { Outcome::Succeeded } else { Outcome::Failed },
        interruption = interrupted.requested() => Outcome::Interrupted(interruption),
        never = host::watch_for_interruption(client, job.id, limits.time, stop, sender) => match never {},
    };
    // Stopping the `docker` command leaves its container running.
    remove_containers(&container, docker.as_ref().map(|(_, d)| d), workdir).await;
    end_of(client, job, limits, workdir, log, outcome).await
}

/// Keeps the artifacts of a job that ran to its end, and says in the log why another one was stopped.
async fn end_of(
    client: &RunnerClient,
    job: &ClaimedJob,
    limits: &JobLimits,
    workdir: &Path,
    log: &JobLog<'_>,
    outcome: Outcome,
) -> JobEnd {
    let succeeded = match outcome {
        Outcome::Succeeded => true,
        Outcome::Failed => false,
        Outcome::Interrupted(Interruption::Canceled) => return JobEnd::Canceled,
        Outcome::Interrupted(Interruption::RunnerStopped) => {
            log.line("The runner was stopped, and the job with it.")
                .await;
            return JobEnd::Failed;
        }
        Outcome::Interrupted(Interruption::TookTooLong) => {
            log.line(&format!(
                "The job was stopped after {} minutes, the most this runner gives one.",
                limits.time.as_secs() / 60
            ))
            .await;
            return JobEnd::Failed;
        }
    };
    JobEnd::of(keep_artifacts(client, job, workdir, succeeded).await)
}

/// Runs a job directly on this machine. Stops when the server no longer wants it, or when the runner has to stop.
async fn run_on_host(
    client: &RunnerClient,
    job: &ClaimedJob,
    limits: &JobLimits,
    workdir: &Path,
    log: &JobLog<'_>,
    stop: watch::Receiver<bool>,
) -> JobEnd {
    if job.image.is_some() {
        log.line("This job asks for an image, and this runner has no container to run it in.")
            .await;
        return JobEnd::Failed;
    }
    let (sender, receiver) = watch::channel(None);
    let interrupt = Interrupt::new(receiver);
    let run = async {
        let mut interrupted = interrupt.clone();
        let checked_out = tokio::select! {
            checked_out = check_out(client, job, workdir, log) => checked_out,
            interruption = interrupted.requested() => return Outcome::Interrupted(interruption),
        };
        if !checked_out {
            return Outcome::Failed;
        }
        host::run_script(job, workdir, job_variables(job), log, interrupt.clone()).await
    };
    let outcome = tokio::select! {
        outcome = run => outcome,
        never = host::watch_for_interruption(client, job.id, limits.time, stop, sender) => match never {},
    };
    end_of(client, job, limits, workdir, log, outcome).await
}

/// Uploads the artifacts the job keeps when it ends this way. Gives how it ends with that.
async fn keep_artifacts(
    client: &RunnerClient,
    job: &ClaimedJob,
    workdir: &Path,
    succeeded: bool,
) -> bool {
    match &job.artifacts {
        Some(artifacts) if artifacts.applies(succeeded) => {
            upload_artifacts(client, job.id, &artifacts.paths, workdir).await && succeeded
        }
        _ => succeeded,
    }
}

/// Puts the files the paths match in a `.tar.gz` beside the job's folder, and sends it. Says in the job's log what it
/// did; false when the job has to fail for it.
async fn upload_artifacts(
    client: &RunnerClient,
    job_id: Uuid,
    paths: &[String],
    workdir: &Path,
) -> bool {
    let log = |line: String| async move {
        let _ = client.append_logs(job_id, &format!("{line}\n")).await;
    };
    let folder = workdir.to_path_buf();
    let patterns = paths.to_vec();
    let archive = workdir.with_extension("artifacts.tar.gz");
    let target = archive.clone();
    let written = tokio::task::spawn_blocking(move || {
        let found = artifacts::collect(&folder, &patterns);
        if found.is_empty() {
            return Ok(None);
        }
        artifacts::write_archive(&folder, &found, &target).map(|size| Some((found.len(), size)))
    })
    .await;
    let outcome = match written {
        Ok(Ok(None)) => {
            log("No file matches the artifacts paths: nothing is uploaded.".to_string()).await;
            true
        }
        Ok(Ok(Some((count, size)))) => {
            log(format!(
                "Uploading the artifacts: {count} path(s), {}.",
                human_size(size)
            ))
            .await;
            match client.upload_artifacts(job_id, &archive).await {
                Ok(()) => true,
                Err(reason) => {
                    log(format!("The artifacts could not be uploaded: {reason}")).await;
                    false
                }
            }
        }
        Ok(Err(err)) => {
            log(format!("The artifacts could not be archived: {err}")).await;
            false
        }
        Err(err) => {
            log(format!("The artifacts could not be archived: {err}")).await;
            false
        }
    };
    let _ = std::fs::remove_file(&archive);
    outcome
}

fn human_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1024 * 1024 => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
        b if b >= 1024 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

/// Starts the job's daemon and waits until it answers, two minutes at most; says in the job's log when it does not.
async fn start_docker_daemon(
    client: &RunnerClient,
    job_id: Uuid,
    image: &str,
    docker: &JobDocker,
    workdir: &Path,
) -> bool {
    let started = Command::new("docker")
        .args(build_docker_daemon_args(image, docker))
        .current_dir(workdir)
        .stdout(Stdio::null())
        .output()
        .await;
    match started {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            let _ = client
                .append_logs(
                    job_id,
                    &format!(
                        "failed to start the job's Docker daemon: {}\n",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ),
                )
                .await;
            return false;
        }
        Err(err) => {
            let _ = client
                .append_logs(job_id, &format!("failed to start docker: {err}\n"))
                .await;
            return false;
        }
    }
    let socket = format!("--host=unix://{DOCKER_DIR}/docker.sock");
    for _ in 0..120 {
        let ready = Command::new("docker")
            .args(["exec", &docker.container, "docker", &socket, "info"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|status| status.success());
        if ready {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    let _ = client
        .append_logs(
            job_id,
            "the job's Docker daemon did not answer within two minutes\n",
        )
        .await;
    false
}

/// Removes the job's container, then its daemon with its images, its layers and the shared volume, whatever they do.
async fn remove_containers(container: &str, docker: Option<&JobDocker>, workdir: &Path) {
    let mut commands = vec![vec!["rm", "--force", "--volumes", container]];
    if let Some(docker) = docker {
        commands.push(vec!["rm", "--force", "--volumes", &docker.container]);
        commands.push(vec!["volume", "rm", "--force", &docker.volume]);
    }
    for args in commands {
        let _ = Command::new("docker")
            .args(args)
            .current_dir(workdir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_limits() -> JobLimits {
        JobLimits {
            time: std::time::Duration::from_secs(60),
            memory: None,
            cpus: None,
        }
    }

    #[test]
    fn build_docker_run_args_mounts_the_workdir_and_chains_the_script_with_and() {
        let mut env = BTreeMap::new();
        env.insert("RUST_LOG".to_string(), "debug".to_string());
        let script = vec!["cargo build".to_string(), "cargo test".to_string()];

        let limited = JobLimits {
            memory: Some("4g".to_string()),
            cpus: Some("1.5".to_string()),
            ..no_limits()
        };
        let args = build_docker_run_args(
            "job-1",
            &limited,
            "rust:1.82",
            Path::new("/tmp/job-1"),
            &env,
            &script,
            None,
        );

        assert_eq!(
            args,
            vec![
                "run",
                "--rm",
                "--name",
                "job-1",
                "--pids-limit",
                "8192",
                "-v",
                "/tmp/job-1:/workspace",
                "-w",
                "/workspace",
                "--memory",
                "4g",
                "--cpus",
                "1.5",
                "-e",
                "RUST_LOG=debug",
                "rust:1.82",
                "sh",
                "-c",
                "cargo build && cargo test",
            ]
        );
    }

    #[test]
    fn a_job_gets_the_same_daemon_and_script_as_on_kubernetes() {
        use ferrisgit_domain::job_containers as kubernetes;
        let script = vec!["cargo build".to_string(), "cargo test".to_string()];
        let docker = JobDocker::for_job(Uuid::nil());
        let run = |docker| {
            build_docker_run_args(
                "job",
                &no_limits(),
                "alpine",
                Path::new("/w"),
                &BTreeMap::new(),
                &script,
                docker,
            )
        };

        assert_eq!(DOCKER_DIR, kubernetes::DOCKER_DIR);
        assert_eq!(
            build_docker_daemon_args("dind", &docker).last(),
            Some(&kubernetes::docker_daemon_command())
        );
        assert_eq!(
            run(None).last(),
            Some(&kubernetes::job_shell_script(&script, false))
        );
        let with_docker = run(Some(&docker));
        assert_eq!(
            with_docker.last(),
            Some(&kubernetes::job_shell_script(&script, true))
        );
        for (name, value) in kubernetes::docker_job_env() {
            assert!(with_docker.contains(&format!("{name}={value}")));
        }
        assert!(with_docker.contains(&format!("/w:{}", kubernetes::WORKSPACE_DIR)));
    }

    #[test]
    fn build_docker_run_args_with_no_env_vars_omits_any_dash_e_flags() {
        let args = build_docker_run_args(
            "job",
            &no_limits(),
            "alpine",
            Path::new("/tmp/job-2"),
            &BTreeMap::new(),
            &["echo hi".to_string()],
            None,
        );

        assert!(!args.contains(&"-e".to_string()));
        assert_eq!(args.last().unwrap(), "echo hi");
    }

    #[test]
    fn with_a_daemon_the_job_shares_its_socket_and_finds_its_client_last_on_the_path() {
        let docker = JobDocker::for_job(Uuid::nil());

        let args = build_docker_run_args(
            "job",
            &no_limits(),
            "rust:1",
            Path::new("/tmp/job-3"),
            &BTreeMap::new(),
            &["docker build .".to_string()],
            Some(&docker),
        );

        let volume = format!("{}:/ferrisgit-docker", docker.volume);
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-v" && pair[1] == volume)
        );
        assert!(
            args.windows(2).any(|pair| pair[0] == "-e"
                && pair[1] == "DOCKER_HOST=unix:///ferrisgit-docker/docker.sock")
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-e" && pair[1] == "DOCKER_CONFIG=/ferrisgit-docker/config")
        );
        assert!(
            !args.contains(&"--privileged".to_string()),
            "the job itself is not privileged"
        );
        assert_eq!(
            args.last().unwrap(),
            "export PATH=\"$PATH:/ferrisgit-docker/bin\" && docker build ."
        );
    }

    #[test]
    fn the_daemon_is_privileged_and_listens_on_the_shared_socket_only() {
        let docker = JobDocker::for_job(Uuid::nil());

        let args = build_docker_daemon_args("docker:29-dind", &docker);

        assert!(args.contains(&"--privileged".to_string()));
        assert!(args.contains(&"DOCKER_TLS_CERTDIR=".to_string()));
        let command = args.last().unwrap();
        assert!(command.ends_with("dockerd --host=unix:///ferrisgit-docker/docker.sock"));
        assert!(!command.contains("tcp://"), "no network listener");
        assert!(!args.iter().any(|arg| arg == "-p" || arg == "--publish"));
    }

    /// Runs real `git` against a real temp repository.
    fn git(cwd: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(cwd)
            .status()
            .expect("failed to run git");
        assert!(status.success(), "git {args:?} failed in {}", cwd.display());
    }

    #[test]
    fn stripping_git_metadata_removes_the_credential_bearing_clone_url_from_the_workdir() {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("origin.git");
        std::fs::create_dir_all(&origin).unwrap();
        git(
            tmp.path(),
            &[
                "init",
                "--bare",
                "-q",
                "-b",
                "main",
                origin.to_str().unwrap(),
            ],
        );

        let seed = tmp.path().join("seed");
        std::fs::create_dir_all(&seed).unwrap();
        git(&seed, &["init", "-q"]);
        std::fs::write(seed.join("README.md"), "hello\n").unwrap();
        git(&seed, &["add", "."]);
        git(
            &seed,
            &[
                "-c",
                "user.email=t@example.com",
                "-c",
                "user.name=t",
                "commit",
                "-q",
                "-m",
                "seed",
            ],
        );
        git(
            &seed,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        git(&seed, &["push", "-q", "origin", "HEAD:refs/heads/main"]);

        let workdir = tmp.path().join("workdir");
        std::fs::create_dir_all(&workdir).unwrap();
        git(
            tmp.path(),
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                workdir.to_str().unwrap(),
            ],
        );
        strip_git_metadata(&workdir).unwrap();

        assert!(
            !workdir.join(".git").exists(),
            ".git must be gone before the workdir is bind-mounted into the job container"
        );
        assert!(
            workdir.join("README.md").exists(),
            "the checked-out working tree the job actually needs must survive"
        );
    }

    #[test]
    fn stripping_git_metadata_is_a_no_op_when_there_is_no_dot_git_directory() {
        let tmp = tempfile::tempdir().unwrap();
        strip_git_metadata(tmp.path()).expect("a workdir with no .git must not be an error");
    }
}
