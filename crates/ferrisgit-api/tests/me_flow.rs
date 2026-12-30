mod common;

use common::http::{create_user, get, get_json, patch, post, post_empty, put};

use common::http::login;
use sqlx::PgPool;

#[sqlx::test]
async fn me_reports_the_callers_own_id(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;
    let client = reqwest::Client::new();
    let jwt = login(&client, addr, "admin", "adminpassword123").await;

    let res: serde_json::Value = get_json(&client, addr, &jwt, "/auth/me").await;

    assert!(
        res["id"].is_string(),
        "expected a string id field, got: {res}"
    );
    assert!(!res["id"].as_str().unwrap().is_empty());
}

#[sqlx::test]
async fn me_reports_when_the_account_was_created(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;
    let client = reqwest::Client::new();
    let jwt = login(&client, addr, "admin", "adminpassword123").await;

    let res: serde_json::Value = get_json(&client, addr, &jwt, "/auth/me").await;

    let created_at = res["createdAt"].as_str().expect("a createdAt string");
    assert!(
        chrono::DateTime::parse_from_rfc3339(created_at).is_ok(),
        "expected an RFC 3339 date, got: {created_at}"
    );
}

#[sqlx::test]
async fn the_account_keeps_the_language_it_chose_until_it_follows_the_browser_again(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;
    let client = reqwest::Client::new();
    let jwt = login(&client, addr, "admin", "adminpassword123").await;

    let me: serde_json::Value = get_json(&client, addr, &jwt, "/auth/me").await;
    assert_eq!(me["language"], serde_json::Value::Null, "no choice yet");

    let res = put(
        &client,
        addr,
        &jwt,
        "/auth/me/language",
        &serde_json::json!({ "language": "it" }),
    )
    .await;
    assert_eq!(res.status(), 200);
    let saved: serde_json::Value = res.json().await.unwrap();
    assert_eq!(saved["language"], "it");
    assert_eq!(saved["username"], "admin");
    let me: serde_json::Value = get_json(&client, addr, &jwt, "/auth/me").await;
    assert_eq!(me["language"], "it");

    for unknown in ["pt", "fr-FR", ""] {
        let res = put(
            &client,
            addr,
            &jwt,
            "/auth/me/language",
            &serde_json::json!({ "language": unknown }),
        )
        .await;
        assert_eq!(res.status(), 400, "{unknown:?}");
    }
    let me: serde_json::Value = get_json(&client, addr, &jwt, "/auth/me").await;
    assert_eq!(me["language"], "it", "a refused language changes nothing");

    let res = put(
        &client,
        addr,
        &jwt,
        "/auth/me/language",
        &serde_json::json!({ "language": null }),
    )
    .await;
    assert_eq!(res.status(), 200);
    let me: serde_json::Value = get_json(&client, addr, &jwt, "/auth/me").await;
    assert_eq!(me["language"], serde_json::Value::Null);

    let anonymous = client
        .put(format!("http://{addr}/api/auth/me/language"))
        .json(&serde_json::json!({ "language": "en" }))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), 401);
}

#[sqlx::test]
async fn the_account_keeps_the_theme_it_chose(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;
    let client = reqwest::Client::new();
    let jwt = login(&client, addr, "admin", "adminpassword123").await;

    let me: serde_json::Value = get_json(&client, addr, &jwt, "/auth/me").await;
    assert_eq!(me["theme"], serde_json::Value::Null, "no choice yet");

    // The system's theme is a choice too: another device has to learn that the account went back to it.
    for theme in ["dark", "light", "system"] {
        let res = put(
            &client,
            addr,
            &jwt,
            "/auth/me/theme",
            &serde_json::json!({ "theme": theme }),
        )
        .await;
        assert_eq!(res.status(), 200);
        let saved: serde_json::Value = res.json().await.unwrap();
        assert_eq!(saved["theme"], theme);
        assert_eq!(saved["username"], "admin");

        let other_device = login(&client, addr, "admin", "adminpassword123").await;
        let me: serde_json::Value = get_json(&client, addr, &other_device, "/auth/me").await;
        assert_eq!(me["theme"], theme);
    }

    let res = put(
        &client,
        addr,
        &jwt,
        "/auth/me/theme",
        &serde_json::json!({ "theme": "sepia" }),
    )
    .await;
    assert_eq!(res.status(), 400);
    let me: serde_json::Value = get_json(&client, addr, &jwt, "/auth/me").await;
    assert_eq!(me["theme"], "system", "a refused theme changes nothing");

    let anonymous = client
        .put(format!("http://{addr}/api/auth/me/theme"))
        .json(&serde_json::json!({ "theme": "dark" }))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), 401);
}

#[sqlx::test]
async fn logout_all_ends_every_session_of_the_account_and_records_it(pool: PgPool) {
    let app = common::spawn_app(pool).await;
    let client = reqwest::Client::new();
    let this_browser = login(&client, app.addr, "admin", "adminpassword123").await;
    let other_device = login(&client, app.addr, "admin", "adminpassword123").await;
    let me: serde_json::Value = get_json(&client, app.addr, &this_browser, "/auth/me").await;

    let res = post_empty(&client, app.addr, &this_browser, "/auth/logout-all").await;
    assert_eq!(res.status(), 204);

    for (name, jwt) in [
        ("this browser", &this_browser),
        ("another device", &other_device),
    ] {
        assert_eq!(
            get(&client, app.addr, jwt, "/auth/me").await.status(),
            401,
            "the session of {name} must end"
        );
    }
    let events = sqlx::query_scalar::<_, String>(
        "SELECT event_type FROM domain_events WHERE aggregate_type = 'Security' AND aggregate_id = $1",
    )
    .bind(me["id"].as_str().unwrap())
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert!(events.contains(&"SessionsRevoked".to_string()));
}

#[sqlx::test]
async fn logout_all_needs_a_session(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;
    let res = reqwest::Client::new()
        .post(format!("http://{addr}/api/auth/logout-all"))
        .send()
        .await
        .unwrap();

    assert_eq!(res.status(), 401);
}

#[sqlx::test]
async fn an_email_another_account_has_is_a_conflict_whatever_its_case(pool: PgPool) {
    let addr = common::spawn_app(pool).await.addr;
    let client = reqwest::Client::new();
    let admin = login(&client, addr, "admin", "adminpassword123").await;
    create_user(&client, addr, &admin, "alice").await;
    let users: serde_json::Value = get_json(&client, addr, &admin, "/admin/users").await;
    let taken = users
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["username"] == "alice")
        .and_then(|user| user["email"].as_str())
        .unwrap()
        .to_string();

    for email in [taken.clone(), taken.to_uppercase()] {
        let changed = patch(
            &client,
            addr,
            &admin,
            "/auth/me",
            &serde_json::json!({ "email": email }),
        )
        .await;
        assert_eq!(changed.status(), 409, "changing to {email}");
        assert!(
            changed
                .text()
                .await
                .unwrap()
                .contains("email already in use")
        );

        let created = post(
            &client,
            addr,
            &admin,
            "/admin/users",
            &serde_json::json!({ "username": "bob", "email": email, "password": "password12345" }),
        )
        .await;
        assert_eq!(created.status(), 409, "creating with {email}");
        assert!(
            created
                .text()
                .await
                .unwrap()
                .contains("email already in use")
        );
    }

    // One's own address, written differently, is not somebody else's.
    let me: serde_json::Value = get_json(&client, addr, &admin, "/auth/me").await;
    let own = me["email"].as_str().unwrap().to_uppercase();
    let changed = patch(
        &client,
        addr,
        &admin,
        "/auth/me",
        &serde_json::json!({ "email": own }),
    )
    .await;
    assert_eq!(changed.status(), 200);
}
