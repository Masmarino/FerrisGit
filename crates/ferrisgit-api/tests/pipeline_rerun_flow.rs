//! Running a finished pipeline again, whole or from one failed job, with a runner that takes the jobs of real pushes.

mod common;

use common::git::{commit_file, git};
use common::http::{
    create_user, get_json, login, mint_api_token, post, post_empty, post_json, post_ok,
};
use common::{USER_PASSWORD, assert_error};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::net::SocketAddr;
use std::path::PathBuf;

/// `unit` waits on `compile`, `lint` on nothing, and `ship` on both stages.
const PIPELINE_FILE: &str = r#"stages: [build, test, deploy]
jobs:
  compile: { stage: build, image: alpine, script: ["make"], variables: { MODE: fast } }
  lint: { stage: test, image: alpine, script: ["lint"], needs: [compile] }
  unit: { stage: test, image: alpine, script: ["test"], needs: [compile] }
  ship: { stage: deploy, image: alpine, script: ["ship"] }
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
    pool: PgPool,
    _parent: tempfile::TempDir,
    _app: common::App,
}

impl World {
    /// Nothing is pushed yet, and `main` is protected.
    async fn start(pool: PgPool) -> Self {
        let app = common::spawn_app(pool.clone()).await;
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
            pool,
            _parent: parent,
            _app: app,
        }
    }

    async fn push(&self, branch: &str) -> String {
        let refspec = format!("HEAD:refs/heads/{branch}");
        git(&["push", "-q", "origin", &refspec], &self.work).await;
        let route = format!("/repositories/{}/pipelines", self.repo_id);
        let pipelines = get_json(&self.client, self.addr, &self.admin, &route).await;
        pipelines[0]["id"].as_str().unwrap().to_string()
    }

    /// Runs what is waiting, the jobs of `failing` ending as failed. Returns the claimed jobs, in order.
    async fn run_jobs(&self, failing: &[&str]) -> Vec<Value> {
        let mut claimed = vec![];
        loop {
            let response =
                post_empty(&self.client, self.addr, &self.runner, "/runner/jobs/claim").await;
            if response.status() != 200 {
                return claimed;
            }
            let job: Value = response.json().await.unwrap();
            let route = format!("/runner/jobs/{}", job["id"].as_str().unwrap());
            let name = job["name"].as_str().unwrap();
            let log = json!({ "chunk": format!("log of {name}\n") });
            let logged = post(
                &self.client,
                self.addr,
                &self.runner,
                &format!("{route}/logs"),
                &log,
            )
            .await;
            assert!(logged.status().is_success());
            let status = if failing.contains(&name) {
                "failed"
            } else {
                "success"
            };
            let reported = post(
                &self.client,
                self.addr,
                &self.runner,
                &format!("{route}/result"),
                &json!({ "status": status }),
            )
            .await;
            assert!(reported.status().is_success());
            claimed.push(job);
        }
    }

    async fn pipeline(&self, id: &str) -> Value {
        let route = format!("/pipelines/{id}");
        get_json(&self.client, self.addr, &self.admin, &route).await
    }

    async fn rerun(&self, who: &str, route: &str) -> reqwest::Response {
        post_empty(&self.client, self.addr, who, &format!("/pipelines/{route}")).await
    }

    async fn started(&self, who: &str, route: &str) -> Value {
        let response = self.rerun(who, route).await;
        assert_eq!(response.status(), 201, "{route}");
        response.json().await.unwrap()
    }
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
async fn a_pipeline_runs_again_on_the_same_commit_and_the_first_one_stays(pool: PgPool) {
    let w = World::start(pool).await;
    let id = w.push("feature").await;
    assert_error(
        w.rerun(&w.bob, &format!("{id}/rerun")).await,
        400,
        "the pipeline has not finished",
    )
    .await;
    let first_jobs = w.run_jobs(&["unit"]).await;
    let first = w.pipeline(&id).await;
    assert_eq!(first["status"], "failed");

    let again = w.started(&w.bob, &format!("{id}/rerun")).await;

    assert_eq!(again["rerunOf"], id.as_str());
    assert_eq!(again["status"], "pending");
    assert_eq!(again["commitSha"], first["commitSha"]);
    assert_eq!(again["branch"], "feature");
    assert_eq!(again["triggeredBy"]["username"], "bob");
    let jobs = w.run_jobs(&[]).await;
    assert_eq!(names(&jobs), ["compile", "lint", "unit", "ship"]);
    for field in ["image", "script", "commitSha"] {
        assert_eq!(jobs[0][field], first_jobs[0][field], "{field}");
    }
    assert_eq!(jobs[0]["variables"], json!({ "MODE": "fast" }));
    let again = w.pipeline(again["id"].as_str().unwrap()).await;
    assert_eq!(again["status"], "success");
    assert_eq!(w.pipeline(&id).await, first, "a finished pipeline is final");
}

#[sqlx::test]
async fn a_failed_job_runs_again_with_what_waited_on_it(pool: PgPool) {
    let w = World::start(pool).await;
    let id = w.push("feature").await;
    w.run_jobs(&["unit"]).await;
    let first = w.pipeline(&id).await;
    assert_eq!(
        statuses(&first),
        [
            "compile success",
            "lint success",
            "unit failed",
            "ship skipped"
        ]
    );
    // What retention does to an old log. The copy has to say so, too.
    let compile: uuid::Uuid = job(&first, "compile")["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    sqlx::query("WITH purged AS (UPDATE jobs SET logs = '' WHERE id = $1 RETURNING id) INSERT INTO job_log_purges (job_id) SELECT id FROM purged")
        .bind(compile)
        .execute(&w.pool)
        .await
        .unwrap();
    let rerun_of = |name: &str| {
        format!(
            "{id}/jobs/{}/rerun",
            job(&first, name)["id"].as_str().unwrap()
        )
    };
    assert_error(
        w.rerun(&w.bob, &rerun_of("lint")).await,
        400,
        "only a failed job can be run again on its own",
    )
    .await;
    let unknown = format!("{id}/jobs/{}/rerun", uuid::Uuid::new_v4());
    assert_error(w.rerun(&w.bob, &unknown).await, 404, "job").await;

    let again = w.started(&w.bob, &rerun_of("unit")).await;
    let again_id = again["id"].as_str().unwrap();

    let waiting = w.pipeline(again_id).await;
    assert_eq!(
        statuses(&waiting),
        [
            "compile success",
            "lint success",
            "unit pending",
            "ship pending"
        ]
    );
    let lint = (job(&first, "lint"), job(&waiting, "lint"));
    assert_ne!(lint.0["id"], lint.1["id"]);
    for field in ["logs", "startedAt", "finishedAt"] {
        assert_eq!(lint.0[field], lint.1[field], "{field}");
    }
    assert_eq!(lint.1["logs"], "log of lint\n");
    assert!(job(&waiting, "compile")["logsPurgedAt"].is_string());

    assert_eq!(names(&w.run_jobs(&[]).await), ["unit", "ship"]);
    assert_eq!(w.pipeline(again_id).await["status"], "success");
}

#[sqlx::test]
async fn a_protected_branch_takes_a_maintainer_and_a_reader_runs_nothing(pool: PgPool) {
    let w = World::start(pool).await;
    let id = w.push("main").await;
    w.run_jobs(&[]).await;
    create_user(&w.client, w.addr, &w.admin, "rita").await;
    let rita = login(&w.client, w.addr, "rita", USER_PASSWORD).await;
    post_ok(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/repositories/{}/collaborators", w.repo_id),
        &json!({ "username": "rita", "role": "reader" }),
    )
    .await;

    let route = format!("{id}/rerun");
    assert_error(w.rerun(&rita, &route).await, 404, "repository").await;
    assert_error(
        w.rerun(&w.bob, &route).await,
        403,
        "branch 'main' is protected: only a Maintainer can run its pipelines again",
    )
    .await;
    assert!(w.run_jobs(&[]).await.is_empty(), "nothing was started");

    w.started(&w.admin, &route).await;
    let jobs = w.run_jobs(&[]).await;
    assert_eq!(jobs[0]["ciVariables"]["TOKEN"], "s3cret");
}

#[sqlx::test]
async fn a_pipeline_without_jobs_or_with_ci_turned_off_does_not_run_again(pool: PgPool) {
    let w = World::start(pool).await;
    let valid = w.push("feature").await;
    w.run_jobs(&[]).await;
    commit_file(&w.work, ".ferrisgit-ci.yml", "jobs: [", "broken").await;
    let invalid = w.push("broken").await;
    assert_ne!(valid, invalid);

    assert_error(
        w.rerun(&w.bob, &format!("{invalid}/rerun")).await,
        400,
        "the pipeline has no job to run again",
    )
    .await;

    let settings = common::http::put(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/repositories/{}/settings", w.repo_id),
        &json!({ "ciEnabled": false }),
    )
    .await;
    assert!(settings.status().is_success());
    assert_error(
        w.rerun(&w.bob, &format!("{valid}/rerun")).await,
        400,
        "CI is turned off for this repository",
    )
    .await;
}

#[sqlx::test]
async fn a_merge_request_pipeline_runs_again_for_its_current_commit_only(pool: PgPool) {
    let w = World::start(pool).await;
    w.push("main").await;
    commit_file(&w.work, "a.txt", "a", "a").await;
    w.push("feature").await;
    let mr: Value = post_json(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/repositories/{}/merge-requests", w.repo_id),
        &json!({ "sourceBranch": "feature", "targetBranch": "main", "title": "A", "description": "" }),
    )
    .await;
    let mr_route = format!("/merge-requests/{}", mr["id"].as_str().unwrap());
    let shown = async || get_json(&w.client, w.addr, &w.admin, &mr_route).await["pipeline"].clone();
    w.run_jobs(&["unit"]).await;
    let first = shown().await;
    assert_eq!(first["status"], "failed");
    let route = format!("{}/rerun", first["id"].as_str().unwrap());

    let again = w.started(&w.bob, &route).await;

    assert_eq!(again["mergeRequestId"], mr["id"]);
    assert_eq!(again["sourceSha"], first["sourceSha"]);
    assert_eq!(shown().await["id"], again["id"], "the one that counts now");
    assert_error(
        w.rerun(&w.bob, &route).await,
        409,
        "the merge request already has a pipeline running",
    )
    .await;
    w.run_jobs(&[]).await;
    assert_eq!(shown().await["status"], "success");

    commit_file(&w.work, "b.txt", "b", "b").await;
    w.push("feature").await;
    w.run_jobs(&[]).await;
    assert_error(
        w.rerun(&w.bob, &route).await,
        400,
        "the source branch has moved since this pipeline",
    )
    .await;
}
