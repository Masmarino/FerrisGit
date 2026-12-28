//! Jobs that wait for someone to start them, and pipelines started by hand, with a runner that takes their jobs.

mod common;

use common::USER_PASSWORD;
use common::git::{commit_file, git};
use common::http::{create_user, get_json, login, mint_api_token, post, post_empty, post_json};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::net::SocketAddr;
use std::path::PathBuf;

/// `release` waits to be started and `announce` needs it. `summary` comes after them and waits for neither.
const PIPELINE_FILE: &str = r#"stages: [build, deploy, report]
jobs:
  compile: { stage: build, image: alpine, script: ["make"] }
  release: { stage: deploy, image: alpine, script: ["release"], rules: { manual: true } }
  announce: { stage: deploy, image: alpine, script: ["announce"], needs: [release] }
  summary: { stage: report, image: alpine, script: ["summary"] }
"#;

struct World {
    addr: SocketAddr,
    client: reqwest::Client,
    admin: String,
    /// A Contributor.
    bob: String,
    repo_id: String,
    runner: String,
    work: PathBuf,
    _parent: tempfile::TempDir,
    _app: common::App,
}

impl World {
    /// Nothing is pushed yet, `main` is protected, and `TOKEN` is a protected variable.
    async fn start(pool: PgPool) -> Self {
        let app = common::spawn_app(pool).await;
        let addr = app.addr;
        let client = reqwest::Client::new();
        let admin = login(&client, addr, "admin", "adminpassword123").await;
        let repo: Value = post_json(
            &client,
            addr,
            &admin,
            "/repositories",
            &json!({ "name": "hello", "visibility": "private" }),
        )
        .await;
        let repo_id = repo["id"].as_str().unwrap().to_string();
        let route = |rest: &str| format!("/repositories/{repo_id}/{rest}");
        create_user(&client, addr, &admin, "bob").await;
        let bob = login(&client, addr, "bob", USER_PASSWORD).await;
        for (path, body) in [
            (
                "collaborators",
                json!({ "username": "bob", "role": "contributor" }),
            ),
            ("protected-branches", json!({ "pattern": "main" })),
            ("ci-variables", json!({ "key": "TOKEN", "value": "s3cret" })),
            (
                "ci-variables",
                json!({ "key": "REGION", "value": "eu", "masked": false, "protected": false }),
            ),
        ] {
            let response = post(&client, addr, &admin, &route(path), &body).await;
            assert!(response.status().is_success(), "{path}");
        }
        let runner: Value = post_json(
            &client,
            addr,
            &admin,
            "/admin/runners",
            &json!({ "name": "test", "tags": [] }),
        )
        .await;

        let parent = tempfile::tempdir().unwrap();
        let token = mint_api_token(&client, addr, &admin, "dev").await;
        let url = format!("http://admin:{token}@{addr}/admin/hello.git");
        git(&["clone", "-q", &url, "work"], parent.path()).await;
        let work = parent.path().join("work");
        commit_file(&work, ".ferrisgit-ci.yml", PIPELINE_FILE, "ci").await;
        Self {
            addr,
            client,
            admin,
            bob,
            runner: runner["token"].as_str().unwrap().to_string(),
            repo_id,
            work,
            _parent: parent,
            _app: app,
        }
    }

    /// Pushes `HEAD` to `refspec` and returns the newest pipeline.
    async fn push(&self, refspec: &str) -> String {
        git(&["push", "-q", "origin", refspec], &self.work).await;
        let route = format!("/repositories/{}/pipelines", self.repo_id);
        let pipelines = get_json(&self.client, self.addr, &self.admin, &route).await;
        pipelines[0]["id"].as_str().unwrap().to_string()
    }

    /// Runs what is waiting, every job succeeding. Returns the claimed jobs, in order.
    async fn run_jobs(&self) -> Vec<Value> {
        self.run_jobs_failing(&[]).await
    }

    /// Runs what is waiting, the jobs of `failing` ending as failed.
    async fn run_jobs_failing(&self, failing: &[&str]) -> Vec<Value> {
        let mut claimed = vec![];
        loop {
            let response =
                post_empty(&self.client, self.addr, &self.runner, "/runner/jobs/claim").await;
            if response.status() != 200 {
                return claimed;
            }
            let job: Value = response.json().await.unwrap();
            let route = format!("/runner/jobs/{}/result", job["id"].as_str().unwrap());
            let status = match failing.contains(&job["name"].as_str().unwrap()) {
                true => "failed",
                false => "success",
            };
            let reported = post(
                &self.client,
                self.addr,
                &self.runner,
                &route,
                &json!({ "status": status }),
            )
            .await;
            assert!(reported.status().is_success());
            claimed.push(job);
        }
    }

    async fn pipeline(&self, id: &str) -> Value {
        get_json(
            &self.client,
            self.addr,
            &self.admin,
            &format!("/pipelines/{id}"),
        )
        .await
    }

    async fn play(&self, who: &str, pipeline: &Value, name: &str) -> reqwest::Response {
        let route = format!(
            "/pipelines/{}/jobs/{}/play",
            pipeline["id"].as_str().unwrap(),
            job(pipeline, name)["id"].as_str().unwrap()
        );
        post_empty(&self.client, self.addr, who, &route).await
    }

    async fn run_pipeline(&self, who: &str, body: Value) -> reqwest::Response {
        let route = format!("/repositories/{}/pipelines", self.repo_id);
        post(&self.client, self.addr, who, &route, &body).await
    }
}

/// An error whose message says `part`.
async fn assert_refused(response: reqwest::Response, status: u16, part: &str) {
    assert_eq!(response.status().as_u16(), status, "{part}");
    let body: Value = response.json().await.unwrap();
    let message = body["error"].as_str().unwrap();
    assert!(message.contains(part), "{message:?} should say {part:?}");
}

fn job<'a>(pipeline: &'a Value, name: &str) -> &'a Value {
    let jobs = pipeline["jobs"].as_array().unwrap();
    jobs.iter().find(|job| job["name"] == name).unwrap()
}

fn names(jobs: &[Value]) -> Vec<&str> {
    jobs.iter()
        .map(|job| job["name"].as_str().unwrap())
        .collect()
}

fn statuses(pipeline: &Value) -> Vec<String> {
    let jobs = pipeline["jobs"].as_array().unwrap();
    jobs.iter()
        .map(|job| {
            format!(
                "{} {}",
                job["name"].as_str().unwrap(),
                job["status"].as_str().unwrap()
            )
        })
        .collect()
}

#[sqlx::test]
async fn a_release_job_stays_idle_on_a_push_until_a_maintainer_starts_it(pool: PgPool) {
    let w = World::start(pool).await;
    let id = w.push("HEAD:refs/heads/main").await;

    assert_eq!(names(&w.run_jobs().await), ["compile", "summary"]);
    let settled = w.pipeline(&id).await;
    assert_eq!(settled["status"], "success", "nothing left runs on its own");
    assert_eq!(
        statuses(&settled),
        [
            "compile success",
            "announce pending",
            "release manual",
            "summary success"
        ]
    );
    assert_eq!(job(&settled, "release")["manual"], true);
    assert_eq!(job(&settled, "release")["startedBy"], Value::Null);

    assert_refused(
        w.play(&w.bob, &settled, "release").await,
        403,
        "only a Maintainer can start its jobs",
    )
    .await;
    assert_refused(
        w.play(&w.admin, &settled, "compile").await,
        400,
        "only a manual job",
    )
    .await;

    let started = w.play(&w.admin, &settled, "release").await;
    assert_eq!(started.status(), 200);
    let started: Value = started.json().await.unwrap();
    assert_eq!(started["status"], "pending");
    assert_eq!(started["startedBy"]["username"], "admin");
    assert_eq!(w.pipeline(&id).await["status"], "running");
    assert_refused(
        w.play(&w.admin, &settled, "release").await,
        409,
        "isn't waiting to be started",
    )
    .await;

    let jobs = w.run_jobs().await;
    assert_eq!(names(&jobs), ["release", "announce"]);
    assert_eq!(jobs[0]["ciVariables"]["TOKEN"], "s3cret");
    assert_eq!(jobs[0]["ciVariables"]["CI_JOB_MANUAL"], "true");
    assert!(jobs[1]["ciVariables"].get("CI_JOB_MANUAL").is_none());
    let done = w.pipeline(&id).await;
    assert_eq!(done["status"], "success");
    assert_eq!(job(&done, "release")["status"], "success");
    assert_eq!(job(&done, "release")["startedBy"]["username"], "admin");
}

#[sqlx::test]
async fn a_contributor_who_starts_a_job_on_a_maintainers_tag_gets_no_protected_variable(
    pool: PgPool,
) {
    let w = World::start(pool).await;
    git(&["tag", "v1.0"], &w.work).await;
    let id = w.push("refs/tags/v1.0").await;
    let jobs = w.run_jobs().await;
    assert_eq!(
        jobs[0]["ciVariables"]["TOKEN"], "s3cret",
        "the admin pushed it"
    );

    let pipeline = w.pipeline(&id).await;
    assert_eq!(w.play(&w.bob, &pipeline, "release").await.status(), 200);
    let jobs = w.run_jobs().await;
    assert_eq!(names(&jobs), ["release", "announce"]);
    assert!(jobs[0]["ciVariables"].get("TOKEN").is_none());
    assert_eq!(jobs[0]["ciVariables"]["REGION"], "eu");
}

#[sqlx::test]
async fn a_pipeline_started_by_hand_runs_on_a_branch_or_a_tag_with_its_variables(pool: PgPool) {
    let w = World::start(pool).await;
    w.push("HEAD:refs/heads/feature").await;
    w.run_jobs().await;

    let started = w
        .run_pipeline(
            &w.bob,
            json!({ "branch": "feature", "variables": { "GREETING": "hi", "REGION": "us" } }),
        )
        .await;
    assert_eq!(started.status(), 201);
    let started: Value = started.json().await.unwrap();
    assert_eq!(started["source"], "web");
    assert_eq!(started["branch"], "feature");
    assert_eq!(started["triggeredBy"]["username"], "bob");
    let id = started["id"].as_str().unwrap();
    assert_eq!(
        w.pipeline(id).await["variables"],
        json!({ "GREETING": "hi", "REGION": "us" })
    );

    let jobs = w.run_jobs().await;
    assert_eq!(names(&jobs), ["compile", "summary"]);
    let variables = &jobs[0]["ciVariables"];
    assert_eq!(variables["GREETING"], "hi");
    assert_eq!(
        variables["REGION"], "us",
        "it wins over an unprotected variable"
    );
    assert_eq!(variables["CI_PIPELINE_SOURCE"], "web");
    assert!(variables.get("TOKEN").is_none());

    git(&["tag", "v2.0"], &w.work).await;
    w.push("refs/tags/v2.0").await;
    w.run_jobs().await;
    let on_tag = w.run_pipeline(&w.bob, json!({ "tag": "v2.0" })).await;
    assert_eq!(on_tag.status(), 201);
    let on_tag: Value = on_tag.json().await.unwrap();
    assert_eq!(on_tag["tag"], "v2.0");
    let jobs = w.run_jobs().await;
    assert_eq!(jobs[0]["ciVariables"]["CI_COMMIT_TAG"], "v2.0");
    assert!(
        jobs[0]["ciVariables"].get("TOKEN").is_none(),
        "bob is no Maintainer"
    );
}

#[sqlx::test]
async fn what_a_pipeline_started_by_hand_may_not_do(pool: PgPool) {
    let w = World::start(pool).await;
    w.push("HEAD:refs/heads/main").await;
    w.push("HEAD:refs/heads/feature").await;
    w.run_jobs().await;

    for (body, status, message) in [
        (
            json!({ "branch": "feature", "variables": { "TOKEN": "mine" } }),
            400,
            "protected or masked variable",
        ),
        (
            json!({ "branch": "feature", "variables": { "CI_COMMIT_SHA": "x" } }),
            400,
            "set by FerrisGit",
        ),
        (
            json!({ "branch": "feature", "variables": { "1X": "x" } }),
            400,
            "letters, digits and _",
        ),
        (
            json!({ "branch": "feature", "tag": "v1" }),
            400,
            "one of a branch, a tag or a ref",
        ),
        (json!({}), 400, "one of a branch, a tag or a ref"),
        (json!({ "branch": "nowhere" }), 404, "branch 'nowhere'"),
        (json!({ "tag": "v9" }), 404, "tag 'v9'"),
        (
            json!({ "branch": "main" }),
            403,
            "only a Maintainer can start its pipelines",
        ),
    ] {
        assert_refused(w.run_pipeline(&w.bob, body.clone()).await, status, message).await;
    }
    assert_eq!(
        w.run_pipeline(&w.admin, json!({ "branch": "main" }))
            .await
            .status(),
        201
    );

    create_user(&w.client, w.addr, &w.admin, "rita").await;
    let route = format!("/repositories/{}/collaborators", w.repo_id);
    let added = post(
        &w.client,
        w.addr,
        &w.admin,
        &route,
        &json!({ "username": "rita", "role": "reader" }),
    )
    .await;
    assert!(added.status().is_success());
    let rita = login(&w.client, w.addr, "rita", USER_PASSWORD).await;
    // A Reader is told nothing more than about a repository they can't write to.
    assert_refused(
        w.run_pipeline(&rita, json!({ "branch": "feature" })).await,
        404,
        "repository",
    )
    .await;
}

#[sqlx::test]
async fn canceling_a_pipeline_cancels_its_manual_jobs_too(pool: PgPool) {
    let w = World::start(pool).await;
    let id = w.push("HEAD:refs/heads/feature").await;
    let canceled = post_empty(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/pipelines/{id}/cancel"),
    )
    .await;
    assert_eq!(canceled.status(), 204);
    let pipeline = w.pipeline(&id).await;
    assert_eq!(pipeline["status"], "canceled");
    assert_eq!(job(&pipeline, "release")["status"], "canceled");
    assert_refused(
        w.play(&w.admin, &pipeline, "release").await,
        409,
        "isn't waiting to be started",
    )
    .await;
}

#[sqlx::test]
async fn a_manual_job_waits_again_in_a_pipeline_run_again_unless_it_is_the_failed_one(
    pool: PgPool,
) {
    let w = World::start(pool).await;
    let id = w.push("HEAD:refs/heads/feature").await;
    w.run_jobs().await;
    let first = w.pipeline(&id).await;
    assert_eq!(w.play(&w.bob, &first, "release").await.status(), 200);
    assert_eq!(names(&w.run_jobs_failing(&["release"]).await), ["release"]);
    let failed = w.pipeline(&id).await;
    assert_eq!(failed["status"], "failed");
    assert_eq!(job(&failed, "announce")["status"], "skipped");

    let whole = post_empty(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/pipelines/{id}/rerun"),
    )
    .await;
    assert_eq!(whole.status(), 201);
    let whole: Value = whole.json().await.unwrap();
    let whole_id = whole["id"].as_str().unwrap();
    assert_eq!(names(&w.run_jobs().await), ["compile", "summary"]);
    let again = w.pipeline(whole_id).await;
    assert_eq!(again["status"], "success");
    assert_eq!(job(&again, "release")["status"], "manual");
    assert_eq!(job(&again, "release")["startedBy"], Value::Null);

    let release_id = job(&failed, "release")["id"].as_str().unwrap();
    let only = post_empty(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/pipelines/{id}/jobs/{release_id}/rerun"),
    )
    .await;
    assert_eq!(only.status(), 201);
    let only: Value = only.json().await.unwrap();
    assert_eq!(names(&w.run_jobs().await), ["release", "announce"]);
    let fixed = w.pipeline(only["id"].as_str().unwrap()).await;
    assert_eq!(fixed["status"], "success");
    assert_eq!(job(&fixed, "release")["startedBy"]["username"], "admin");
}

#[sqlx::test]
async fn the_dashboard_gives_maintainers_the_manual_jobs_of_the_last_pipeline(pool: PgPool) {
    let world = World::start(pool).await;
    let waiting = async |who: &str| {
        get_json(&world.client, world.addr, who, "/dashboard").await["waitingJobs"].clone()
    };
    world.push("HEAD:work").await;
    assert_eq!(
        waiting(&world.admin).await,
        json!([]),
        "the pipeline has not succeeded yet"
    );
    world.run_jobs().await;

    commit_file(&world.work, "README.md", "hello", "readme").await;
    let last = world.push("HEAD:work").await;
    world.run_jobs().await;

    let jobs = waiting(&world.admin).await;
    assert_eq!(jobs.as_array().unwrap().len(), 1, "{jobs}");
    assert_eq!(jobs[0]["name"], "release");
    assert_eq!(jobs[0]["pipelineId"], last.as_str());
    assert_eq!(jobs[0]["refName"], "work");
    assert_eq!(jobs[0]["repository"]["path"], json!(["admin", "hello"]));
    assert_eq!(waiting(&world.bob).await, json!([]), "bob is a Contributor");

    let pipeline = world.pipeline(&last).await;
    let played = world.play(&world.admin, &pipeline, "release").await;
    assert!(played.status().is_success());
    assert_eq!(waiting(&world.admin).await, json!([]));
}
