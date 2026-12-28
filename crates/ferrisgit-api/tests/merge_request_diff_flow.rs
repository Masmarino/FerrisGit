//! What `GET /merge-requests/{id}/diff` sends: the changes rather than the files that hold them, the rows a comment is
//! on, and a file on its own when it is asked for. And what `GET /merge-requests/{id}/commits` lists.

mod common;

use common::git::{commit_file, git};
use common::http::{get_json, login, mint_api_token, post_json};
use serde_json::{Value, json};
use sqlx::PgPool;

fn lines(count: usize, changed: &[usize]) -> String {
    (1..=count)
        .map(|n| {
            let mark = if changed.contains(&n) {
                "changed"
            } else {
                "line"
            };
            format!("{mark} {n}\n")
        })
        .collect()
}

/// The new line numbers a file's hunks go from and to.
fn ranges(file: &Value) -> Vec<(u64, u64)> {
    file["hunks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hunk| {
            let rows = hunk["rows"].as_array().unwrap();
            let line = |row: &Value| row["newLine"].as_u64().unwrap();
            (line(rows.first().unwrap()), line(rows.last().unwrap()))
        })
        .collect()
}

#[sqlx::test]
async fn a_diff_sends_the_changes_and_the_rest_when_asked(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;
    let client = reqwest::Client::new();
    let jwt = login(&client, addr, "admin", "adminpassword123").await;
    let token = mint_api_token(&client, addr, &jwt, "dev").await;
    let repo: Value = post_json(
        &client,
        addr,
        &jwt,
        "/repositories",
        &json!({ "name": "hello", "visibility": "private" }),
    )
    .await;
    let repo_id = repo["id"].as_str().unwrap();

    let parent = tempfile::tempdir().unwrap();
    let url = format!("http://admin:{token}@{addr}/admin/hello.git");
    git(&["clone", "-q", &url, "work"], parent.path()).await;
    let work = parent.path().join("work");
    commit_file(&work, "edited.txt", &lines(800, &[]), "base").await;
    git(&["push", "-q", "origin", "HEAD:main"], &work).await;
    commit_file(&work, "edited.txt", &lines(800, &[400]), "edit").await;
    commit_file(&work, "generated.txt", &lines(1_500, &[]), "generate").await;
    git(&["push", "-q", "origin", "HEAD:feature"], &work).await;
    let mr: Value = post_json(
        &client,
        addr,
        &jwt,
        &format!("/repositories/{repo_id}/merge-requests"),
        &json!({ "sourceBranch": "feature", "targetBranch": "main", "title": "Edit", "description": "" }),
    )
    .await;
    let route = format!("/merge-requests/{}", mr["id"].as_str().unwrap());
    let diff = async |query: &str| {
        let files: Value = get_json(&client, addr, &jwt, &format!("{route}/diff{query}")).await;
        files.as_array().unwrap().clone()
    };

    let all = diff("").await;
    assert_eq!(ranges(&all[0]), [(397, 403)]);
    assert_eq!(all[0]["hiddenRows"], 793);
    assert_eq!(ranges(&all[1]), [(1, 1_500)], "whole unless bounded");

    let bounded = diff("?bounded=true").await;
    assert_eq!(ranges(&bounded[0]), [(397, 403)]);
    assert_eq!(bounded[1]["path"], "generated.txt");
    assert_eq!(bounded[1]["hunks"], json!([]));
    assert_eq!(bounded[1]["hiddenRows"], 1_500);

    let long = diff("?path=generated.txt&full=false").await;
    assert_eq!(long.len(), 1);
    assert_eq!(ranges(&long[0]), [(1, 1_500)]);
    let whole = diff("?path=edited.txt&full=true").await;
    assert_eq!(ranges(&whole[0]), [(1, 800)]);
    assert_eq!(whole[0]["hiddenRows"], 0);
    assert!(diff("?path=absent.txt").await.is_empty());

    // A line of the unchanged part, reached by showing the whole file, can be commented on and then stays visible.
    let comment: Value = post_json(
        &client,
        addr,
        &jwt,
        &format!("{route}/comments"),
        &json!({ "body": "and this?", "filePath": "edited.txt", "lineNumber": 100, "side": "new" }),
    )
    .await;
    assert_eq!(comment["outdated"], false);
    assert_eq!(
        ranges(&diff("?bounded=true").await[0]),
        [(97, 103), (397, 403)]
    );
    let comments: Value = get_json(&client, addr, &jwt, &format!("{route}/comments")).await;
    assert_eq!(comments[0]["outdated"], false);
}

#[sqlx::test]
async fn commits_lists_what_the_source_branch_brings(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;
    let client = reqwest::Client::new();
    let jwt = login(&client, addr, "admin", "adminpassword123").await;
    let token = mint_api_token(&client, addr, &jwt, "dev").await;
    let repo: Value = post_json(
        &client,
        addr,
        &jwt,
        "/repositories",
        &json!({ "name": "hello", "visibility": "private" }),
    )
    .await;
    let repo_id = repo["id"].as_str().unwrap();

    let parent = tempfile::tempdir().unwrap();
    let url = format!("http://admin:{token}@{addr}/admin/hello.git");
    git(&["clone", "-q", &url, "work"], parent.path()).await;
    let work = parent.path().join("work");
    commit_file(&work, "a.txt", "a", "base").await;
    git(&["push", "-q", "origin", "HEAD:main"], &work).await;
    git(&["checkout", "-q", "-b", "feature"], &work).await;
    commit_file(&work, "b.txt", "b", "first").await;
    commit_file(&work, "c.txt", "c", "second").await;
    git(&["push", "-q", "origin", "HEAD:feature"], &work).await;
    let mr: Value = post_json(
        &client,
        addr,
        &jwt,
        &format!("/repositories/{repo_id}/merge-requests"),
        &json!({ "sourceBranch": "feature", "targetBranch": "main", "title": "Edit", "description": "" }),
    )
    .await;
    let route = format!("/merge-requests/{}/commits", mr["id"].as_str().unwrap());

    let up_to_date: Value = get_json(&client, addr, &jwt, &route).await;
    let messages: Vec<&str> = up_to_date["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|commit| commit["message"].as_str().unwrap().trim())
        .collect();
    assert_eq!(messages.len(), 2);
    assert!(messages.contains(&"first") && messages.contains(&"second"));
    assert_eq!(up_to_date["behind"], 0);

    git(&["checkout", "-q", "-b", "ahead", "origin/main"], &work).await;
    commit_file(&work, "d.txt", "d", "elsewhere").await;
    git(&["push", "-q", "origin", "HEAD:main"], &work).await;
    let late: Value = get_json(&client, addr, &jwt, &route).await;
    assert_eq!(late["commits"].as_array().unwrap().len(), 2);
    assert_eq!(late["behind"], 1);

    git(&["push", "-q", "origin", "--delete", "feature"], &work).await;
    let gone: Value = get_json(&client, addr, &jwt, &route).await;
    assert_eq!(gone, Value::Null);
}
