//! Several pipeline files per repository: the main one, and workflows under `.ferrisgit/workflows/`, each started by
//! what its `on` lists, some by hand with inputs, and one calling another.

mod common;

use common::USER_PASSWORD;
use common::git::{commit_file, git};
use common::http::{
    create_user, get, get_json, login, mint_api_token, post, post_empty, post_json, put,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::net::SocketAddr;
use std::path::PathBuf;

const MAIN_FILE: &str = r#"stages: [build]
jobs:
  compile: { stage: build, image: alpine, script: ["make"] }
"#;

/// Runs on pushes and merge requests, and when the release calls it, which gives it `SUITE`.
const TESTS: &str = r#"name: Tests
on: [push, merge_request]
inputs:
  SUITE: { description: Which tests, default: quick }
stages: [test]
jobs:
  unit: { stage: test, image: alpine, script: ["make test"] }
  lint: { stage: test, image: alpine, script: ["make lint"] }
"#;

/// Only by hand: runs the tests first, and builds only if they pass.
const RELEASE: &str = r#"name: Release
on: [manual]
inputs:
  version: { description: The version to release, required: true }
  dry_run: { type: boolean, default: false }
  channel: { type: choice, options: [stable, beta], default: stable }
stages: [test, build, publish]
jobs:
  tests: { stage: test, workflow: tests, with: { SUITE: full }, secrets: [TOKEN] }
  build: { stage: build, image: alpine, script: ["make release"] }
  publish: { stage: publish, image: alpine, script: ["publish"] }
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
    /// The three files are committed, not pushed. `main` is protected, `TOKEN` is a protected variable and `REGION` a
    /// plain one.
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
        std::fs::create_dir_all(work.join(".ferrisgit/workflows")).unwrap();
        std::fs::write(work.join(".ferrisgit/workflows/tests.yml"), TESTS).unwrap();
        std::fs::write(work.join(".ferrisgit/workflows/release.yaml"), RELEASE).unwrap();
        std::fs::write(
            work.join(".ferrisgit/workflows/notes.txt"),
            "not a workflow",
        )
        .unwrap();
        commit_file(&work, ".ferrisgit-ci.yml", MAIN_FILE, "ci").await;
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

    fn route(&self, rest: &str) -> String {
        format!("/repositories/{}/{rest}", self.repo_id)
    }

    async fn push(&self, refspec: &str) {
        git(&["push", "-q", "origin", refspec], &self.work).await;
    }

    async fn pipelines(&self) -> Vec<Value> {
        let listed = get_json(
            &self.client,
            self.addr,
            &self.admin,
            &self.route("pipelines"),
        )
        .await;
        listed.as_array().unwrap().clone()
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

    async fn run(&self, who: &str, body: Value) -> reqwest::Response {
        post(
            &self.client,
            self.addr,
            who,
            &self.route("pipelines"),
            &body,
        )
        .await
    }

    /// Runs what is waiting, the jobs of `failing` ending as failed. Returns the claimed jobs, in order.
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
}

/// An error whose message says `part`.
async fn assert_refused(response: reqwest::Response, status: u16, part: &str) {
    assert_eq!(response.status().as_u16(), status, "{part}");
    let body: Value = response.json().await.unwrap();
    let message = body["error"].as_str().unwrap();
    assert!(message.contains(part), "{message:?} should say {part:?}");
}

fn names(jobs: &[Value]) -> Vec<&str> {
    jobs.iter()
        .map(|job| job["name"].as_str().unwrap())
        .collect()
}

fn job<'a>(jobs: &'a [Value], name: &str) -> &'a Value {
    jobs.iter().find(|job| job["name"] == name).unwrap()
}

#[sqlx::test]
async fn a_branch_lists_its_pipeline_file_and_its_workflows_with_their_inputs(pool: PgPool) {
    let w = World::start(pool).await;
    w.push("HEAD:refs/heads/main").await;

    let listed = get_json(&w.client, w.addr, &w.bob, &w.route("workflows")).await;

    assert_eq!(listed["ref"], "main", "the default branch");
    let workflows = listed["workflows"].as_array().unwrap();
    let keys: Vec<&Value> = workflows.iter().map(|w| &w["key"]).collect();
    assert_eq!(keys, [&Value::Null, &json!("release"), &json!("tests")]);
    let release = &workflows[1];
    assert_eq!(release["name"], "Release");
    assert_eq!(release["path"], ".ferrisgit/workflows/release.yaml");
    assert_eq!(release["on"], json!(["manual"]));
    assert_eq!(
        release["inputs"]["version"],
        json!({ "type": "string", "description": "The version to release", "required": true, "default": null, "options": [] })
    );
    assert_eq!(release["inputs"]["dry_run"]["default"], "false");
    assert_eq!(
        release["inputs"]["channel"]["options"],
        json!(["stable", "beta"])
    );
    assert_eq!(
        workflows[0]["on"],
        json!(["push", "tag", "merge_request", "schedule", "manual"]),
        "a file without `on` starts on everything, as before"
    );

    let missing = get(&w.client, w.addr, &w.bob, &w.route("workflows?ref=nowhere")).await;
    assert_refused(missing, 404, "nowhere").await;
}

#[sqlx::test]
async fn a_push_starts_the_files_that_run_on_a_push_each_in_its_own_pipeline(pool: PgPool) {
    let w = World::start(pool).await;
    w.push("HEAD:refs/heads/main").await;

    let pipelines = w.pipelines().await;
    let mut workflows: Vec<Value> = pipelines.iter().map(|p| p["workflow"].clone()).collect();
    workflows.sort_by_key(|w| w.to_string());
    assert_eq!(
        workflows,
        [Value::Null, json!({ "key": "tests", "name": "Tests" })],
        "the release only runs by hand"
    );
    let mut claimed = names(&w.run_jobs_failing(&[]).await)
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
    claimed.sort();
    assert_eq!(claimed, ["compile", "lint", "unit"]);
}

#[sqlx::test]
async fn the_release_runs_when_a_maintainer_starts_it_and_stops_before_building_if_tests_fail(
    pool: PgPool,
) {
    let w = World::start(pool).await;
    w.push("HEAD:refs/heads/main").await;
    w.run_jobs_failing(&[]).await;
    let release =
        |variables: Value| json!({ "ref": "main", "workflow": "release", "variables": variables });

    assert_refused(
        w.run(&w.bob, release(json!({ "version": "1.4.0" }))).await,
        403,
        "protected",
    )
    .await;
    assert_refused(
        w.run(&w.admin, release(json!({}))).await,
        400,
        "input 'version' is required",
    )
    .await;
    assert_refused(
        w.run(
            &w.admin,
            release(json!({ "version": "1.4.0", "dry_run": "maybe" })),
        )
        .await,
        400,
        "true or false",
    )
    .await;
    assert_refused(
        w.run(
            &w.admin,
            release(json!({ "version": "1.4.0", "channel": "nightly" })),
        )
        .await,
        400,
        "one of stable, beta",
    )
    .await;
    assert_refused(
        w.run(
            &w.admin,
            release(json!({ "version": "1.4.0", "GREETING": "hi" })),
        )
        .await,
        400,
        "not an input",
    )
    .await;

    let started = w
        .run(&w.admin, release(json!({ "version": "1.4.0" })))
        .await;
    assert_eq!(started.status(), 201);
    let started: Value = started.json().await.unwrap();
    assert_eq!(
        started["workflow"],
        json!({ "key": "release", "name": "Release" })
    );
    assert_eq!(started["branch"], "main");
    let id = started["id"].as_str().unwrap();
    let detail = w.pipeline(id).await;
    assert_eq!(
        detail["variables"],
        json!({ "version": "1.4.0", "dry_run": "false", "channel": "stable" }),
        "the defaults are filled in"
    );
    let planned = detail["jobs"].as_array().unwrap();
    assert_eq!(
        names(planned),
        ["tests/lint", "tests/unit", "build", "publish"],
        "the called workflow's jobs come in the call's place"
    );

    let claimed = w.run_jobs_failing(&["tests/unit"]).await;
    assert_eq!(
        names(&claimed),
        ["tests/lint", "tests/unit"],
        "nothing is built once the tests fail"
    );
    let unit = &job(&claimed, "tests/unit")["ciVariables"];
    assert_eq!(
        job(&claimed, "tests/unit")["variables"]["SUITE"],
        "full",
        "the call's input, among the job's own variables"
    );
    assert_eq!(unit["TOKEN"], "s3cret", "the secret the call names");
    assert!(
        unit.get("REGION").is_none(),
        "nor a variable it doesn't name"
    );
    assert!(unit.get("version").is_none(), "nor the release's inputs");
    assert_eq!(unit["CI_PIPELINE_SOURCE"], "web");
    let detail = w.pipeline(id).await;
    assert_eq!(detail["status"], "failed");

    let again = w
        .run(
            &w.admin,
            release(json!({ "version": "1.4.0", "dry_run": "true" })),
        )
        .await;
    assert_eq!(again.status(), 201);
    let claimed = w.run_jobs_failing(&[]).await;
    assert_eq!(
        names(&claimed),
        ["tests/lint", "tests/unit", "build", "publish"]
    );
    let build = &job(&claimed, "build")["ciVariables"];
    assert_eq!(build["version"], "1.4.0");
    assert_eq!(build["dry_run"], "true");
    assert_eq!(
        build["TOKEN"], "s3cret",
        "a Maintainer on a protected branch"
    );
    assert_eq!(build["REGION"], "eu");
}

#[sqlx::test]
async fn a_workflow_starts_only_as_its_on_says(pool: PgPool) {
    let w = World::start(pool).await;
    w.push("HEAD:refs/heads/main").await;
    w.push("HEAD:refs/heads/feature").await;
    w.run_jobs_failing(&[]).await;

    assert_refused(
        w.run(&w.bob, json!({ "ref": "feature", "workflow": "tests" }))
            .await,
        400,
        "doesn't list manual",
    )
    .await;
    assert_refused(
        w.run(&w.bob, json!({ "ref": "feature", "workflow": "deploy" }))
            .await,
        404,
        "workflow 'deploy'",
    )
    .await;
    assert_refused(
        w.run(
            &w.bob,
            json!({ "ref": "feature", "workflow": "../secrets" }),
        )
        .await,
        404,
        "workflow",
    )
    .await;
    let main_file = w.run(&w.bob, json!({ "ref": "feature" })).await;
    assert_eq!(main_file.status(), 201, "the pipeline file, as before");
    let main_file: Value = main_file.json().await.unwrap();
    assert_eq!(main_file["workflow"], Value::Null);

    let schedule = post(
        &w.client,
        w.addr,
        &w.admin,
        &w.route("pipeline-schedules"),
        &json!({
            "description": "Nightly release",
            "cron": "0 1 * * *",
            "branch": "main",
            "workflow": "release",
            "variables": { "version": "nightly" },
        }),
    )
    .await;
    assert_refused(schedule, 400, "doesn't list schedule").await;
}

#[sqlx::test]
async fn a_workflow_that_calls_one_that_calls_another_gives_a_failed_pipeline_saying_why(
    pool: PgPool,
) {
    let w = World::start(pool).await;
    commit_file(
        &w.work,
        ".ferrisgit/workflows/nested.yml",
        "on: [push]\nstages: [test]\njobs:\n  all: { stage: test, workflow: release, with: { version: '1' } }\n",
        "nested",
    )
    .await;
    w.push("HEAD:refs/heads/main").await;

    let pipelines = w.pipelines().await;
    let nested = pipelines
        .iter()
        .find(|p| p["workflow"]["key"] == "nested")
        .unwrap();
    assert_eq!(nested["status"], "failed");
    let error = nested["error"].as_str().unwrap();
    assert!(
        error.contains("workflow 'release' calls another workflow"),
        "{error}"
    );
}

#[sqlx::test]
async fn a_workflow_started_by_a_push_gets_the_defaults_of_its_inputs(pool: PgPool) {
    let w = World::start(pool).await;
    w.push("HEAD:refs/heads/main").await;

    let claimed = w.run_jobs_failing(&[]).await;

    assert_eq!(job(&claimed, "unit")["ciVariables"]["SUITE"], "quick");
    assert!(
        job(&claimed, "compile")["ciVariables"]
            .get("SUITE")
            .is_none()
    );
}

#[sqlx::test]
async fn a_merge_request_runs_each_workflow_that_lists_it_and_is_judged_on_the_worst(pool: PgPool) {
    let w = World::start(pool).await;
    let settings = put(
        &w.client,
        w.addr,
        &w.admin,
        &w.route("settings"),
        &json!({ "pipelineMustSucceed": true }),
    )
    .await;
    assert_eq!(settings.status(), 200);
    w.push("HEAD:refs/heads/main").await;
    git(&["checkout", "-q", "-b", "feature"], &w.work).await;
    commit_file(&w.work, "feature.txt", "one\n", "feature").await;
    w.push("feature").await;
    w.run_jobs_failing(&[]).await;
    let mr: Value = post_json(
        &w.client,
        w.addr,
        &w.admin,
        &w.route("merge-requests"),
        &json!({ "sourceBranch": "feature", "targetBranch": "main", "title": "Feature", "description": "" }),
    )
    .await;
    let mr_id = mr["id"].as_str().unwrap();

    let of_mr: Vec<Value> = w
        .pipelines()
        .await
        .into_iter()
        .filter(|p| p["mergeRequestId"] == mr_id)
        .collect();
    let mut keys: Vec<String> = of_mr
        .iter()
        .map(|p| p["workflow"]["key"].to_string())
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        ["\"tests\"", "null"],
        "the release doesn't list merge requests"
    );
    w.run_jobs_failing(&["unit"]).await;

    let mergeability = get_json(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/merge-requests/{mr_id}/mergeability"),
    )
    .await;
    assert_eq!(mergeability["mergeable"], false);
    let pipeline_check = mergeability["conditions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "pipeline")
        .unwrap();
    assert_eq!(
        pipeline_check["status"], "failed",
        "the pipeline file's passed, the tests' failed"
    );
    let listed = get_json(&w.client, w.addr, &w.admin, &w.route("merge-requests")).await;
    let listed = listed
        .as_array()
        .or_else(|| listed["items"].as_array())
        .unwrap()
        .iter()
        .find(|m| m["id"] == mr_id)
        .unwrap()
        .clone();
    assert_eq!(listed["pipeline"]["status"], "failed");
}
