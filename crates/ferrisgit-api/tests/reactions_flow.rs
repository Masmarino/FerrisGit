//! Reactions to issues, merge requests and their comments: who can leave one, and what the page reads back.

mod common;

use common::http::{Api, create_user};
use common::{ADMIN_PASSWORD, USER_PASSWORD};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn react(api: &Api, jwt: &str, method: Method, path: &str) -> (StatusCode, Value) {
    let url = format!("http://{}/api{path}", api.addr);
    let request = api.client.request(method, url).bearer_auth(jwt);
    let response = request.send().await.unwrap();
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

/// `comment`, `name` and the usernames of each group.
fn summary(reactions: &Value) -> Vec<(Option<&str>, &str, Vec<&str>)> {
    reactions
        .as_array()
        .unwrap()
        .iter()
        .map(|reaction| {
            (
                reaction["commentId"].as_str(),
                reaction["name"].as_str().unwrap(),
                reaction["users"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|user| user["username"].as_str().unwrap())
                    .collect(),
            )
        })
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn readers_react_to_an_issue_and_its_comments(pool: PgPool) {
    let api = Api::start(pool.clone()).await;
    let admin = api.login("admin", ADMIN_PASSWORD).await;
    create_user(&api.client, api.addr, &admin, "ana").await;
    let ana = api.login("ana", USER_PASSWORD).await;
    let body = json!({ "name": "hello", "visibility": "public" });
    let repository = api.post(&admin, "/repositories", body).await;
    let issues = format!(
        "/repositories/{}/issues",
        repository["id"].as_str().unwrap()
    );
    let mut comments = Vec::new();
    for title in ["One", "Two"] {
        let issue = json!({ "title": title, "description": "" });
        let number = api.post(&admin, &issues, issue).await["number"].clone();
        let path = format!("{issues}/{number}/comments");
        let comment = api
            .post(&admin, &path, json!({ "body": "A comment" }))
            .await;
        comments.push(comment["id"].as_str().unwrap().to_string());
    }
    let (first, second) = (comments[0].as_str(), comments[1].as_str());

    for (jwt, path) in [
        (&admin, format!("{issues}/1/reactions/rocket")),
        (&ana, format!("{issues}/1/reactions/thumbs_up")),
        (&ana, format!("{issues}/1/reactions/rocket")),
        (&ana, format!("{issues}/1/reactions/rocket")),
        (&ana, format!("{issues}/1/comments/{first}/reactions/heart")),
        (&ana, format!("{issues}/2/reactions/eyes")),
    ] {
        let (status, _) = react(&api, jwt, Method::PUT, &path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
    }

    let reactions = api.get(&ana, &format!("{issues}/1/reactions")).await;
    assert_eq!(
        summary(&reactions),
        [
            (None, "thumbs_up", vec!["ana"]),
            (Some(first), "heart", vec!["ana"]),
            (None, "rocket", vec!["admin", "ana"]),
        ]
    );
    assert_eq!(reactions[0]["emoji"], "👍");

    let path = format!("{issues}/1/reactions/rocket");
    let (status, left) = react(&api, &ana, Method::DELETE, &path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(summary(&left)[2], (None, "rocket", vec!["admin"]));

    for (path, expected) in [
        (format!("{issues}/1/reactions/poo"), StatusCode::BAD_REQUEST),
        (format!("{issues}/9/reactions/heart"), StatusCode::NOT_FOUND),
        (
            format!("{issues}/1/comments/{second}/reactions/heart"),
            StatusCode::NOT_FOUND,
        ),
    ] {
        let (status, _) = react(&api, &ana, Method::PUT, &path).await;
        assert_eq!(status, expected, "{path}");
    }

    sqlx::query("UPDATE repositories SET visibility = 'private'")
        .execute(&pool)
        .await
        .unwrap();
    let (status, _) = react(
        &api,
        &ana,
        Method::PUT,
        &format!("{issues}/1/reactions/eyes"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
