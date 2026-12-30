//! Whole jobs run on this machine, against a server that only serves a repository and notes what the runner tells it.
//! They run on Linux, macOS and Windows alike.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use tokio::sync::watch;
use uuid::Uuid;

use crate::client::{ClaimedJob, JobResultStatus, RunnerClient};
use crate::config::{Executor, JobLimits, RunnerConfig};
use crate::executor::run_job;

const TOKEN: &str = "fgr_token_of_the_runner";

#[derive(Clone)]
struct Server {
    repositories: PathBuf,
    logs: Arc<Mutex<String>>,
    status: Arc<Mutex<&'static str>>,
}

async fn answer(State(server): State<Server>, request: Request) -> Response {
    let path = request.uri().path().to_string();
    if path.ends_with("/logs") && request.method() == Method::POST {
        let body = axum::body::to_bytes(request.into_body(), usize::MAX)
            .await
            .unwrap();
        server
            .logs
            .lock()
            .unwrap()
            .push_str(&String::from_utf8_lossy(&body));
        return StatusCode::NO_CONTENT.into_response();
    }
    if path.starts_with("/api/runner/jobs/") {
        let status = *server.status.lock().unwrap();
        return axum::Json(serde_json::json!({ "status": status })).into_response();
    }
    // Git's plain protocol: the files of the repository, as they are.
    match std::fs::read(server.repositories.join(path.trim_start_matches('/'))) {
        Ok(content) => content.into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn git(folder: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

struct Machine {
    folder: tempfile::TempDir,
    server: Server,
    client: RunnerClient,
    config: RunnerConfig,
    commit: String,
    stop: watch::Sender<bool>,
}

impl Machine {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("source");
        std::fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "-q"]);
        std::fs::write(source.join("greeting.txt"), "hello from the repository\n").unwrap();
        git(&source, &["add", "."]);
        git(&source, &["commit", "-q", "-m", "first"]);
        let commit = git(&source, &["rev-parse", "HEAD"]);
        let repositories = folder.path().join("served");
        std::fs::create_dir_all(repositories.join("alice")).unwrap();
        git(
            folder.path(),
            &["clone", "-q", "--bare", "source", "served/alice/app.git"],
        );
        git(&repositories.join("alice/app.git"), &["update-server-info"]);

        let server = Server {
            repositories,
            logs: Arc::default(),
            status: Arc::new(Mutex::new("running")),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = axum::Router::new()
            .fallback(answer)
            .with_state(server.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let config = RunnerConfig {
            server_url: url.clone(),
            token: TOKEN.to_string(),
            tags: vec!["host".to_string()],
            poll_interval_secs: 1,
            workdir_root: folder.path().join("work"),
            executor: Executor::Host,
            before_job: None,
            after_job: None,
            limits: JobLimits {
                time: Duration::from_secs(60 * 60),
                memory: None,
                cpus: None,
            },
        };
        Self {
            client: RunnerClient::new(url, TOKEN.to_string()),
            folder,
            server,
            config,
            commit,
            stop: watch::channel(false).0,
        }
    }

    /// `script` for `sh`, or for PowerShell on Windows.
    fn job(&self, sh: &[&str], powershell: &[&str]) -> ClaimedJob {
        let script = if cfg!(windows) { powershell } else { sh };
        ClaimedJob {
            id: Uuid::new_v4(),
            stage: "build".to_string(),
            name: "package".to_string(),
            image: None,
            script: script.iter().map(|line| line.to_string()).collect(),
            variables: BTreeMap::from([("GREETING".to_string(), "from the file".to_string())]),
            repository_owner: "alice".to_string(),
            repository_name: "app".to_string(),
            commit_sha: self.commit.clone(),
            ci_variables: BTreeMap::from([(
                "SIGNING_KEY".to_string(),
                "s3cret-signing-key".to_string(),
            )]),
            masked_values: vec!["s3cret-signing-key".to_string()],
            docker_image: None,
            artifacts: None,
        }
    }

    async fn run(&self, job: &ClaimedJob) -> JobResultStatus {
        let run = run_job(&self.client, job, &self.config, self.stop.subscribe());
        let status = tokio::time::timeout(Duration::from_secs(90), run)
            .await
            .expect("the job ends");
        let left: Vec<_> = std::fs::read_dir(&self.config.workdir_root)
            .unwrap()
            .collect();
        assert!(left.is_empty(), "nothing is left of the job: {left:?}");
        status
    }

    fn logs(&self) -> String {
        self.server.logs.lock().unwrap().clone()
    }

    /// Where a job writes something the test reads once its folder is gone.
    fn note(&self) -> PathBuf {
        self.folder.path().join("note.txt")
    }

    /// Runs `job` until it has written the id of a process to the note, then `interrupts` it.
    async fn run_until_noted(&self, job: &ClaimedJob, interrupt: impl Fn()) -> JobResultStatus {
        let interrupted = async {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !std::fs::read_to_string(self.note()).is_ok_and(|note| note.ends_with('\n')) {
                assert!(Instant::now() < deadline, "no process: {}", self.logs());
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(is_running(self.noted_process()), "it runs before");
            interrupt();
        };
        tokio::join!(self.run(job), interrupted).0
    }

    fn noted_process(&self) -> u32 {
        let note = std::fs::read_to_string(self.note()).unwrap();
        note.trim().trim_start_matches('\u{feff}').parse().unwrap()
    }

    fn hook(&self, name: &str, sh: &str, powershell: &str) -> PathBuf {
        let path = self
            .folder
            .path()
            .join(name)
            .with_extension(if cfg!(windows) { "ps1" } else { "sh" });
        if cfg!(windows) {
            std::fs::write(&path, powershell).unwrap();
        } else {
            std::fs::write(&path, format!("#!/bin/sh\n{sh}\n")).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

/// A process that ended but that nobody took note of yet doesn't run.
fn is_running(pid: u32) -> bool {
    let (program, args) = if cfg!(windows) {
        (
            "tasklist",
            vec!["/NH".into(), "/FI".into(), format!("PID eq {pid}")],
        )
    } else if cfg!(target_os = "linux") {
        ("cat", vec![format!("/proc/{pid}/stat")])
    } else {
        (
            "ps",
            vec![
                "-o".into(),
                "pid=,stat=".into(),
                "-p".into(),
                pid.to_string(),
            ],
        )
    };
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&output.stdout);
    output.contains(&pid.to_string()) && !output.contains(" Z")
}

#[tokio::test]
async fn a_job_runs_on_the_machine_with_its_files_and_variables_and_its_secrets_masked() {
    let machine = Machine::new().await;
    let job = machine.job(
        &[
            "cat greeting.txt",
            "echo \"variable $GREETING, key $SIGNING_KEY\"",
            "if [ -e .git ]; then echo git-is-there; fi",
            "printf 'not \\377 utf-8\\n'",
            "echo after",
        ],
        &[
            "Get-Content greeting.txt",
            "\"variable $env:GREETING, key $env:SIGNING_KEY\"",
            "if (Test-Path .git) { 'git-is-there' }",
            "$out = [Console]::OpenStandardOutput(); $out.Write([byte[]](110,111,116,32,255,10), 0, 6)",
            "'after'",
        ],
    );

    let status = machine.run(&job).await;

    let logs = machine.logs();
    assert_eq!(status, JobResultStatus::Success, "{logs}");
    assert!(logs.contains("hello from the repository"), "{logs}");
    assert!(logs.contains("variable from the file, key ***"), "{logs}");
    assert!(!logs.contains("git-is-there"), "{logs}");
    assert!(logs.contains("after"), "{logs}");
    assert!(!logs.contains("s3cret") && !logs.contains(TOKEN), "{logs}");
}

#[tokio::test]
async fn the_first_command_that_fails_ends_the_job() {
    let machine = Machine::new().await;
    let job = machine.job(
        &["echo before", "sh -c 'exit 3'", "echo never"],
        &["'before'", "cmd /c exit 3", "'never'"],
    );
    assert_eq!(machine.run(&job).await, JobResultStatus::Failed);
    let logs = machine.logs();
    assert!(logs.contains("before") && !logs.contains("never"), "{logs}");

    let job = machine.job(
        &["cat not-there", "echo never"],
        &["Get-Content not-there -ErrorAction Stop", "'never'"],
    );
    assert_eq!(machine.run(&job).await, JobResultStatus::Failed);
    let logs = machine.logs();
    assert!(logs.contains("not-there"), "it says why: {logs}");
    assert!(!logs.contains("never"), "{logs}");
}

#[tokio::test]
async fn canceling_a_job_leaves_no_process_behind() {
    let machine = Machine::new().await;
    let note = machine.note().display().to_string();
    // In a session of its own, out of reach of a signal to the job's group.
    let job = machine.job(
        &[
            &format!(
                "perl -e 'use POSIX; setsid(); $| = 1; open(F, q(>), q({note}.tmp)); print F qq($$\\n); close F; \
                 rename(q({note}.tmp), q({note})); sleep 300' & wait"
            ),
            "echo never",
        ],
        &[
            &format!(
                "$p = Start-Process ping -ArgumentList '-n','300','127.0.0.1' -PassThru -WindowStyle Hidden; \
                 [IO.File]::WriteAllText('{note}', \"$($p.Id)`n\"); Start-Sleep 300"
            ),
            "'never'",
        ],
    );

    let status = machine
        .run_until_noted(&job, || *machine.server.status.lock().unwrap() = "canceled")
        .await;

    assert_eq!(status, JobResultStatus::Failed);
    assert!(!is_running(machine.noted_process()));
    assert!(!machine.logs().contains("never"));
}

#[tokio::test]
async fn stopping_the_runner_stops_the_job_and_says_so() {
    let machine = Machine::new().await;
    let note = machine.note().display().to_string();
    let job = machine.job(
        &[&format!("echo $$ > '{note}'"), "sleep 300"],
        &[&format!(
            "[IO.File]::WriteAllText('{note}', \"$PID`n\"); Start-Sleep 300"
        )],
    );

    let status = machine
        .run_until_noted(&job, || {
            machine.stop.send_replace(true);
        })
        .await;

    assert_eq!(status, JobResultStatus::Failed);
    assert!(!is_running(machine.noted_process()));
    assert!(machine.logs().contains("The runner was stopped"));
}

#[tokio::test]
async fn a_process_left_in_the_background_neither_holds_the_job_nor_outlives_it() {
    let machine = Machine::new().await;
    let note = machine.note().display().to_string();
    let job = machine.job(
        &[&format!("sleep 300 & echo $! > '{note}'"), "echo done"],
        &[
            &format!(
                "$p = Start-Process ping -ArgumentList '-n','300','127.0.0.1' -PassThru -NoNewWindow; \
                 [IO.File]::WriteAllText('{note}', \"$($p.Id)`n\")"
            ),
            "'done'",
        ],
    );

    let status = machine.run(&job).await;

    assert_eq!(status, JobResultStatus::Success, "{}", machine.logs());
    assert!(!is_running(machine.noted_process()));
}

#[tokio::test]
async fn hooks_run_around_the_job_and_know_it_without_its_variables() {
    let mut machine = Machine::new().await;
    machine.config.before_job = Some(machine.hook(
        "before",
        "echo \"before $FERRISGIT_JOB_REPOSITORY $FERRISGIT_JOB_NAME [$SIGNING_KEY]\"",
        "\"before $env:FERRISGIT_JOB_REPOSITORY $env:FERRISGIT_JOB_NAME [$env:SIGNING_KEY]\"",
    ));
    machine.config.after_job = Some(machine.hook(
        "after",
        "echo \"after $FERRISGIT_JOB_STATUS\"; test -f \"$FERRISGIT_JOB_DIR/built.txt\" && echo built",
        "\"after $env:FERRISGIT_JOB_STATUS\"; if (Test-Path \"$env:FERRISGIT_JOB_DIR/built.txt\") { 'built' }",
    ));
    let job = machine.job(&["echo x > built.txt"], &["'x' > built.txt"]);

    let status = machine.run(&job).await;

    let logs = machine.logs();
    assert_eq!(status, JobResultStatus::Success, "{logs}");
    assert!(logs.contains("before alice/app package []"), "{logs}");
    assert!(logs.contains("after success"), "{logs}");
    assert!(logs.contains("built"), "{logs}");
}

#[tokio::test]
async fn a_hook_that_fails_fails_the_job_and_the_one_after_runs_all_the_same() {
    let mut machine = Machine::new().await;
    machine.config.before_job = Some(machine.hook("before", "exit 1", "exit 1"));
    machine.config.after_job = Some(machine.hook(
        "after",
        "echo \"after $FERRISGIT_JOB_STATUS\"",
        "\"after $env:FERRISGIT_JOB_STATUS\"",
    ));
    let job = machine.job(&["echo script-ran"], &["'script-ran'"]);
    assert_eq!(machine.run(&job).await, JobResultStatus::Failed);
    let logs = machine.logs();
    assert!(!logs.contains("script-ran"), "{logs}");
    assert!(logs.contains("after failed"), "{logs}");

    machine.config.before_job = None;
    machine.config.after_job = Some(machine.hook("after", "exit 1", "exit 1"));
    assert_eq!(machine.run(&job).await, JobResultStatus::Failed);
    assert!(machine.logs().contains("script-ran"));
}

#[tokio::test]
async fn a_job_that_asks_for_an_image_is_refused() {
    let machine = Machine::new().await;
    let job = ClaimedJob {
        image: Some("alpine:3.24".to_string()),
        ..machine.job(&["echo script-ran"], &["'script-ran'"])
    };
    assert_eq!(machine.run(&job).await, JobResultStatus::Failed);
    let logs = machine.logs();
    assert!(logs.contains("no container to run it in") && !logs.contains("script-ran"));
}
