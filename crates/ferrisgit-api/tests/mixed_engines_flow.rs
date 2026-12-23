//! Kubernetes and runners at once (#133): in one pipeline, a job with tags waits for a runner, and the others go to the
//! cluster. There is no cluster here, so what goes to Kubernetes fails to start, which is how these tests see it. The
//! same pipeline runs on a real one in `kubernetes_jobs_flow.rs`.

mod common;

use common::git::push_files;
use common::http::{Api, mint_api_token, post, post_empty, put};
use serde_json::{Value, json};
use sqlx::PgPool;

const PIPELINE_FILE: &str = r#"stages: [build]
jobs:
  linux: { stage: build, image: alpine, script: ["true"] }
  mac: { stage: build, image: alpine, script: ["true"], tags: [macos] }
"#;

struct World {
    api: Api,
    admin: String,
    repository_id: String,
}

impl World {
    /// The administrator's `hello`, on an instance that uses `engine`.
    async fn start(pool: PgPool, engine: &str) -> Self {
        let api = Api::start(pool).await;
        let admin = api.login("admin", "adminpassword123").await;
        // Where a cluster is at hand, this namespace isn't in it: its API refuses the Pod, as if there were none.
        let settings =
            json!({ "executionEngine": engine, "k8sNamespace": "ferrisgit-no-such-namespace" });
        let saved = put(&api.client, api.addr, &admin, "/admin/settings", &settings).await;
        assert!(saved.status().is_success());
        let body = json!({ "name": "hello", "visibility": "private" });
        let repository = api.post(&admin, "/repositories", body).await;
        let repository_id = repository["id"].as_str().unwrap().to_string();
        Self {
            api,
            admin,
            repository_id,
        }
    }

    async fn push(&self) {
        let token = mint_api_token(&self.api.client, self.api.addr, &self.admin, "dev").await;
        let url = format!("http://admin:{token}@{}/admin/hello.git", self.api.addr);
        let files: [(&str, &[u8]); 1] = [(".ferrisgit-ci.yml", PIPELINE_FILE.as_bytes())];
        assert!(push_files(&url, "main", "ci", &files).await);
    }

    async fn pipeline(&self) -> Value {
        let route = format!("/repositories/{}/pipelines", self.repository_id);
        let pipelines = self.api.get(&self.admin, &route).await;
        let id = pipelines[0]["id"].as_str().unwrap();
        self.api.get(&self.admin, &format!("/pipelines/{id}")).await
    }

    async fn runner(&self, tags: Value) -> String {
        let body = json!({ "name": "mac-mini", "tags": tags });
        let runner = self.api.post(&self.admin, "/admin/runners", body).await;
        runner["token"].as_str().unwrap().to_string()
    }

    async fn claim(&self, runner: &str) -> Option<Value> {
        let route = "/runner/jobs/claim";
        let response = post_empty(&self.api.client, self.api.addr, runner, route).await;
        match response.status().as_u16() {
            204 => None,
            200 => Some(response.json().await.unwrap()),
            other => panic!("claim answered {other}"),
        }
    }
}

fn job<'a>(pipeline: &'a Value, name: &str) -> &'a Value {
    let mut jobs = pipeline["jobs"].as_array().unwrap().iter();
    jobs.find(|job| job["name"] == name).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_pipeline_sends_its_tagged_job_to_a_runner_and_the_other_to_kubernetes(pool: PgPool) {
    let w = World::start(pool, "kubernetes-and-runners").await;
    let public = w.api.get(&w.admin, "/settings/public").await;
    assert_eq!(public["executionEngine"], "kubernetes-and-runners");
    let untagged_runner = w.runner(json!([])).await;
    w.push().await;

    let pipeline = w.pipeline().await;
    assert_eq!(
        job(&pipeline, "linux")["status"],
        "failed",
        "handed to a cluster that isn't there"
    );
    assert_eq!(job(&pipeline, "linux")["noMatchingRunner"], false);
    let mac = job(&pipeline, "mac");
    assert_eq!(mac["status"], "pending");
    assert_eq!(mac["noMatchingRunner"], true, "no runner has its tag");
    assert!(w.claim(&untagged_runner).await.is_none());

    let runner = w.runner(json!(["macos", "arm"])).await;
    let pipeline = w.pipeline().await;
    assert_eq!(job(&pipeline, "mac")["noMatchingRunner"], false);
    let claimed = w.claim(&runner).await.expect("the tagged job");
    assert_eq!(claimed["name"], "mac");
    assert!(w.claim(&runner).await.is_none());
    let route = format!("/runner/jobs/{}/result", claimed["id"].as_str().unwrap());
    let result = json!({ "status": "success" });
    let reported = post(&w.api.client, w.api.addr, &runner, &route, &result).await;
    assert!(reported.status().is_success());

    let pipeline = w.pipeline().await;
    assert_eq!(job(&pipeline, "mac")["status"], "success");
    assert_eq!(pipeline["status"], "failed", "because of its other job");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_instance_on_kubernetes_alone_still_ignores_tags(pool: PgPool) {
    let w = World::start(pool, "kubernetes").await;
    let runner = w.runner(json!(["macos"])).await;
    w.push().await;

    let pipeline = w.pipeline().await;
    for name in ["linux", "mac"] {
        assert_eq!(job(&pipeline, name)["status"], "failed", "{name}");
    }
    assert!(w.claim(&runner).await.is_none());
}
