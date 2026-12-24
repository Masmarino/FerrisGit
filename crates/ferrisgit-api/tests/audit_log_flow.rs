mod common;

use common::http::{Api, create_user, delete};
use reqwest::StatusCode;
use serde_json::Value;
use sqlx::PgPool;

const PATH: &str = "/admin/audit-log";

async fn fail_to_sign_in(api: &Api, username: &str) {
    let res = api
        .client
        .post(format!("http://{}/api/auth/login", api.addr))
        .json(&serde_json::json!({ "username": username, "password": "not-the-password" }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

fn types(log: &Value) -> Vec<&str> {
    log["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["type"].as_str().unwrap())
        .collect()
}

#[sqlx::test]
async fn an_administrator_reads_searches_and_filters_the_log(pool: PgPool) {
    let api = Api::start(pool).await;
    let admin = api.login("admin", common::ADMIN_PASSWORD).await;
    create_user(&api.client, api.addr, &admin, "alice").await;
    let users = api.get(&admin, "/admin/users").await;
    let alice = users
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["username"] == "alice")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    fail_to_sign_in(&api, "Alice").await;
    fail_to_sign_in(&api, "mallory").await;
    let deleted = delete(
        &api.client,
        api.addr,
        &admin,
        &format!("/admin/users/{alice}"),
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    let log = api.get(&admin, PATH).await;
    assert_eq!(
        types(&log),
        [
            "UserDeletedByAdmin",
            "LoginFailed",
            "LoginFailed",
            "LoginSucceeded"
        ]
    );
    assert_eq!(
        (&log["total"], &log["page"], &log["perPage"]),
        (&4.into(), &1.into(), &50.into())
    );
    let deletion = &log["items"][0];
    assert_eq!(deletion["actor"]["username"], "admin");
    assert_eq!(deletion["actor"]["deleted"], false);
    assert_eq!(deletion["user"]["username"], "alice");
    assert_eq!(deletion["user"]["deleted"], true);
    assert_eq!(log["items"][1]["typedUsername"], "mallory");
    assert_eq!(log["items"][1]["user"], Value::Null);
    // The account is gone, but its earlier events still say whose they were.
    assert_eq!(log["items"][2]["user"]["username"], "alice");
    assert_eq!(log["items"][2]["actor"], Value::Null);

    let found = api.get(&admin, &format!("{PATH}?q=ALICE")).await;
    assert_eq!(types(&found), ["UserDeletedByAdmin", "LoginFailed"]);
    let found = api
        .get(
            &admin,
            &format!("{PATH}?type=LoginFailed,LoginSucceeded&perPage=2&page=2"),
        )
        .await;
    assert_eq!(types(&found), ["LoginSucceeded"]);
    assert_eq!(found["total"], 3);
    let found = api
        .get(&admin, &format!("{PATH}?to=2020-01-01T00:00:00Z"))
        .await;
    assert_eq!(found["total"], 0);

    for refused in ["type=Nope", "from=yesterday", "page=0", "perPage=101"] {
        assert_eq!(
            api.get_status(&admin, &format!("{PATH}?{refused}")).await,
            StatusCode::BAD_REQUEST,
            "{refused}"
        );
    }
}

#[sqlx::test]
async fn the_export_follows_the_filters_and_defuses_formulas(pool: PgPool) {
    let api = Api::start(pool).await;
    let admin = api.login("admin", common::ADMIN_PASSWORD).await;
    fail_to_sign_in(&api, "=1+1").await;
    fail_to_sign_in(&api, "mallory").await;

    let res = common::http::get(
        &api.client,
        api.addr,
        &admin,
        &format!("{PATH}/export?type=LoginFailed"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "text/csv; charset=utf-8");
    let disposition = res.headers()["content-disposition"].to_str().unwrap();
    assert!(
        disposition.starts_with("attachment; filename=\"audit-log-"),
        "{disposition}"
    );
    let csv = res.text().await.unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 3, "{csv}");
    assert!(lines[0].starts_with("id,occurred_at,event_type,"));
    assert!(lines[1].contains(",LoginFailed,,,,,mallory,"), "{csv}");
    assert!(lines[2].contains(",'=1+1,"), "{csv}");

    assert_eq!(
        api.get_status(&admin, &format!("{PATH}/export?type=Nope"))
            .await,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test]
async fn only_an_administrator_opens_the_log(pool: PgPool) {
    let api = Api::start(pool).await;
    let admin = api.login("admin", common::ADMIN_PASSWORD).await;
    create_user(&api.client, api.addr, &admin, "alice").await;
    let alice = api.login("alice", common::USER_PASSWORD).await;

    for path in [PATH.to_string(), format!("{PATH}/export")] {
        assert_eq!(
            api.get_status(&alice, &path).await,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
        let anonymous = api
            .client
            .get(format!("http://{}/api{path}", api.addr))
            .send()
            .await
            .unwrap();
        assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
}
