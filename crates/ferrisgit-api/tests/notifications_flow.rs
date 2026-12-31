mod common;

use common::git::{git, push_files};
use common::poll_until;

use common::http::{
    Api, create_user, get_json, login, mint_api_token, post, post_empty, post_json,
};

use serde_json::json;
use sqlx::PgPool;
use std::process::Command;
use std::time::Duration;

/// Kills the child on drop, panics included, so a failed assertion doesn't orphan the runner.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[sqlx::test]
async fn notifications_are_created_for_merge_request_activity_and_pipeline_failure(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;

    let client = reqwest::Client::new();
    let run_git = |args: Vec<String>, cwd: std::path::PathBuf| {
        tokio::task::spawn_blocking(move || {
            Command::new("git").args(&args).current_dir(&cwd).status()
        })
    };

    let owner_jwt = login(&client, addr, "admin", "adminpassword123").await;

    let repo_res: serde_json::Value = post_json(
        &client,
        addr,
        &owner_jwt,
        "/repositories",
        &json!({ "name": "hello", "visibility": "private" }),
    )
    .await;
    assert_eq!(repo_res["name"], "hello");
    assert_eq!(repo_res["owner"], "admin");
    let repo_id = repo_res["id"].as_str().unwrap().to_string();

    let owner_token_res: serde_json::Value = post_json(
        &client,
        addr,
        &owner_jwt,
        "/tokens",
        &json!({ "name": "owner-ci" }),
    )
    .await;
    let owner_plain_token = owner_token_res["token"].as_str().unwrap();

    let clone_parent = tempfile::tempdir().unwrap();
    let clone_url = format!("http://admin:{owner_plain_token}@{addr}/admin/hello.git");
    let repo_path = clone_parent.path().join("repo");
    assert!(
        run_git(
            vec!["clone".to_string(), clone_url, "repo".to_string()],
            clone_parent.path().to_path_buf()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );

    std::fs::write(repo_path.join("README.md"), "line one\n").unwrap();
    assert!(
        run_git(vec!["add".to_string(), ".".to_string()], repo_path.clone())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert!(
        run_git(
            vec![
                "-c".to_string(),
                "user.email=o@o.com".to_string(),
                "-c".to_string(),
                "user.name=owner".to_string(),
                "commit".to_string(),
                "-q".to_string(),
                "-m".to_string(),
                "root".to_string()
            ],
            repo_path.clone()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );
    assert!(
        run_git(
            vec![
                "push".to_string(),
                "-q".to_string(),
                "origin".to_string(),
                "HEAD:main".to_string()
            ],
            repo_path.clone()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );

    create_user(&client, addr, &owner_jwt, "contributor").await;

    let contributor_jwt = login(&client, addr, "contributor", "password12345").await;

    let add_collaborator_status = post(
        &client,
        addr,
        &owner_jwt,
        &format!("/repositories/{repo_id}/collaborators"),
        &json!({ "username": "contributor", "role": "contributor" }),
    )
    .await
    .status();
    assert_eq!(add_collaborator_status, 204);

    let contributor_notifications_after_add: serde_json::Value =
        get_json(&client, addr, &contributor_jwt, "/notifications").await;
    let contributor_notifications_after_add =
        contributor_notifications_after_add.as_array().unwrap();
    assert_eq!(
        contributor_notifications_after_add.len(),
        1,
        "expected exactly one notification for the contributor after being added as a collaborator, got: {contributor_notifications_after_add:#?}"
    );
    let collaborator_added_notification = &contributor_notifications_after_add[0];
    assert_eq!(
        collaborator_added_notification["kind"],
        "collaborator_added"
    );
    assert_eq!(collaborator_added_notification["role"], "contributor");
    assert_eq!(collaborator_added_notification["repositoryOwner"], "admin");
    assert_eq!(collaborator_added_notification["repositoryName"], "hello");
    assert_eq!(collaborator_added_notification["actorUsername"], "admin");
    assert_eq!(collaborator_added_notification["read"], false);

    let owner_notifications_after_add: serde_json::Value =
        get_json(&client, addr, &owner_jwt, "/notifications").await;
    let owner_notifications_after_add = owner_notifications_after_add.as_array().unwrap();
    assert!(
        owner_notifications_after_add.is_empty(),
        "the owner performed the collaborator-add themselves and must not be notified of their own action, got: {owner_notifications_after_add:#?}"
    );

    assert!(
        run_git(
            vec![
                "checkout".to_string(),
                "-q".to_string(),
                "-b".to_string(),
                "feature".to_string()
            ],
            repo_path.clone()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );
    std::fs::write(repo_path.join("README.md"), "line one\nline two\n").unwrap();
    assert!(
        run_git(vec!["add".to_string(), ".".to_string()], repo_path.clone())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert!(
        run_git(
            vec![
                "-c".to_string(),
                "user.email=o@o.com".to_string(),
                "-c".to_string(),
                "user.name=owner".to_string(),
                "commit".to_string(),
                "-q".to_string(),
                "-m".to_string(),
                "feature work".to_string()
            ],
            repo_path.clone()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );
    assert!(
        run_git(
            vec![
                "push".to_string(),
                "-q".to_string(),
                "origin".to_string(),
                "HEAD:feature".to_string()
            ],
            repo_path.clone()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );

    let mr_res: serde_json::Value = post_json(&client, addr, &owner_jwt, &format!("/repositories/{repo_id}/merge-requests"), &json!({ "sourceBranch": "feature", "targetBranch": "main", "title": "Add line two", "description": "" })).await;
    let mr_id = mr_res["id"].as_str().unwrap().to_string();
    assert_eq!(mr_res["status"], "open");
    assert_eq!(mr_res["sourceBranch"], "feature");

    let review_res = post(
        &client,
        addr,
        &contributor_jwt,
        &format!("/merge-requests/{mr_id}/reviews"),
        &json!({ "decision": "approved" }),
    )
    .await;
    assert_eq!(review_res.status(), 200);
    let review_body: serde_json::Value = review_res.json().await.unwrap();
    assert_eq!(review_body["decision"], "approved");
    assert_eq!(review_body["username"], "contributor");

    let notifications_after_approval: serde_json::Value =
        get_json(&client, addr, &owner_jwt, "/notifications").await;
    let notifications_after_approval = notifications_after_approval.as_array().unwrap();
    assert_eq!(
        notifications_after_approval.len(),
        1,
        "expected exactly one notification for the owner after the approval, got: {notifications_after_approval:#?}"
    );
    let approval_notification = &notifications_after_approval[0];
    assert_eq!(approval_notification["kind"], "merge_request_approved");
    assert_eq!(approval_notification["mergeRequestId"], mr_id.as_str());
    assert_eq!(approval_notification["repositoryOwner"], "admin");
    assert_eq!(approval_notification["repositoryName"], "hello");
    assert_eq!(approval_notification["actorUsername"], "contributor");
    assert_eq!(approval_notification["read"], false);
    let notification_id = approval_notification["id"].as_str().unwrap().to_string();

    let unread_count_after_approval: serde_json::Value =
        get_json(&client, addr, &owner_jwt, "/notifications/unread-count").await;
    assert_eq!(unread_count_after_approval["count"], 1);

    let mark_read_status = post_empty(
        &client,
        addr,
        &owner_jwt,
        &format!("/notifications/{notification_id}/read"),
    )
    .await
    .status();
    assert_eq!(mark_read_status, 204);

    let unread_count_after_read: serde_json::Value =
        get_json(&client, addr, &owner_jwt, "/notifications/unread-count").await;
    assert_eq!(
        unread_count_after_read["count"], 0,
        "marking the notification read must drop the unread count to zero"
    );

    let notifications_after_read: serde_json::Value =
        get_json(&client, addr, &owner_jwt, "/notifications").await;
    let notifications_after_read = notifications_after_read.as_array().unwrap();
    let reread_notification = notifications_after_read
        .iter()
        .find(|n| n["id"] == notification_id)
        .unwrap();
    assert_eq!(
        reread_notification["read"], true,
        "the marked-read notification must now report read == true"
    );

    let runner_res: serde_json::Value = post_json(
        &client,
        addr,
        &owner_jwt,
        "/admin/runners",
        &json!({ "name": "test-runner", "tags": [] }),
    )
    .await;
    let runner_token = runner_res["token"].as_str().unwrap().to_string();

    std::fs::write(
        repo_path.join(".ferrisgit-ci.yml"),
        "stages: [build]\njobs:\n  will-fail:\n    stage: build\n    image: alpine:3.24\n    script:\n      - exit 1\n",
    )
    .unwrap();
    assert!(
        run_git(
            vec!["checkout".to_string(), "-q".to_string(), "main".to_string()],
            repo_path.clone()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );
    assert!(
        run_git(vec!["add".to_string(), ".".to_string()], repo_path.clone())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert!(
        run_git(
            vec![
                "-c".to_string(),
                "user.email=o@o.com".to_string(),
                "-c".to_string(),
                "user.name=owner".to_string(),
                "commit".to_string(),
                "-q".to_string(),
                "-m".to_string(),
                "add failing pipeline".to_string()
            ],
            repo_path.clone()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );
    assert!(
        run_git(
            vec![
                "push".to_string(),
                "-q".to_string(),
                "origin".to_string(),
                "HEAD:main".to_string()
            ],
            repo_path.clone()
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );

    let failing_commit_sha = git(&["rev-parse", "HEAD"], &repo_path).await;

    let pipelines = poll_until(
        || {
            let client = client.clone();
            let jwt = owner_jwt.to_string();
            let failing_commit_sha = failing_commit_sha.clone();
            let repo_id = repo_id.clone();
            async move {
                let res: serde_json::Value = get_json(
                    &client,
                    addr,
                    &jwt,
                    &format!("/repositories/{repo_id}/pipelines"),
                )
                .await;
                if res
                    .as_array()
                    .is_some_and(|a| a.iter().any(|p| p["commitSha"] == failing_commit_sha))
                {
                    Some(res)
                } else {
                    None
                }
            }
        },
        Duration::from_secs(10),
        "a pipeline to be created for the failing commit after the push",
    )
    .await;
    let pipeline_id = pipelines
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["commitSha"] == failing_commit_sha)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let runner_workdir = tempfile::tempdir().unwrap();
    let runner_bin = escargot::CargoBuild::new()
        .manifest_path(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../ferrisgit-runner/Cargo.toml"
        ))
        .bin("ferrisgit-runner")
        .run()
        .expect("failed to build the ferrisgit-runner binary via escargot")
        .path()
        .to_path_buf();
    let runner_process = Command::new(runner_bin)
        .env("FERRISGIT_SERVER_URL", format!("http://{addr}"))
        .env("FERRISGIT_RUNNER_TOKEN", &runner_token)
        .env("FERRISGIT_RUNNER_TAGS", "")
        .env("FERRISGIT_POLL_INTERVAL_SECS", "1")
        .env("FERRISGIT_WORKDIR_ROOT", runner_workdir.path())
        .spawn()
        .expect("failed to spawn ferrisgit-runner — is the escargot-built binary path correct?");
    let mut runner_process = KillOnDrop(runner_process);

    let final_pipeline = poll_until(
        || {
            let client = client.clone();
            let jwt = owner_jwt.to_string();
            let pipeline_id = pipeline_id.clone();
            async move {
                let res: serde_json::Value =
                    get_json(&client, addr, &jwt, &format!("/pipelines/{pipeline_id}")).await;
                let status = res["status"].as_str().unwrap_or("");
                if matches!(status, "success" | "failed" | "canceled") { Some(res) } else { None }
            }
        },
        Duration::from_secs(120),
        "the pipeline to reach a terminal status (this requires a running Docker daemon to run the job)",
    )
    .await;

    let _ = runner_process.0.kill();
    let _ = runner_process.0.wait();

    assert_eq!(
        final_pipeline["status"], "failed",
        "pipeline did not reach the expected failed status: {final_pipeline:#}"
    );
    let jobs = final_pipeline["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["status"], "failed");

    // Polled: the pipeline row turns failed before the notification is written, so a read can see one without the other.
    let notifications_after_pipeline_failure = poll_until(
        || {
            let client = client.clone();
            let jwt = owner_jwt.to_string();
            async move {
                let res: serde_json::Value = get_json(&client, addr, &jwt, "/notifications").await;
                res.as_array()
                    .is_some_and(|list| list.iter().any(|n| n["kind"] == "pipeline_failed"))
                    .then_some(res)
            }
        },
        Duration::from_secs(10),
        "the pipeline_failed notification to be created",
    )
    .await;
    let notifications_after_pipeline_failure =
        notifications_after_pipeline_failure.as_array().unwrap();
    let pipeline_failed_notification = notifications_after_pipeline_failure
        .iter()
        .find(|n| n["kind"] == "pipeline_failed")
        .unwrap_or_else(|| panic!("expected a pipeline_failed notification, got: {notifications_after_pipeline_failure:#?}"));
    assert_eq!(
        pipeline_failed_notification["commitSha"],
        failing_commit_sha.as_str()
    );
    assert_eq!(pipeline_failed_notification["repositoryOwner"], "admin");
    assert_eq!(pipeline_failed_notification["repositoryName"], "hello");
    assert_eq!(
        pipeline_failed_notification["pipelineId"],
        pipeline_id.as_str()
    );
    assert_eq!(pipeline_failed_notification["read"], false);

    assert_eq!(
        notifications_after_pipeline_failure.len(),
        2,
        "expected exactly the approval and pipeline-failure notifications, got: {notifications_after_pipeline_failure:#?}"
    );
    let still_present_approval_notification = notifications_after_pipeline_failure
        .iter()
        .find(|n| n["id"] == notification_id)
        .unwrap();
    assert_eq!(
        still_present_approval_notification["kind"],
        "merge_request_approved"
    );
    assert_eq!(
        still_present_approval_notification["read"], true,
        "the earlier mark-read must be unaffected by the later pipeline-failure notification"
    );
}

/// The runner may leave as soon as it has sent its result: it stops, or its connection drops. What follows a failure
/// must not go with it.
#[sqlx::test(migrations = "../../migrations")]
async fn a_failure_is_notified_even_if_the_runner_leaves_before_the_answer(pool: PgPool) {
    let api = Api::start(pool.clone()).await;
    let admin = api.login("admin", "adminpassword123").await;
    let body = json!({ "name": "app", "visibility": "private" });
    api.post(&admin, "/repositories", body).await;
    let body = json!({ "name": "runner", "tags": [] });
    let runner = api.post(&admin, "/admin/runners", body).await;
    let runner = runner["token"].as_str().unwrap();

    let token = mint_api_token(&api.client, api.addr, &admin, "push").await;
    let url = format!("http://admin:{token}@{}/admin/app.git", api.addr);
    let file =
        "stages: [build]\njobs:\n  test: { stage: build, image: alpine, script: [\"false\"] }\n";
    let files: [(&str, &[u8]); 1] = [(".ferrisgit-ci.yml", file.as_bytes())];
    assert!(push_files(&url, "main", "ci", &files).await);
    let job = api.post(runner, "/runner/jobs/claim", json!({})).await;
    let result = format!("/runner/jobs/{}/result", job["id"].as_str().unwrap());

    // Holds the server between the two: the pipeline has failed, and whom to notify is still to be read.
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE users IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await
        .unwrap();
    let (client, addr, runner) = (reqwest::Client::new(), api.addr, runner.to_string());
    let report = tokio::spawn(async move {
        post(
            &client,
            addr,
            &runner,
            &result,
            &json!({ "status": "failed" }),
        )
        .await
    });
    poll_until(
        || async {
            let status: String = sqlx::query_scalar("SELECT status FROM pipelines")
                .fetch_one(&pool)
                .await
                .unwrap();
            (status == "failed").then_some(json!(status))
        },
        Duration::from_secs(10),
        "the pipeline to fail",
    )
    .await;
    assert!(!report.is_finished(), "the server had already answered");
    report.abort();
    // Time for the server to see that the connection is closed.
    tokio::time::sleep(Duration::from_millis(500)).await;
    lock.rollback().await.unwrap();

    poll_until(
        || async {
            let list = api.get(&admin, "/notifications").await;
            let mut kinds = list.as_array().unwrap().iter().map(|n| &n["kind"]);
            kinds.any(|kind| kind == "pipeline_failed").then_some(list)
        },
        Duration::from_secs(10),
        "the pipeline_failed notification to be created",
    )
    .await;
}
