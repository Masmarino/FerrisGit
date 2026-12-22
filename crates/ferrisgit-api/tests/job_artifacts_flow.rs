//! Job artifacts: a runner uploads the archive of what a job keeps, the pipeline page lists it, a Reader downloads it until
//! it expires, and the sweep deletes it then. Also the refusals: another runner, a finished job, a job without
//! `artifacts`, something that isn't gzip, an archive over the admin's limit.

mod common;

use common::USER_PASSWORD;
use common::assert_error;
use common::git::{commit_file, git};
use common::http::{
    create_user, get, get_json, login, mint_api_token, post, post_empty, post_json,
};
use ferrisgit_application::token_hash::hash_token;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;

const PIPELINE_FILE: &str = r#"stages: [build, test]
jobs:
  compile:
    stage: build
    image: alpine
    script: ["make"]
    artifacts:
      paths: [dist/, "reports/*.xml"]
      expire_in: 2 hours
  lint: { stage: test, image: alpine, script: ["lint"] }
"#;

/// Starts like a `.tar.gz`; the server checks no more than that.
fn archive(size: usize) -> Vec<u8> {
    let mut bytes = vec![0x1f, 0x8b];
    bytes.resize(size.max(2), 7);
    bytes
}

struct World {
    addr: SocketAddr,
    client: reqwest::Client,
    admin: String,
    repo_id: String,
    runner: String,
    other_runner: String,
    app: common::App,
    _parent: tempfile::TempDir,
    _work: PathBuf,
}

impl World {
    async fn start(pool: sqlx::PgPool) -> Self {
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
        let mut runners = vec![];
        for name in ["one", "two"] {
            let runner: Value = post_json(
                &client,
                addr,
                &admin,
                "/admin/runners",
                &json!({ "name": name, "tags": [] }),
            )
            .await;
            runners.push(runner["token"].as_str().unwrap().to_string());
        }
        let parent = tempfile::tempdir().unwrap();
        let token = mint_api_token(&client, addr, &admin, "dev").await;
        let url = format!("http://admin:{token}@{addr}/admin/hello.git");
        git(&["clone", "-q", &url, "work"], parent.path()).await;
        let work = parent.path().join("work");
        commit_file(&work, ".ferrisgit-ci.yml", PIPELINE_FILE, "ci").await;
        git(&["push", "-q", "origin", "HEAD:refs/heads/main"], &work).await;
        Self {
            addr,
            client,
            admin,
            repo_id,
            other_runner: runners.pop().unwrap(),
            runner: runners.pop().unwrap(),
            app,
            _parent: parent,
            _work: work,
        }
    }

    async fn claim(&self) -> Value {
        let response =
            post_empty(&self.client, self.addr, &self.runner, "/runner/jobs/claim").await;
        assert_eq!(response.status(), 200);
        response.json().await.unwrap()
    }

    async fn upload(&self, token: &str, job_id: &str, body: Vec<u8>) -> reqwest::Response {
        self.client
            .post(format!(
                "http://{}/api/runner/jobs/{job_id}/artifacts",
                self.addr
            ))
            .bearer_auth(token)
            .header("Content-Type", "application/gzip")
            .body(body)
            .send()
            .await
            .unwrap()
    }

    async fn finish(&self, job_id: &str) {
        let reported = post(
            &self.client,
            self.addr,
            &self.runner,
            &format!("/runner/jobs/{job_id}/result"),
            &json!({ "status": "success" }),
        )
        .await;
        assert!(reported.status().is_success());
    }

    async fn pipeline(&self) -> Value {
        let route = format!("/repositories/{}/pipelines", self.repo_id);
        let pipelines = get_json(&self.client, self.addr, &self.admin, &route).await;
        let id = pipelines[0]["id"].as_str().unwrap();
        get_json(
            &self.client,
            self.addr,
            &self.admin,
            &format!("/pipelines/{id}"),
        )
        .await
    }

    fn job<'a>(pipeline: &'a Value, name: &str) -> &'a Value {
        pipeline["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|job| job["name"] == name)
            .unwrap()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_runner_uploads_a_jobs_artifacts_and_a_reader_downloads_them_until_they_expire(
    pool: sqlx::PgPool,
) {
    let w = World::start(pool).await;
    let claimed = w.claim().await;
    assert_eq!(claimed["name"], "compile");
    assert_eq!(
        claimed["artifacts"],
        json!({ "paths": ["dist/", "reports/*.xml"], "when": "on_success" })
    );
    let job_id = claimed["id"].as_str().unwrap().to_string();

    // Not gzip, and from a runner that didn't claim the job.
    assert_error(
        w.upload(&w.runner, &job_id, b"PK\x03\x04 a zip".to_vec())
            .await,
        400,
        "the artifacts must be a .tar.gz archive",
    )
    .await;
    assert_error(
        w.upload(&w.other_runner, &job_id, archive(10)).await,
        404,
        "job",
    )
    .await;
    assert_error(
        w.upload("not-a-token", &job_id, archive(10)).await,
        401,
        "invalid token",
    )
    .await;

    let sent = archive(4_000);
    let response = w.upload(&w.runner, &job_id, archive(10)).await;
    assert_eq!(response.status(), 201);
    // Sent again, it replaces the first.
    let response = w.upload(&w.runner, &job_id, sent.clone()).await;
    assert_eq!(response.status(), 201);
    let uploaded: Value = response.json().await.unwrap();
    assert_eq!(uploaded["sizeBytes"], 4_000);
    w.finish(&job_id).await;
    assert_error(
        w.upload(&w.runner, &job_id, archive(10)).await,
        409,
        "the job is not running: its artifacts can't change any more",
    )
    .await;

    let pipeline = w.pipeline().await;
    let compile = World::job(&pipeline, "compile");
    assert_eq!(compile["artifacts"]["sizeBytes"], 4_000);
    assert_eq!(compile["artifactPaths"], json!(["dist/", "reports/*.xml"]));
    assert_eq!(World::job(&pipeline, "lint")["artifacts"], Value::Null);
    let expires: chrono::DateTime<chrono::Utc> =
        serde_json::from_value(compile["artifacts"]["expiresAt"].clone()).unwrap();
    let left = expires - chrono::Utc::now();
    assert!(
        left > chrono::Duration::minutes(110) && left <= chrono::Duration::hours(2),
        "{left}"
    );

    // A Reader downloads them; someone outside the repository doesn't see them.
    let pipeline_id = pipeline["id"].as_str().unwrap();
    let route = format!("/pipelines/{pipeline_id}/jobs/{job_id}/artifacts");
    create_user(&w.client, w.addr, &w.admin, "rita").await;
    create_user(&w.client, w.addr, &w.admin, "eve").await;
    let added = post(
        &w.client,
        w.addr,
        &w.admin,
        &format!("/repositories/{}/collaborators", w.repo_id),
        &json!({ "username": "rita", "role": "reader" }),
    )
    .await;
    assert!(added.status().is_success());
    let rita = login(&w.client, w.addr, "rita", USER_PASSWORD).await;
    let eve = login(&w.client, w.addr, "eve", USER_PASSWORD).await;
    let download = get(&w.client, w.addr, &rita, &route).await;
    assert_eq!(download.status(), 200);
    assert_eq!(download.headers()["content-type"], "application/gzip");
    let disposition = download.headers()["content-disposition"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        disposition.starts_with("attachment; filename=\"hello-compile-")
            && disposition.ends_with("-artifacts.tar.gz\""),
        "{disposition}"
    );
    assert_eq!(download.bytes().await.unwrap().to_vec(), sent);
    assert_eq!(get(&w.client, w.addr, &eve, &route).await.status(), 404);
    let lint_id = World::job(&pipeline, "lint")["id"].as_str().unwrap();
    assert_error(
        get(
            &w.client,
            w.addr,
            &rita,
            &format!("/pipelines/{pipeline_id}/jobs/{lint_id}/artifacts"),
        )
        .await,
        404,
        "artifacts",
    )
    .await;

    // Once expired, they are gone from the page and the download, then the sweep deletes the file.
    let file = w
        .app
        .storage_root
        .join(format!("job-artifacts/{}/{job_id}.tar.gz", w.repo_id));
    assert!(file.exists());
    sqlx::query("UPDATE job_artifacts SET expires_at = now() - interval '1 minute'")
        .execute(&w.app.pool)
        .await
        .unwrap();
    assert_eq!(get(&w.client, w.addr, &rita, &route).await.status(), 404);
    assert_eq!(
        World::job(&w.pipeline().await, "compile")["artifacts"],
        Value::Null
    );
    let swept = w
        .app
        .state
        .job_artifacts_use_case()
        .sweep(chrono::Utc::now())
        .await
        .unwrap();
    assert_eq!(swept, 1);
    assert!(!file.exists());
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_upload_over_the_limit_or_for_a_job_without_artifacts_is_refused_and_leaves_nothing(
    pool: sqlx::PgPool,
) {
    let w = World::start(pool).await;
    let response = w
        .client
        .put(format!("http://{}/api/admin/settings", w.addr))
        .bearer_auth(&w.admin)
        .json(&json!({ "maxArtifactSizeMb": 1 }))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    for refused in [0, 10_241] {
        let response = w
            .client
            .put(format!("http://{}/api/admin/settings", w.addr))
            .bearer_auth(&w.admin)
            .json(&json!({ "maxArtifactSizeMb": refused }))
            .send()
            .await
            .unwrap();
        assert_error(
            response,
            400,
            "max_artifact_size_mb must be between 1 and 10240",
        )
        .await;
    }

    let compile = w.claim().await;
    let job_id = compile["id"].as_str().unwrap().to_string();
    assert_error(
        w.upload(&w.runner, &job_id, archive(1024 * 1024 + 1)).await,
        413,
        "the artifacts are larger than the 1 MiB this instance accepts",
    )
    .await;
    let folder = w
        .app
        .storage_root
        .join(format!("job-artifacts/{}", w.repo_id));
    let left: Vec<_> = std::fs::read_dir(&folder)
        .map(|entries| entries.collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(
        w.upload(&w.runner, &job_id, archive(1024 * 1024))
            .await
            .status(),
        201
    );
    w.finish(&job_id).await;

    let lint = w.claim().await;
    assert_eq!(lint["name"], "lint");
    assert!(lint.get("artifacts").is_none());
    assert_error(
        w.upload(&w.runner, lint["id"].as_str().unwrap(), archive(10))
            .await,
        400,
        "this job declares no artifacts",
    )
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_kubernetes_pod_uploads_with_its_jobs_token_and_for_that_job_only(pool: sqlx::PgPool) {
    let w = World::start(pool).await;
    let compile = w.claim().await;
    let job_id = compile["id"].as_str().unwrap().to_string();
    w.finish(&job_id).await;
    let lint = w.claim().await;
    let lint_id = lint["id"].as_str().unwrap().to_string();

    // The engine issues each job a token at submit; here the runner's job stands in for a Pod's.
    let compile_uuid = uuid::Uuid::parse_str(&job_id).unwrap();
    let lint_uuid = uuid::Uuid::parse_str(&lint_id).unwrap();
    w.app
        .state
        .job_clone_tokens
        .issue(compile_uuid, &hash_token("compile-token"))
        .await
        .unwrap();
    w.app
        .state
        .job_clone_tokens
        .issue(lint_uuid, &hash_token("lint-token"))
        .await
        .unwrap();

    // A finished job's token is worth nothing, and a token never uploads another job's artifacts.
    assert_error(
        w.upload("compile-token", &job_id, archive(10)).await,
        401,
        "invalid token",
    )
    .await;
    assert_error(
        w.upload("lint-token", &job_id, archive(10)).await,
        404,
        "job",
    )
    .await;
    assert_error(
        w.upload("lint-token", &lint_id, archive(10)).await,
        400,
        "this job declares no artifacts",
    )
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn deleting_the_repository_deletes_its_artifacts(pool: sqlx::PgPool) {
    let w = World::start(pool).await;
    let compile = w.claim().await;
    let job_id = compile["id"].as_str().unwrap().to_string();
    assert_eq!(
        w.upload(&w.runner, &job_id, archive(100)).await.status(),
        201
    );
    let folder = w
        .app
        .storage_root
        .join(format!("job-artifacts/{}", w.repo_id));
    assert!(folder.exists());

    let deleted = w
        .client
        .delete(format!(
            "http://{}/api/repositories/by-id/{}",
            w.addr, w.repo_id
        ))
        .bearer_auth(&w.admin)
        .send()
        .await
        .unwrap();
    let status = deleted.status();
    assert!(
        status.is_success(),
        "{status}: {}",
        deleted.text().await.unwrap()
    );
    for _ in 0..50 {
        if !folder.exists() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!(
        "the repository's artifacts are still on disk: {:?}",
        std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>()
    );
}
