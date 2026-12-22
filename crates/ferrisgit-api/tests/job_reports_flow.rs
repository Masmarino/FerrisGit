//! Pipeline reports: a job's script attaches SARIF, LCOV, Cobertura, CycloneDX or JUnit reports to its pipeline with its
//! own `CI_JOB_TOKEN`, a Reader lists and downloads them. Also the refusals: another job's token, a finished job, a
//! report that isn't of its format, one too large, and the token hidden in the logs.

mod common;

use common::USER_PASSWORD;
use common::assert_error;
use common::git::{commit_file, git};
use common::http::{
    create_user, get, get_json, login, mint_api_token, post, post_empty, post_json,
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;

const PIPELINE_FILE: &str = r#"stages: [test]
jobs:
  unit: { stage: test, image: alpine, script: ["cargo test"] }
  scan: { stage: test, image: alpine, script: ["scan"] }
"#;

const JUNIT: &str = r#"<?xml version="1.0"?><testsuites><testsuite name="unit" tests="1"><testcase name="adds"/></testsuite></testsuites>"#;
const SARIF: &str =
    r#"{"version":"2.1.0","runs":[{"tool":{"driver":{"name":"scanner"}},"results":[]}]}"#;

struct World {
    addr: SocketAddr,
    client: reqwest::Client,
    admin: String,
    repo_id: String,
    runner: String,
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
        let runner: Value = post_json(
            &client,
            addr,
            &admin,
            "/admin/runners",
            &json!({ "name": "one", "tags": [] }),
        )
        .await;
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
            runner: runner["token"].as_str().unwrap().to_string(),
            app,
            _parent: parent,
            _work: work,
        }
    }

    /// The claimed job's id and its `CI_JOB_TOKEN`.
    async fn claim(&self) -> (String, String) {
        let response =
            post_empty(&self.client, self.addr, &self.runner, "/runner/jobs/claim").await;
        assert_eq!(response.status(), 200);
        let claimed: Value = response.json().await.unwrap();
        let token = claimed["ciVariables"]["CI_JOB_TOKEN"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(token.starts_with("fgr_"), "{token}");
        assert!(
            claimed["maskedValues"]
                .as_array()
                .unwrap()
                .contains(&json!(token)),
            "the runner masks the token in the log"
        );
        (claimed["id"].as_str().unwrap().to_string(), token)
    }

    async fn attach(
        &self,
        token: &str,
        job_id: &str,
        route: &str,
        body: &[u8],
    ) -> reqwest::Response {
        self.client
            .post(format!(
                "http://{}/api/jobs/{job_id}/reports/{route}",
                self.addr
            ))
            .bearer_auth(token)
            .body(body.to_vec())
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

    async fn pipeline_id(&self) -> String {
        let route = format!("/repositories/{}/pipelines", self.repo_id);
        let pipelines = get_json(&self.client, self.addr, &self.admin, &route).await;
        pipelines[0]["id"].as_str().unwrap().to_string()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_job_attaches_reports_with_its_token_and_a_reader_downloads_them(pool: sqlx::PgPool) {
    let w = World::start(pool).await;
    let (first_job, first_token) = w.claim().await;
    let (second_job, second_token) = w.claim().await;
    assert_ne!(first_token, second_token);

    let response = w
        .attach(
            &first_token,
            &first_job,
            "junit?name=unit",
            JUNIT.as_bytes(),
        )
        .await;
    assert_eq!(response.status(), 201);
    let attached: Value = response.json().await.unwrap();
    assert_eq!(attached["format"], "junit");
    assert_eq!(attached["name"], "unit");
    assert_eq!(attached["sizeBytes"], JUNIT.len());
    // Sent again under the same name, it replaces the first and keeps its id.
    let again: Value = w
        .attach(
            &first_token,
            &first_job,
            "junit?name=unit",
            JUNIT.as_bytes(),
        )
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(again["id"], attached["id"]);
    let response = w
        .attach(&second_token, &second_job, "sarif", SARIF.as_bytes())
        .await;
    assert_eq!(response.status(), 201);

    // A token attaches to its own job only, never to another of the same pipeline.
    assert_error(
        w.attach(&first_token, &second_job, "junit", JUNIT.as_bytes())
            .await,
        404,
        "job",
    )
    .await;
    assert_error(
        w.attach("fgr_unknown", &first_job, "junit", JUNIT.as_bytes())
            .await,
        401,
        "invalid token",
    )
    .await;
    // The runner's token isn't the job's.
    assert_error(
        w.attach(&w.runner, &first_job, "junit", JUNIT.as_bytes())
            .await,
        401,
        "invalid token",
    )
    .await;
    assert_error(
        w.attach(&first_token, &first_job, "spdx", b"{}").await,
        400,
        "unknown report format 'spdx': use sarif, lcov, cobertura, cyclonedx or junit",
    )
    .await;
    assert_error(
        w.attach(&first_token, &first_job, "junit", SARIF.as_bytes())
            .await,
        400,
        "this is not a valid JUnit report: it has text outside its root element",
    )
    .await;
    assert_error(
        w.attach(
            &first_token,
            &first_job,
            "junit",
            br#"<!DOCTYPE x [<!ENTITY e SYSTEM "file:///etc/passwd">]><testsuite>&e;</testsuite>"#,
        )
        .await,
        400,
        "this is not a valid JUnit report: a DOCTYPE is not allowed",
    )
    .await;
    assert_error(
        w.attach(&first_token, &first_job, "junit?name=a%2Fb", JUNIT.as_bytes()).await,
        400,
        "invalid report name 'a/b': up to 100 letters, digits, '.', '_' and '-', not starting with '.'",
    )
    .await;
    let mut huge = b"SF:a\nend_of_record\n".to_vec();
    huge.resize(50 * 1024 * 1024 + 1, b'\n');
    assert_error(
        w.attach(&first_token, &first_job, "lcov", &huge).await,
        413,
        "the report is larger than 50 MiB",
    )
    .await;

    // Once the job is over, its token attaches nothing more.
    w.finish(&first_job).await;
    assert_error(
        w.attach(&first_token, &first_job, "junit", JUNIT.as_bytes())
            .await,
        401,
        "invalid token",
    )
    .await;

    // A Reader lists and downloads them; someone outside the repository doesn't see them.
    let pipeline_id = w.pipeline_id().await;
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

    let route = format!("/pipelines/{pipeline_id}/reports");
    let listed = get_json(&w.client, w.addr, &rita, &route).await;
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), 2);
    let junit = listed.iter().find(|r| r["format"] == "junit").unwrap();
    assert_eq!(junit["name"], "unit");
    assert_eq!(
        junit["fileName"],
        format!("{}-unit.junit.xml", junit["jobName"].as_str().unwrap())
    );
    assert_eq!(junit["jobId"], first_job.as_str());
    assert!(junit["jobName"].is_string());
    let sarif = listed.iter().find(|r| r["format"] == "sarif").unwrap();
    assert_eq!(sarif["name"], "sarif", "without a name, the format's own");
    assert_eq!(get(&w.client, w.addr, &eve, &route).await.status(), 404);

    let download = get(
        &w.client,
        w.addr,
        &rita,
        &format!(
            "/pipelines/{pipeline_id}/reports/{}",
            junit["id"].as_str().unwrap()
        ),
    )
    .await;
    assert_eq!(download.status(), 200);
    assert_eq!(download.headers()["content-type"], "application/xml");
    assert_eq!(download.headers()["x-content-type-options"], "nosniff");
    let disposition = download.headers()["content-disposition"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        disposition.starts_with("attachment; filename=\"")
            && disposition.ends_with("-unit.junit.xml\""),
        "{disposition}"
    );
    assert_eq!(download.text().await.unwrap(), JUNIT);
    assert_error(
        get(
            &w.client,
            w.addr,
            &rita,
            &format!("/pipelines/{pipeline_id}/reports/{}", uuid::Uuid::new_v4()),
        )
        .await,
        404,
        "report",
    )
    .await;

    // Deleting the repository deletes its reports' files.
    let folder = w
        .app
        .storage_root
        .join(format!("job-reports/{}", w.repo_id));
    assert_eq!(
        std::fs::read_dir(&folder).unwrap().count(),
        2,
        "the replaced file is gone"
    );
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
    assert!(deleted.status().is_success());
    for _ in 0..50 {
        if !folder.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(!folder.exists());
}
