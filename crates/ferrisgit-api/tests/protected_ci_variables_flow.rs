//! Who receives a protected CI variable, and what a job knows about what it runs for, through real pushes and a runner
//! that claims the jobs. Both engines ask the same place for a job's variables; `kubernetes_jobs_flow` checks the other.

mod common;

use common::git::{commit_file, git};
use common::http::{
    create_user, delete, get_json, login, mint_api_token, patch, post, post_empty, post_json,
    post_ok,
};
use common::{USER_PASSWORD, assert_error};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::net::SocketAddr;
use std::path::PathBuf;

const PIPELINE_FILE: &str =
    "stages: [test]\njobs:\n  unit:\n    stage: test\n    image: alpine\n    script: [\"true\"]\n";

struct World {
    addr: SocketAddr,
    client: reqwest::Client,
    admin: String,
    repo_id: String,
    runner: String,
    /// A clone each for the owner and for `bob`, a Contributor.
    owner_work: PathBuf,
    bob_work: PathBuf,
    bob: String,
    _parent: tempfile::TempDir,
    _app: common::App,
}

impl World {
    /// `main` is protected and holds the pipeline file. `DEPLOY_TOKEN` is protected, `TEST_URL` is for every branch.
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
        let added = post(
            &client,
            addr,
            &admin,
            &route("collaborators"),
            &json!({ "username": "bob", "role": "contributor" }),
        )
        .await;
        assert!(added.status().is_success());
        let rule = json!({ "pattern": "main" });
        let protected = post(&client, addr, &admin, &route("protected-branches"), &rule).await;
        assert!(protected.status().is_success());
        for variable in [
            json!({ "key": "DEPLOY_TOKEN", "value": "s3cret-value" }),
            json!({ "key": "TEST_URL", "value": "http://test", "masked": false, "protected": false }),
            json!({ "key": "CI_COMMIT_SHA", "value": "forged", "masked": false, "protected": false }),
        ] {
            post_ok(&client, addr, &admin, &route("ci-variables"), &variable).await;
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
        let owner_token = mint_api_token(&client, addr, &admin, "dev").await;
        let bob_token = mint_api_token(&client, addr, &bob, "dev").await;
        for (user, token) in [("admin", owner_token), ("bob", bob_token)] {
            let url = format!("http://{user}:{token}@{addr}/admin/hello.git");
            git(&["clone", "-q", &url, user], parent.path()).await;
        }
        let owner_work = parent.path().join("admin");
        commit_file(&owner_work, ".ferrisgit-ci.yml", PIPELINE_FILE, "ci").await;
        git(&["push", "-q", "origin", "HEAD:main"], &owner_work).await;
        let bob_work = parent.path().join("bob");
        git(&["fetch", "-q"], &bob_work).await;
        git(&["checkout", "-q", "-B", "work", "origin/main"], &bob_work).await;

        Self {
            addr,
            client,
            admin,
            runner: runner["token"].as_str().unwrap().to_string(),
            repo_id,
            owner_work,
            bob_work,
            bob,
            _parent: parent,
            _app: app,
        }
    }

    fn route(&self, rest: &str) -> String {
        format!("/repositories/{}/{rest}", self.repo_id)
    }

    /// The next job, as the runner gets it. There is one per pipeline, so it's the job of the oldest unclaimed one.
    async fn claim(&self) -> Value {
        let response =
            post_empty(&self.client, self.addr, &self.runner, "/runner/jobs/claim").await;
        assert_eq!(response.status(), 200, "a job is waiting");
        response.json().await.unwrap()
    }

    async fn pipeline_of(&self, job: &Value) -> Value {
        let id = job["ciVariables"]["CI_PIPELINE_ID"].as_str().unwrap();
        get_json(
            &self.client,
            self.addr,
            &self.admin,
            &format!("/pipelines/{id}"),
        )
        .await
    }

    async fn bob_pushes(&self, file: &str, refspec: &str) {
        commit_file(&self.bob_work, file, "x", file).await;
        git(&["push", "-q", "origin", refspec], &self.bob_work).await;
    }
}

/// The values the runner masks, besides the job's own token, which it always masks.
fn masked_besides_the_job_token(job: &Value) -> Value {
    let token = &job["ciVariables"]["CI_JOB_TOKEN"];
    Value::Array(
        job["maskedValues"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|value| *value != token)
            .cloned()
            .collect(),
    )
}

fn gets_the_secret(job: &Value) -> bool {
    let given = job["ciVariables"]["DEPLOY_TOKEN"] == "s3cret-value";
    // Whatever tells the runner about it follows: the value to mask, and the variable that says why.
    assert_eq!(
        masked_besides_the_job_token(job) == json!(["s3cret-value"]),
        given,
        "{job:#}"
    );
    assert_eq!(
        job["ciVariables"]["CI_COMMIT_REF_PROTECTED"],
        given.to_string()
    );
    assert_eq!(given, job.to_string().contains("s3cret-value"));
    assert_eq!(
        job["ciVariables"]["TEST_URL"], "http://test",
        "for every branch"
    );
    given
}

#[sqlx::test]
async fn a_protected_variable_reaches_protected_branches_only(pool: PgPool) {
    let w = World::start(pool).await;

    let on_main = w.claim().await;
    assert!(gets_the_secret(&on_main));
    assert_eq!(on_main["ciVariables"]["CI_COMMIT_BRANCH"], "main");
    assert_eq!(w.pipeline_of(&on_main).await["branch"], "main");

    w.bob_pushes("a.txt", "HEAD:refs/heads/feature/steal").await;
    let on_feature = w.claim().await;
    assert!(!gets_the_secret(&on_feature));
    assert_eq!(
        on_feature["ciVariables"]["CI_COMMIT_BRANCH"],
        "feature/steal"
    );
    assert_eq!(
        on_feature["ciVariables"]["CI_COMMIT_SHA"], on_feature["commitSha"],
        "not the repository's variable"
    );
    let pipeline = w.pipeline_of(&on_feature).await;
    assert_eq!(pipeline["branch"], "feature/steal");
    assert_eq!(pipeline["tag"], Value::Null);

    // The merge request into `main` runs bob's own pipeline file, before anyone has looked at it.
    let mr: Value = post_json(
        &w.client,
        w.addr,
        &w.bob,
        &w.route("merge-requests"),
        &json!({ "sourceBranch": "feature/steal", "targetBranch": "main", "title": "Steal", "description": "" }),
    )
    .await;
    let on_mr = w.claim().await;
    assert!(!gets_the_secret(&on_mr));
    assert_eq!(
        on_mr["ciVariables"]["CI_PIPELINE_SOURCE"],
        "merge_request_event"
    );
    assert_eq!(on_mr["ciVariables"]["CI_MERGE_REQUEST_ID"], mr["id"]);
    assert_eq!(
        on_mr["ciVariables"]["CI_MERGE_REQUEST_TARGET_BRANCH_NAME"],
        "main"
    );
    assert_eq!(w.pipeline_of(&on_mr).await["branch"], Value::Null);
}

#[sqlx::test]
async fn a_tag_gets_protected_variables_when_a_maintainer_made_it(pool: PgPool) {
    let w = World::start(pool).await;
    assert!(gets_the_secret(&w.claim().await));

    w.bob_pushes("a.txt", "HEAD:refs/tags/v0-bob").await;
    let by_bob = w.claim().await;
    assert!(!gets_the_secret(&by_bob));
    assert_eq!(by_bob["ciVariables"]["CI_COMMIT_TAG"], "v0-bob");

    git(
        &["push", "-q", "origin", "HEAD:refs/tags/v1"],
        &w.owner_work,
    )
    .await;
    let by_owner = w.claim().await;
    assert!(gets_the_secret(&by_owner));
    assert_eq!(w.pipeline_of(&by_owner).await["tag"], "v1");
}

#[sqlx::test]
async fn the_protection_of_the_branch_is_the_one_of_when_the_job_starts(pool: PgPool) {
    let w = World::start(pool).await;
    let rules = get_json(&w.client, w.addr, &w.admin, &w.route("protected-branches")).await;
    let rule = rules[0]["id"].as_str().unwrap();

    let removed = delete(
        &w.client,
        w.addr,
        &w.admin,
        &w.route(&format!("protected-branches/{rule}")),
    )
    .await;
    assert!(removed.status().is_success());

    assert!(!gets_the_secret(&w.claim().await));
}

#[sqlx::test]
async fn a_maintainer_changes_the_protection_without_the_value(pool: PgPool) {
    let w = World::start(pool).await;
    w.claim().await;
    let variables = get_json(&w.client, w.addr, &w.admin, &w.route("ci-variables")).await;
    let token = variables
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["key"] == "DEPLOY_TOKEN")
        .unwrap();
    assert_eq!(token["protected"], true, "the default");
    let route = w.route(&format!("ci-variables/{}", token["id"].as_str().unwrap()));
    let open = json!({ "protected": false });

    assert_error(
        patch(&w.client, w.addr, &w.bob, &route, &open).await,
        404,
        "repository",
    )
    .await;
    let changed = patch(&w.client, w.addr, &w.admin, &route, &open).await;
    assert_eq!(changed.status(), 200);
    let changed: Value = changed.json().await.unwrap();
    assert_eq!(
        (&changed["protected"], &changed["masked"]),
        (&json!(false), &json!(true))
    );

    w.bob_pushes("a.txt", "HEAD:refs/heads/feature/x").await;
    let job = w.claim().await;
    assert_eq!(job["ciVariables"]["DEPLOY_TOKEN"], "s3cret-value");
    assert_eq!(masked_besides_the_job_token(&job), json!(["s3cret-value"]));
}

#[sqlx::test]
async fn protecting_a_branch_later_trusts_nothing_that_already_started_on_it(pool: PgPool) {
    let w = World::start(pool).await;
    assert!(gets_the_secret(&w.claim().await));
    w.bob_pushes("a.txt", "HEAD:refs/heads/release").await;
    let rule = json!({ "pattern": "release" });
    let route = w.route("protected-branches");
    assert!(
        post(&w.client, w.addr, &w.admin, &route, &rule)
            .await
            .status()
            .is_success()
    );

    let before = w.claim().await;
    assert_eq!(before["ciVariables"]["CI_COMMIT_BRANCH"], "release");
    assert_eq!(before["ciVariables"].get("DEPLOY_TOKEN"), None);
}

#[sqlx::test]
async fn a_runner_masks_each_line_of_a_value_and_gets_no_value_its_job_does_not(pool: PgPool) {
    let w = World::start(pool).await;
    w.claim().await;
    let key = "first-line-of-it\nsecond-line-of-it\nend";
    let variable = json!({ "key": "DEPLOY_TOKEN", "value": key });
    post_ok(
        &w.client,
        w.addr,
        &w.admin,
        &w.route("ci-variables"),
        &variable,
    )
    .await;
    git(
        &["push", "-q", "origin", "HEAD:refs/tags/v1"],
        &w.owner_work,
    )
    .await;

    let job = w.claim().await;
    assert_eq!(job["ciVariables"]["DEPLOY_TOKEN"], key);
    let masked = masked_besides_the_job_token(&job);
    let masked = masked.as_array().unwrap();
    for value in [key, "first-line-of-it", "second-line-of-it"] {
        assert!(masked.contains(&json!(value)), "{value}: {masked:?}");
    }
    assert!(
        !masked.contains(&json!("end")),
        "too short to hide everywhere"
    );
    assert!(
        !job.to_string().contains("s3cret-value"),
        "the former value"
    );
}
