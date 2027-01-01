//! Mentions in issues and merge requests, and issues closed from commits and merge requests.

mod common;

use std::path::Path;

use common::ADMIN_PASSWORD;
use common::USER_PASSWORD;
use common::git::git;
use common::http::{Api, create_user, mint_api_token};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn commit(dir: &Path, message: &str) {
    let identity = ["-c", "user.email=a@b.c", "-c", "user.name=A"];
    let commit = ["commit", "-q", "--allow-empty", "-m", message];
    git(&[&identity[..], &commit[..]].concat(), dir).await;
}

/// The kinds of `jwt`'s notifications, sorted.
async fn notified(api: &Api, jwt: &str) -> Vec<String> {
    let list = api.get(jwt, "/notifications").await;
    let mut kinds: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["kind"].as_str().unwrap().to_string())
        .collect();
    kinds.sort();
    kinds
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_mention_notifies_once(pool: PgPool) {
    let api = Api::start(pool).await;
    let admin = api.login("admin", ADMIN_PASSWORD).await;
    create_user(&api.client, api.addr, &admin, "ana").await;
    let ana = api.login("ana", USER_PASSWORD).await;
    let repository =
        |name: &str, visibility: &str| json!({ "name": name, "visibility": visibility });
    let public = api
        .post(&admin, "/repositories", repository("open", "public"))
        .await;
    let private = api
        .post(&admin, "/repositories", repository("closed", "private"))
        .await;
    let issues = |repository: &Value| {
        format!(
            "/repositories/{}/issues",
            repository["id"].as_str().unwrap()
        )
    };

    let body = json!({ "title": "Secret", "description": "@ana" });
    api.post(&admin, &issues(&private), body).await;
    assert!(notified(&api, &ana).await.is_empty());

    let issues = issues(&public);
    let body = json!({ "title": "Hello", "description": "@Ana, and `@ana`, @admin" });
    let issue = api.post(&admin, &issues, body).await;
    assert_eq!(notified(&api, &ana).await, ["issue_mentioned"]);
    assert!(notified(&api, &admin).await.is_empty());

    let path = format!("{issues}/{}", issue["number"]);
    let edit = json!({
        "title": "Hello", "description": "@ana again", "kind": "task", "milestoneId": null,
    });
    api.patch(&admin, &path, edit).await;
    assert_eq!(notified(&api, &ana).await.len(), 1);

    // Assigned, they would have been told of the comment: the mention says it already.
    let role = json!({ "username": "ana", "role": "contributor" });
    let collaborators = issues.replace("issues", "collaborators");
    api.post(&admin, &collaborators, role).await;
    let me = api.get(&ana, "/auth/me").await;
    let assignee = json!({ "assigneeId": me["id"] });
    api.post(&admin, &format!("{path}/assign"), assignee).await;
    let comment = json!({ "body": "@ana?" });
    api.post(&admin, &format!("{path}/comments"), comment).await;
    assert_eq!(
        notified(&api, &ana).await,
        [
            "collaborator_added",
            "issue_assigned",
            "issue_mentioned",
            "issue_mentioned"
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn commits_on_the_default_branch_and_merge_requests_close_issues(pool: PgPool) {
    let api = Api::start(pool).await;
    let admin = api.login("admin", ADMIN_PASSWORD).await;
    let token = mint_api_token(&api.client, api.addr, &admin, "git").await;
    let body = json!({ "name": "hello", "visibility": "public" });
    let repository = api.post(&admin, "/repositories", body).await;
    let base = format!("/repositories/{}", repository["id"].as_str().unwrap());
    for n in 1..=5 {
        let issue = json!({ "title": format!("Issue {n}"), "description": "" });
        api.post(&admin, &format!("{base}/issues"), issue).await;
    }
    let closed = async || -> Vec<i64> {
        let mut closed = Vec::new();
        for n in 1..=5 {
            let issue = api.get(&admin, &format!("{base}/issues/{n}")).await;
            if issue["status"] == "done" {
                closed.push(n);
            }
        }
        closed
    };
    let work = tempfile::tempdir().unwrap();
    let dir = work.path();
    let remote = format!("http://admin:{token}@{}/admin/hello.git", api.addr);
    git(&["init", "-q", "-b", "main"], dir).await;
    git(&["remote", "add", "origin", &remote], dir).await;

    commit(dir, "Import, closes #1").await;
    git(&["push", "-q", "origin", "main"], dir).await;
    assert!(
        closed().await.is_empty(),
        "the first push brings another history"
    );

    commit(dir, "Login\n\nFixes #2, #99").await;
    git(&["push", "-q", "origin", "main:work"], dir).await;
    assert!(closed().await.is_empty(), "not on the default branch yet");
    git(&["push", "-q", "origin", "main"], dir).await;
    assert_eq!(closed().await, [2]);

    git(&["checkout", "-q", "-b", "feature"], dir).await;
    commit(dir, "Closes #3").await;
    git(&["push", "-q", "origin", "feature"], dir).await;
    let request = json!({
        "sourceBranch": "feature", "targetBranch": "main", "title": "A feature", "description": "Closes #4, see #5",
    });
    let request = api
        .post(&admin, &format!("{base}/merge-requests"), request)
        .await;
    assert_eq!(closed().await, [2]);
    let merge = format!("/merge-requests/{}/merge", request["id"].as_str().unwrap());
    let merged = api.post(&admin, &merge, json!({})).await;
    assert_eq!(merged["outcome"], "merged", "{merged}");
    assert_eq!(closed().await, [2, 3, 4]);
}
