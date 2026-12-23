//! Runners that run jobs directly on their machine (#132): they only get tagged jobs without an image, nobody else gets
//! those, and a job stops with everything it started once its pipeline is canceled.

mod common;

use common::git::push_files;
use common::http::{Api, mint_api_token, post, post_empty, put};
use common::{assert_error, poll_until};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Duration;

const PIPELINE_FILE: &str = r#"stages: [build]
jobs:
  lint: { stage: build, image: alpine, script: ["true"] }
  test: { stage: build, image: alpine, script: ["true"], tags: [mac] }
  sign: { stage: build, script: ["codesign app"], tags: [mac] }
"#;

struct World {
    api: Api,
    admin: String,
    repository_id: String,
}

impl World {
    async fn start(pool: PgPool) -> Self {
        let api = Api::start(pool).await;
        let admin = api.login("admin", "adminpassword123").await;
        let body = json!({ "name": "app", "visibility": "private" });
        let repository = api.post(&admin, "/repositories", body).await;
        let repository_id = repository["id"].as_str().unwrap().to_string();
        Self {
            api,
            admin,
            repository_id,
        }
    }

    async fn push(&self, branch: &str, file: &str) {
        let token = mint_api_token(&self.api.client, self.api.addr, &self.admin, branch).await;
        let url = format!("http://admin:{token}@{}/admin/app.git", self.api.addr);
        let files: [(&str, &[u8]); 1] = [(".ferrisgit-ci.yml", file.as_bytes())];
        assert!(push_files(&url, branch, "ci", &files).await);
    }

    /// The latest one.
    async fn pipeline(&self) -> Value {
        let route = format!("/repositories/{}/pipelines", self.repository_id);
        let pipelines = self.api.get(&self.admin, &route).await;
        let id = pipelines[0]["id"].as_str().unwrap();
        self.api.get(&self.admin, &format!("/pipelines/{id}")).await
    }

    async fn runner(&self, name: &str) -> String {
        let body = json!({ "name": name, "tags": ["mac"] });
        let runner = self.api.post(&self.admin, "/admin/runners", body).await;
        runner["token"].as_str().unwrap().to_string()
    }

    async fn claim(&self, runner: &str, executor: &str) -> Option<Value> {
        let body = json!({ "tags": [], "executor": executor });
        let route = "/runner/jobs/claim";
        let response = post(&self.api.client, self.api.addr, runner, route, &body).await;
        match response.status().as_u16() {
            204 => None,
            200 => Some(response.json().await.unwrap()),
            other => panic!("claim answered {other}"),
        }
    }

    async fn use_engine(&self, engine: &str) {
        let settings =
            json!({ "executionEngine": engine, "k8sNamespace": "ferrisgit-no-such-namespace" });
        let route = "/admin/settings";
        let saved = put(
            &self.api.client,
            self.api.addr,
            &self.admin,
            route,
            &settings,
        )
        .await;
        assert!(saved.status().is_success());
    }

    async fn post_empty(&self, route: &str) -> reqwest::Response {
        post_empty(&self.api.client, self.api.addr, &self.admin, route).await
    }
}

fn job<'a>(pipeline: &'a Value, name: &str) -> &'a Value {
    let mut jobs = pipeline["jobs"].as_array().unwrap().iter();
    jobs.find(|job| job["name"] == name).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_a_host_runner_gets_a_job_without_an_image_and_it_gets_no_other(pool: PgPool) {
    let w = World::start(pool).await;
    let docker = w.runner("container").await;
    w.push("main", PIPELINE_FILE).await;

    let mut claimed = Vec::new();
    while let Some(job) = w.claim(&docker, "docker").await {
        assert_eq!(job["image"], "alpine");
        claimed.push(job["name"].as_str().unwrap().to_string());
    }
    claimed.sort();
    assert_eq!(claimed, ["lint", "test"]);
    // A runner from before host runners says nothing of itself.
    let route = "/runner/jobs/claim";
    let silent = post_empty(&w.api.client, w.api.addr, &docker, route).await;
    assert_eq!(silent.status(), 204);
    let pipeline = w.pipeline().await;
    assert_eq!(job(&pipeline, "sign")["noMatchingRunner"], true);
    assert_eq!(job(&pipeline, "sign")["image"], Value::Null);
    assert_eq!(job(&pipeline, "test")["noMatchingRunner"], false);

    w.push("other", PIPELINE_FILE).await;
    let host = w.runner("mac-mini").await;
    for _ in 0..2 {
        let job = w.claim(&host, "host").await.expect("a job for the machine");
        assert_eq!(job["name"], "sign");
        assert!(job.get("image").is_none() && job.get("dockerImage").is_none());
        assert!(job["ciVariables"].get("CI_JOB_IMAGE").is_none());
    }
    assert!(w.claim(&host, "host").await.is_none());
    assert_eq!(job(&w.pipeline().await, "sign")["noMatchingRunner"], false);

    let runners = w.api.get(&w.admin, "/admin/runners").await;
    let executor = |name: &str| {
        let mut runners = runners.as_array().unwrap().iter();
        runners.find(|r| r["name"] == name).unwrap()["executor"].clone()
    };
    assert_eq!(executor("container"), "docker");
    assert_eq!(executor("mac-mini"), "host");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_runner_learns_that_its_job_was_canceled_and_nothing_of_the_others(pool: PgPool) {
    let w = World::start(pool).await;
    let host = w.runner("mac-mini").await;
    let stranger = w.runner("other").await;
    w.push("main", PIPELINE_FILE).await;
    let claimed = w.claim(&host, "host").await.unwrap();
    let route = format!("/runner/jobs/{}", claimed["id"].as_str().unwrap());

    assert_eq!(w.api.get(&host, &route).await["status"], "running");
    assert_eq!(w.api.get_status(&stranger, &route).await, 404);

    let pipeline = w.pipeline().await;
    let cancel = format!("/pipelines/{}/cancel", pipeline["id"].as_str().unwrap());
    assert!(w.post_empty(&cancel).await.status().is_success());
    assert_eq!(w.api.get(&host, &route).await["status"], "canceled");
}

#[sqlx::test(migrations = "../../migrations")]
async fn kubernetes_alone_refuses_a_job_without_an_image_and_says_why(pool: PgPool) {
    let w = World::start(pool).await;
    let host = w.runner("mac-mini").await;
    w.push("main", PIPELINE_FILE).await;
    let claimed = w.claim(&host, "host").await.unwrap();
    let result = format!("/runner/jobs/{}/result", claimed["id"].as_str().unwrap());
    let failed = json!({ "status": "failed" });
    let reported = post(&w.api.client, w.api.addr, &host, &result, &failed).await;
    assert!(reported.status().is_success());
    let before = w.pipeline().await;
    let cancel = format!("/pipelines/{}/cancel", before["id"].as_str().unwrap());
    assert!(w.post_empty(&cancel).await.status().is_success());

    w.use_engine("kubernetes").await;
    let reason = "job 'sign' has no image, so only a host runner can run it, and this instance runs all its jobs on Kubernetes";
    let rerun = format!("/pipelines/{}/rerun", before["id"].as_str().unwrap());
    assert_error(w.post_empty(&rerun).await, 400, reason).await;

    w.push("other", PIPELINE_FILE).await;
    let pipeline = w.pipeline().await;
    assert_eq!(pipeline["status"], "failed");
    assert!(pipeline.to_string().contains(reason), "{pipeline:#}");
}

/// Kills the runner on drop, failed assertions included.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The real runner, on this machine. Its own tests cover what differs from one system to another.
#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../../migrations")]
async fn a_real_host_runner_runs_a_job_and_a_canceled_one_leaves_nothing_behind(pool: PgPool) {
    let w = World::start(pool).await;
    let variable =
        json!({ "key": "SIGNING_KEY", "value": "s3cret-key", "masked": true, "protected": false });
    let route = format!("/repositories/{}/ci-variables", w.repository_id);
    let created = post(&w.api.client, w.api.addr, &w.admin, &route, &variable).await;
    assert!(created.status().is_success());
    let token = w.runner("mac-mini").await;
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().join("work");
    let runner = escargot::CargoBuild::new()
        .manifest_path(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../ferrisgit-runner/Cargo.toml"
        ))
        .bin("ferrisgit-runner")
        .run()
        .expect("failed to build ferrisgit-runner");
    let _runner = KillOnDrop(
        std::process::Command::new(runner.path())
            .env("FERRISGIT_SERVER_URL", format!("http://{}", w.api.addr))
            .env("FERRISGIT_RUNNER_TOKEN", &token)
            .env("FERRISGIT_RUNNER_EXECUTOR", "host")
            .env("FERRISGIT_POLL_INTERVAL_SECS", "1")
            .env("FERRISGIT_WORKDIR_ROOT", &work)
            .spawn()
            .unwrap(),
    );
    let finished = |status: &'static str| {
        let w = &w;
        poll_until(
            move || async move {
                let pipeline = w.pipeline().await;
                (pipeline["status"] == status).then_some(pipeline)
            },
            Duration::from_secs(30),
            "the pipeline to end",
        )
    };

    w.push(
        "main",
        "stages: [build]\njobs:\n  sign:\n    stage: build\n    tags: [mac]\n    script:\n      - ls -a\n      - echo \"key $SIGNING_KEY, token [$FERRISGIT_RUNNER_TOKEN]\"\n",
    )
    .await;
    let pipeline = finished("success").await;
    let logs = job(&pipeline, "sign")["logs"].as_str().unwrap();
    assert!(logs.contains(".ferrisgit-ci.yml"), "{logs}");
    assert!(logs.contains("key ***, token []"), "{logs}");

    let pid_file = folder.path().join("pid");
    let file = format!(
        "stages: [build]\njobs:\n  sign:\n    stage: build\n    tags: [mac]\n    script:\n      - setsid sleep 300 & echo $! > {}; wait\n",
        pid_file.display()
    );
    w.push("other", &file).await;
    let pid = poll_until(
        || async {
            let pid = std::fs::read_to_string(&pid_file).ok()?;
            pid.ends_with('\n').then(|| json!(pid.trim()))
        },
        Duration::from_secs(30),
        "the job to start its process",
    )
    .await;
    let environment = format!("/proc/{}/environ", pid.as_str().unwrap());
    assert!(std::path::Path::new(&environment).exists());
    let cancel = format!(
        "/pipelines/{}/cancel",
        w.pipeline().await["id"].as_str().unwrap()
    );
    assert!(w.post_empty(&cancel).await.status().is_success());

    poll_until(
        || async {
            // A process that was stopped has no environment left, even before it is reaped.
            let stopped = std::fs::read(&environment).map_or(true, |content| content.is_empty());
            let cleaned = std::fs::read_dir(&work).unwrap().next().is_none();
            (stopped && cleaned).then_some(Value::Null)
        },
        Duration::from_secs(20),
        "the process and the folder to go",
    )
    .await;
    assert_eq!(w.pipeline().await["status"], "canceled");
}
