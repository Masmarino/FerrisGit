// What opens an account for good (Git token, API token, personal runner) or decides where its reset links go (e-mail)
// asks for the password again, tells the owner, is audited, and doesn't survive a reset by an administrator.

mod common;

use std::time::{Duration, Instant};

use common::{ADMIN_PASSWORD, Enrolled, Server, USER_PASSWORD, assert_error, spawn_server};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

async fn alice(server: &Server) -> Enrolled {
    server.create_user("alice", "alice@example.com").await;
    server.first_setup_with_totp("alice", USER_PASSWORD).await
}

const LASTING: [&str; 4] = [
    "/tokens",
    "/access-tokens",
    "/me/runners",
    "/me/runner-registration-token",
];

fn body(password: Option<&str>) -> Value {
    let mut body = json!({ "name": "laptop", "scopes": ["issues:read"], "expiresInDays": 30 });
    if let Some(password) = password {
        body["currentPassword"] = json!(password);
    }
    body
}

async fn count(server: &Server, table: &str, user_id: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM {table} WHERE user_id = $1"
    )))
    .bind(user_id.parse::<uuid::Uuid>().unwrap())
    .fetch_one(&server.pool)
    .await
    .unwrap()
}

/// Notices leave on a task of their own.
async fn expect_mails(server: &Server, subject: &str, expected: usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let sent = server.mailer.delivered();
        let found = sent
            .iter()
            .filter(|mail| mail.to == "alice@example.com" && mail.subject == subject)
            .count();
        if found == expected {
            return;
        }
        assert!(Instant::now() < deadline, "{found} mails: {subject}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_session_alone_creates_no_lasting_access(pool: PgPool) {
    let server = spawn_server(pool).await;
    let alice = alice(&server).await;

    for path in LASTING {
        let without = server.post_as(&alice.session, path, body(None)).await;
        assert_error(without, 400, "currentPassword is required").await;
        let wrong = server
            .post_as(&alice.session, path, body(Some("not-the-password")))
            .await;
        assert_error(wrong, 400, "current password is incorrect").await;
        let right = server
            .post_as(&alice.session, path, body(Some(USER_PASSWORD)))
            .await;
        assert!(right.status().is_success(), "{path}: {}", right.status());
    }

    let events = server.security_events_of(&alice.id).await;
    for expected in ["GitTokenCreated", "AccessTokenCreated"] {
        assert!(events.iter().any(|event| event == expected), "{events:?}");
    }
    let runners: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM domain_events WHERE event_type = 'RunnerRegistered' AND payload->>'user_id' = $1",
    )
    .bind(&alice.id)
    .fetch_one(&server.pool)
    .await
    .unwrap();
    assert_eq!(runners, 1);
    expect_mails(&server, "New access to your FerrisGit account", 3).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reset_by_an_administrator_revokes_what_was_left_behind(pool: PgPool) {
    let server = spawn_server(pool).await;
    let admin = server.first_setup_with_totp("admin", ADMIN_PASSWORD).await;
    for reset in ["mfa", "password"] {
        let name = format!("user-{reset}");
        server
            .create_user(&name, &format!("{name}@example.com"))
            .await;
        let Enrolled { id, session, .. } = server.first_setup_with_totp(&name, USER_PASSWORD).await;
        for path in LASTING {
            let created = server
                .post_as(&session, path, body(Some(USER_PASSWORD)))
                .await;
            assert!(
                created.status().is_success(),
                "{path}: {}",
                created.status()
            );
        }

        let done = if reset == "mfa" {
            server.admin_reset(&admin.session, &id).await
        } else {
            let path = format!("/admin/users/{id}/reset-password");
            server.post_as(&admin.session, &path, json!({})).await
        };
        assert!(done.status().is_success(), "{reset}: {}", done.status());

        for table in ["api_tokens", "access_tokens", "runners"] {
            assert_eq!(count(&server, table, &id).await, 0, "{reset}: {table}");
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn changing_the_address_takes_the_password_and_tells_the_former_one(pool: PgPool) {
    let server = spawn_server(pool).await;
    let alice = alice(&server).await;
    let change = async |body: Value| {
        server
            .client
            .patch(server.url("/auth/me"))
            .bearer_auth(&alice.session)
            .json(&body)
            .send()
            .await
            .unwrap()
    };

    let without = change(json!({ "email": "new@example.com" })).await;
    assert_error(without, 400, "currentPassword is required").await;
    let invalid = change(json!({ "email": "new@host", "currentPassword": USER_PASSWORD })).await;
    assert_error(invalid, 400, "email is not a valid address").await;
    let changed =
        change(json!({ "email": "new@example.com", "currentPassword": USER_PASSWORD })).await;
    assert_eq!(changed.status(), StatusCode::OK);

    let events = server.security_events_of(&alice.id).await;
    assert!(
        events.iter().any(|event| event == "EmailChanged"),
        "{events:?}"
    );
    let subject = "The e-mail address of your FerrisGit account was changed";
    expect_mails(&server, subject, 1).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn failing_the_second_factor_warns_the_owner_once_and_leaves_them_their_settings(
    pool: PgPool,
) {
    let server = spawn_server(pool).await;
    let alice = alice(&server).await;
    let mfa_token = server.mfa_token("alice", USER_PASSWORD).await;

    let mut last = StatusCode::OK;
    for _ in 0..13 {
        last = server
            .post(
                "/auth/mfa/verify",
                json!({ "mfaToken": mfa_token, "backupCode": "wrong-code" }),
            )
            .await
            .status();
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);

    let created = server
        .post_as(&alice.session, "/tokens", body(Some(USER_PASSWORD)))
        .await;
    assert_eq!(created.status(), StatusCode::OK);
    let subject = "Attempts to sign in to your FerrisGit account";
    expect_mails(&server, subject, 1).await;
}
