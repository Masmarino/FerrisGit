//! Pipelines that start on a schedule, with a runner that takes their jobs. The scheduler's pass is called directly,
//! at a chosen time, instead of waiting for the background task.

mod common;

use chrono::Utc;
use common::USER_PASSWORD;
use common::git::{commit_file, git};
use common::http::{
    create_user, delete, get, get_json, login, mint_api_token, post, post_empty, post_json, put,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::net::SocketAddr;
use std::path::PathBuf;

/// `nightly` only runs in scheduled pipelines; `unit` runs in every pipeline.
const PIPELINE_FILE: &str = r#"stages: [test]
jobs:
  unit: { stage: test, image: alpine, script: ["test"] }
  nightly: { stage: test, image: alpine, script: ["slow"], rules: { schedules: true } }
"#;

struct World {
    addr: SocketAddr,
    client: reqwest::Client,
    admin: String,
    /// A Maintainer.
    carol: String,
    /// A Contributor.
    bob: String,
    repo_id: String,
    runner: String,
    work: PathBuf,
    _parent: tempfile::TempDir,
    app: common::App,
}

impl World {
    /// `main` and `feature` are pushed and their pipelines ran. `main` is protected, and `TOKEN` is a protected variable.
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
        create_user(&client, addr, &admin, "carol").await;
        let bob = login(&client, addr, "bob", USER_PASSWORD).await;
        let carol = login(&client, addr, "carol", USER_PASSWORD).await;
        for (path, body) in [
            (
                "collaborators",
                json!({ "username": "bob", "role": "contributor" }),
            ),
            (
                "collaborators",
                json!({ "username": "carol", "role": "maintainer" }),
            ),
            ("protected-branches", json!({ "pattern": "main" })),
            ("ci-variables", json!({ "key": "TOKEN", "value": "s3cret" })),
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
        git(
            &["push", "-q", "origin", "HEAD:main", "HEAD:feature"],
            &work,
        )
        .await;
        let world = Self {
            addr,
            client,
            admin,
            carol,
            bob,
            runner: runner["token"].as_str().unwrap().to_string(),
            repo_id,
            work,
            _parent: parent,
            app,
        };
        assert_eq!(names(&world.run_jobs().await), ["unit", "unit"]);
        world
    }

    fn route(&self, rest: &str) -> String {
        format!("/repositories/{}/{rest}", self.repo_id)
    }

    async fn create(&self, who: &str, body: Value) -> reqwest::Response {
        post(
            &self.client,
            self.addr,
            who,
            &self.route("pipeline-schedules"),
            &body,
        )
        .await
    }

    async fn schedules(&self) -> Vec<Value> {
        let list = get_json(
            &self.client,
            self.addr,
            &self.admin,
            &self.route("pipeline-schedules"),
        )
        .await;
        list.as_array().unwrap().clone()
    }

    /// Makes every schedule due, as if the server had been stopped for days, and runs the scheduler's pass.
    async fn run_due(&self) -> usize {
        sqlx::query(
            "UPDATE pipeline_schedules SET next_run_at = now() - interval '3 days' WHERE active",
        )
        .execute(&self.app.pool)
        .await
        .unwrap();
        self.app
            .state
            .pipeline_schedules_use_case()
            .run_due(Utc::now())
            .await
            .unwrap()
    }

    async fn pipelines(&self) -> Vec<Value> {
        let list = get_json(
            &self.client,
            self.addr,
            &self.admin,
            &self.route("pipelines"),
        )
        .await;
        list.as_array().unwrap().clone()
    }

    /// Runs what is waiting, every job succeeding. Returns the claimed jobs, in order.
    async fn run_jobs(&self) -> Vec<Value> {
        let mut claimed = vec![];
        loop {
            let response =
                post_empty(&self.client, self.addr, &self.runner, "/runner/jobs/claim").await;
            if response.status() != 200 {
                return claimed;
            }
            let job: Value = response.json().await.unwrap();
            let route = format!("/runner/jobs/{}/result", job["id"].as_str().unwrap());
            let reported = post(
                &self.client,
                self.addr,
                &self.runner,
                &route,
                &json!({ "status": "success" }),
            )
            .await;
            assert!(reported.status().is_success());
            claimed.push(job);
        }
    }
}

fn nightly(branch: &str) -> Value {
    json!({
        "description": "Nightly",
        "cron": "30 2 * * *",
        "timezone": "Europe/Paris",
        "branch": branch,
        "variables": { "SUITE": "full" },
    })
}

fn names(jobs: &[Value]) -> Vec<&str> {
    jobs.iter()
        .map(|job| job["name"].as_str().unwrap())
        .collect()
}

/// An error whose message says `part`.
async fn assert_refused(response: reqwest::Response, status: u16, part: &str) {
    assert_eq!(response.status().as_u16(), status, "{part}");
    let body: Value = response.json().await.unwrap();
    let message = body["error"].as_str().unwrap();
    assert!(message.contains(part), "{message:?} should say {part:?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_schedule_starts_its_pipeline_once_when_its_time_comes(pool: PgPool) {
    let w = World::start(pool).await;

    let response = w.create(&w.admin, nightly("main")).await;
    assert_eq!(response.status(), 201);
    let schedule: Value = response.json().await.unwrap();
    assert_eq!(schedule["owner"]["username"], "admin");
    assert_eq!(schedule["cron"], "30 2 * * *");
    assert!(schedule["active"].as_bool().unwrap());
    assert!(schedule["nextRunAt"].is_string());
    assert!(schedule["lastRunAt"].is_null());
    let schedule_id = schedule["id"].as_str().unwrap();

    let not_yet = w
        .app
        .state
        .pipeline_schedules_use_case()
        .run_due(Utc::now())
        .await
        .unwrap();
    assert_eq!(not_yet, 0, "its time hasn't come");

    assert_eq!(
        w.run_due().await,
        1,
        "missed runs start one pipeline, not one each"
    );
    let pipelines = w.pipelines().await;
    assert_eq!(pipelines.len(), 3);
    let scheduled = &pipelines[0];
    assert_eq!(scheduled["source"], "schedule");
    assert_eq!(scheduled["branch"], "main");
    assert_eq!(scheduled["schedule"]["id"], schedule_id);
    assert_eq!(scheduled["schedule"]["description"], "Nightly");
    assert_eq!(scheduled["triggeredBy"]["username"], "admin");
    assert!(pipelines[1]["schedule"].is_null());

    let jobs = w.run_jobs().await;
    assert_eq!(names(&jobs), ["nightly", "unit"]);
    let variables = &jobs[0]["ciVariables"];
    assert_eq!(variables["CI_PIPELINE_SOURCE"], "schedule");
    assert_eq!(variables["SUITE"], "full");
    assert_eq!(
        variables["TOKEN"], "s3cret",
        "main is protected, and its owner a Maintainer"
    );

    let after = &w.schedules().await[0];
    assert!(after["lastRunAt"].is_string());
    assert!(after["lastError"].is_null());
    assert_eq!(after["lastPipeline"]["id"], scheduled["id"]);
    assert_eq!(after["lastPipeline"]["status"], "success");
    assert_ne!(after["nextRunAt"], Value::Null);
    let detail = get_json(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/pipelines/{}", scheduled["id"].as_str().unwrap()),
    )
    .await;
    assert_eq!(detail["variables"]["SUITE"], "full");

    // Deleting the schedule leaves its pipelines, which no longer name it.
    let response = delete(
        &w.client,
        w.addr,
        &w.admin,
        &w.route(&format!("pipeline-schedules/{schedule_id}")),
    )
    .await;
    assert_eq!(response.status(), 204);
    let pipelines = w.pipelines().await;
    assert_eq!(pipelines[0]["source"], "schedule");
    assert!(pipelines[0]["schedule"].is_null());
    assert_eq!(w.run_due().await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_paused_schedule_starts_nothing_until_it_is_turned_back_on(pool: PgPool) {
    let w = World::start(pool).await;
    let schedule: Value = w
        .create(&w.admin, nightly("feature"))
        .await
        .json()
        .await
        .unwrap();
    let route = w.route(&format!(
        "pipeline-schedules/{}",
        schedule["id"].as_str().unwrap()
    ));

    let mut body = nightly("feature");
    body["active"] = json!(false);
    let paused = put(&w.client, w.addr, &w.admin, &route, &body).await;
    assert_eq!(paused.status(), 200);
    let paused: Value = paused.json().await.unwrap();
    assert!(!paused["active"].as_bool().unwrap());
    assert!(paused["nextRunAt"].is_null());
    assert_eq!(w.run_due().await, 0);

    let resumed: Value = put(&w.client, w.addr, &w.admin, &route, &nightly("feature"))
        .await
        .json()
        .await
        .unwrap();
    assert!(resumed["nextRunAt"].is_string());
    assert_eq!(w.run_due().await, 1);
    assert_eq!(names(&w.run_jobs().await), ["nightly", "unit"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_schedule_says_why_it_started_nothing_until_someone_takes_it_over(pool: PgPool) {
    let w = World::start(pool).await;
    let response = w.create(&w.carol, nightly("main")).await;
    assert_eq!(response.status(), 201);
    let schedule: Value = response.json().await.unwrap();
    assert_eq!(schedule["owner"]["username"], "carol");
    let route = w.route(&format!(
        "pipeline-schedules/{}",
        schedule["id"].as_str().unwrap()
    ));

    // Carol is a Contributor now: she may no longer start the pipelines of protected `main`.
    let response = common::http::patch(
        &w.client,
        w.addr,
        &w.admin,
        &w.route("collaborators/carol"),
        &json!({ "role": "contributor" }),
    )
    .await;
    assert!(response.status().is_success());
    assert_eq!(w.run_due().await, 0);
    let after = &w.schedules().await[0];
    assert_eq!(
        after["lastError"],
        "branch 'main' is protected: only a Maintainer can start its pipelines"
    );
    assert!(after["lastPipeline"].is_null());
    assert!(
        after["nextRunAt"].is_string(),
        "it keeps its time, for when it's fixed"
    );

    // Out of the repository: she can't start anything there.
    let response = delete(&w.client, w.addr, &w.admin, &w.route("collaborators/carol")).await;
    assert!(response.status().is_success());
    w.run_due().await;
    assert!(
        w.schedules().await[0]["lastError"]
            .as_str()
            .unwrap()
            .starts_with("its owner can no longer start pipelines in this repository")
    );

    // A Maintainer saves it: it runs with their rights from now on.
    let taken: Value = put(&w.client, w.addr, &w.admin, &route, &nightly("main"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(taken["owner"]["username"], "admin");
    assert_eq!(w.run_due().await, 1);
    let after = &w.schedules().await[0];
    assert!(after["lastError"].is_null());
    assert!(after["lastPipeline"].is_object());

    // The branch goes away.
    let feature: Value = w
        .create(&w.admin, nightly("feature"))
        .await
        .json()
        .await
        .unwrap();
    git(&["push", "-q", "origin", "--delete", "feature"], &w.work).await;
    w.run_due().await;
    let gone = w
        .schedules()
        .await
        .into_iter()
        .find(|s| s["id"] == feature["id"])
        .unwrap();
    assert_eq!(gone["lastError"], "branch 'feature' no longer exists");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_schedule_runs_at_once_for_a_maintainer_without_moving_its_time(pool: PgPool) {
    let w = World::start(pool).await;
    let schedule: Value = w
        .create(&w.admin, nightly("main"))
        .await
        .json()
        .await
        .unwrap();
    let id = schedule["id"].as_str().unwrap();
    let run = w.route(&format!("pipeline-schedules/{id}/run"));

    let response = post_empty(&w.client, w.addr, &w.carol, &run).await;
    assert_eq!(response.status(), 201);
    let pipeline: Value = response.json().await.unwrap();
    assert_eq!(pipeline["source"], "schedule");
    assert_eq!(pipeline["schedule"]["id"], id);
    assert_eq!(pipeline["triggeredBy"]["username"], "carol");
    let after = &w.schedules().await[0];
    assert_eq!(after["nextRunAt"], schedule["nextRunAt"]);
    assert_eq!(after["lastPipeline"]["id"], pipeline["id"]);
    assert_eq!(names(&w.run_jobs().await), ["nightly", "unit"]);

    let response = post_empty(&w.client, w.addr, &w.bob, &run).await;
    assert_refused(response, 404, "repository").await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn schedules_are_for_maintainers_and_refuse_what_cant_run(pool: PgPool) {
    let w = World::start(pool).await;

    let response = get(&w.client, w.addr, &w.bob, &w.route("pipeline-schedules")).await;
    assert_refused(response, 404, "repository").await;
    assert_refused(
        w.create(&w.bob, nightly("feature")).await,
        404,
        "repository",
    )
    .await;

    let with = |key: &str, value: Value| {
        let mut body = nightly("feature");
        body[key] = value;
        body
    };
    for (body, status, part) in [
        (with("cron", json!("30 2 * *")), 400, "5 fields"),
        (
            with("cron", json!("* * * * *")),
            400,
            "at most once every 5 minutes",
        ),
        (with("cron", json!("0 0 31 2 *")), 400, "never matches"),
        (
            with("timezone", json!("Mars/Olympus")),
            400,
            "unknown time zone",
        ),
        (with("description", json!("  ")), 400, "needs a description"),
        (with("branch", json!("nope")), 404, "branch 'nope'"),
        (
            with("variables", json!({ "TOKEN": "x" })),
            400,
            "protected or masked",
        ),
        (
            with("variables", json!({ "CI_DEBUG": "1" })),
            400,
            "set by FerrisGit",
        ),
        (
            with("variables", json!({ "1BAD": "1" })),
            400,
            "variable name",
        ),
    ] {
        assert_refused(w.create(&w.admin, body).await, status, part).await;
    }
    assert_eq!(
        w.create(&w.admin, with("unknown", json!(1))).await.status(),
        422
    );
    assert!(w.schedules().await.is_empty());

    let missing = w.route(&format!("pipeline-schedules/{}", uuid::Uuid::new_v4()));
    let response = put(&w.client, w.addr, &w.admin, &missing, &nightly("main")).await;
    assert_refused(response, 404, "schedule").await;

    // The schedule of another repository isn't reachable through this one.
    let other: Value = post_json(
        &w.client,
        w.addr,
        &w.carol,
        "/repositories",
        &json!({ "name": "other", "visibility": "private" }),
    )
    .await;
    let response = delete(
        &w.client,
        w.addr,
        &w.carol,
        &format!(
            "/repositories/{}/pipeline-schedules/{}",
            other["id"].as_str().unwrap(),
            {
                let schedule: Value = w
                    .create(&w.admin, nightly("main"))
                    .await
                    .json()
                    .await
                    .unwrap();
                schedule["id"].as_str().unwrap().to_string()
            }
        ),
    )
    .await;
    assert_refused(response, 404, "schedule").await;
    assert_eq!(w.schedules().await.len(), 1);
}
