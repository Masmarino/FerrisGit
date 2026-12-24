// Which language a mail is written in, and which one the application shell announces.

mod common;

use chrono::{Duration, Utc};
use common::{ADMIN_PASSWORD, Server, USER_PASSWORD, totp_code};
use serde_json::{Value, json};
use sqlx::PgPool;

/// Sends `body` as a browser whose interface is in `language` does.
async fn send_in(
    server: &Server,
    language: &str,
    session: Option<&str>,
    method: reqwest::Method,
    path: &str,
    body: Value,
) -> reqwest::Response {
    let mut request = server
        .client
        .request(method, server.url(path))
        .header("accept-language", language)
        .json(&body);
    if let Some(session) = session {
        request = request.bearer_auth(session);
    }
    request.send().await.unwrap()
}

async fn post_in(
    server: &Server,
    language: &str,
    session: Option<&str>,
    path: &str,
    body: Value,
) -> reqwest::Response {
    send_in(server, language, session, reqwest::Method::POST, path, body).await
}

/// First sign-in with an authenticator app, from an interface in `language`. Returns the session.
async fn sign_in_in(server: &Server, language: &str, username: &str, password: &str) -> String {
    let mfa_token = server.mfa_token(username, password).await;
    let enrol: Value = server
        .post(
            "/auth/mfa/setup/totp/enroll",
            json!({ "mfaToken": mfa_token }),
        )
        .await
        .json()
        .await
        .unwrap();
    let code = totp_code(enrol["secret"].as_str().unwrap());
    let confirmed = post_in(
        server,
        language,
        None,
        "/auth/mfa/setup/totp/confirm",
        json!({ "mfaToken": mfa_token, "code": code }),
    )
    .await;
    assert_eq!(confirmed.status(), 200);
    confirmed.json::<Value>().await.unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn configure_smtp(server: &Server, admin: &str) {
    let saved = send_in(
        server,
        "en",
        Some(admin),
        reqwest::Method::PUT,
        "/admin/settings/smtp",
        json!({
            "host": "smtp.example.com", "port": 587, "security": "starttls",
            "fromAddress": "noreply@example.com", "fromName": "FerrisGit"
        }),
    )
    .await;
    assert_eq!(saved.status(), 200);
}

async fn choose_language(server: &Server, session: &str, language: Option<&str>) {
    let saved = send_in(
        server,
        "en",
        Some(session),
        reqwest::Method::PUT,
        "/auth/me/language",
        json!({ "language": language }),
    )
    .await;
    assert!(saved.status().is_success(), "{}", saved.status());
}

async fn sweep_in_a_day(server: &Server) {
    let report = server
        .state
        .sweep_pending_accounts()
        .execute(Utc::now() + Duration::hours(25))
        .await
        .unwrap();
    assert_eq!(report.reminded, 1);
}

#[sqlx::test]
async fn a_registration_and_its_reminders_are_in_the_language_of_the_page(pool: PgPool) {
    let server = common::spawn_server(pool).await;
    let admin = sign_in_in(&server, "fr", "admin", ADMIN_PASSWORD).await;
    configure_smtp(&server, &admin).await;
    let opened = send_in(
        &server,
        "fr",
        Some(&admin),
        reqwest::Method::PUT,
        "/admin/settings",
        json!({ "registrationEnabled": true }),
    )
    .await;
    assert_eq!(opened.status(), 200);

    let registered = post_in(
        &server,
        "de-AT,de;q=0.9,en;q=0.5",
        None,
        "/auth/register",
        json!({ "username": "alice", "email": "alice@example.com" }),
    )
    .await;
    assert_eq!(registered.status(), 204);

    let confirmation = "Bestätigen Sie Ihre Registrierung bei FerrisGit";
    let mails = server.mailer.wait_for_subject(confirmation, 1).await;
    assert!(mails[0].html.contains(r#"<html lang="de">"#));
    // The sweep runs without a request: it goes by what the registration left.
    sweep_in_a_day(&server).await;
    server
        .mailer
        .wait_for_subject("Ihr FerrisGit-Konto ist noch nicht aktiviert", 1)
        .await;
}

#[sqlx::test]
async fn an_invitation_and_its_reminders_are_in_the_language_of_the_admin(pool: PgPool) {
    let server = common::spawn_server(pool).await;
    let admin = sign_in_in(&server, "en", "admin", ADMIN_PASSWORD).await;
    configure_smtp(&server, &admin).await;
    choose_language(&server, &admin, Some("it")).await;

    // The admin chose Italian: the browser at hand doesn't change that.
    let invited = post_in(
        &server,
        "es",
        Some(&admin),
        "/admin/users/invite",
        json!({ "email": "bob@example.com" }),
    )
    .await;
    assert!(invited.status().is_success(), "{}", invited.status());

    server
        .mailer
        .wait_for_subject("Il tuo account FerrisGit", 1)
        .await;
    sweep_in_a_day(&server).await;
    server
        .mailer
        .wait_for_subject("Il tuo account FerrisGit non è ancora attivo", 1)
        .await;
}

#[sqlx::test]
async fn an_alert_is_in_the_language_chosen_else_in_the_one_of_the_page(pool: PgPool) {
    let server = common::spawn_server(pool).await;
    server.new_user("alice").await;
    server.new_user("bob").await;

    // A new second factor is the first thing either of them gets a mail about.
    sign_in_in(&server, "es", "alice", USER_PASSWORD).await;
    let mails = server
        .mailer
        .wait_for_subject("Nuevo método de autenticación de doble factor añadido", 1)
        .await;
    assert!(mails[0].text.contains("una aplicación de autenticación"));

    let id = server.user_id("bob").await.parse().unwrap();
    server
        .state
        .users
        .set_language(id, Some(ferrisgit_domain::language::Language::French))
        .await
        .unwrap();
    sign_in_in(&server, "es", "bob", USER_PASSWORD).await;
    server
        .mailer
        .wait_for_subject("Nouvelle méthode de double authentification ajoutée", 1)
        .await;
}

#[sqlx::test]
async fn what_an_admin_does_to_an_account_is_told_in_the_language_of_its_owner(pool: PgPool) {
    let server = common::spawn_server(pool).await;
    let alice = server.new_user("alice").await;
    let bob = server.new_user("bob").await;
    let admin = sign_in_in(&server, "fr", "admin", ADMIN_PASSWORD).await;
    configure_smtp(&server, &admin).await;

    // Alice never chose a language, but last signed in in Spanish.
    sign_in_in(&server, "es", "alice", USER_PASSWORD).await;
    let reset = post_in(
        &server,
        "fr",
        Some(&admin),
        &format!("/admin/users/{alice}/reset-password"),
        json!({}),
    )
    .await;
    assert_eq!(reset.status(), 200);
    server
        .mailer
        .wait_for_subject("Se ha restablecido su contraseña de FerrisGit", 1)
        .await;

    // Bob never signed in: the admin's language is the best guess.
    let reset = post_in(
        &server,
        "fr",
        Some(&admin),
        &format!("/admin/users/{bob}/reset-password"),
        json!({}),
    )
    .await;
    assert_eq!(reset.status(), 200);
    server
        .mailer
        .wait_for_subject("Réinitialisation de votre mot de passe FerrisGit", 1)
        .await;
}

#[sqlx::test]
async fn signing_in_never_changes_the_language_an_account_chose(pool: PgPool) {
    let server = common::spawn_server(pool).await;
    server.new_user("alice").await;
    let session = sign_in_in(&server, "es", "alice", USER_PASSWORD).await;

    let me: Value = server.me(&session).await.json().await.unwrap();
    assert_eq!(me["language"], Value::Null);
}

#[sqlx::test]
async fn the_shell_announces_the_language_of_its_reader(pool: PgPool) {
    let app = common::spawn_app(pool).await;
    let page = "<!doctype html>\n<html lang=\"en\">\n<body>lang=\"en\"</body></html>";
    std::fs::write(app.static_dir.join("index.html"), page).unwrap();
    std::fs::write(app.static_dir.join("main-ABC123.js"), "const lang = 1").unwrap();
    let client = reqwest::Client::new();
    let get = |path: &str, accepted: Option<&str>| {
        let mut request = client.get(format!("http://{}{path}", app.addr));
        if let Some(accepted) = accepted {
            request = request.header("accept-language", accepted);
        }
        request.send()
    };

    for path in ["/", "/explore", "/docs/ci-cd/premiers-pas"] {
        for (accepted, expected) in [
            (Some("fr-CA,fr;q=0.9,en;q=0.8"), "fr"),
            (Some("ja,de;q=0.4"), "de"),
            (Some("ja"), "en"),
            (None, "en"),
        ] {
            let res = get(path, accepted).await.unwrap();
            assert_eq!(res.headers()["content-language"], expected, "{path}");
            assert!(
                res.headers()
                    .get_all("vary")
                    .iter()
                    .any(|vary| vary == "accept-language")
            );
            assert_eq!(res.headers()["cache-control"], "no-cache");
            assert_eq!(
                res.text().await.unwrap(),
                page.replacen("lang=\"en\"", &format!("lang=\"{expected}\""), 1),
                "{path} for {accepted:?}"
            );
        }
    }

    let asset = get("/main-ABC123.js", Some("fr")).await.unwrap();
    assert!(asset.headers().get("content-language").is_none());
    assert_eq!(asset.text().await.unwrap(), "const lang = 1");
}

/// The server replaces the language in the shell by its place in the page, so the page has to start as it expects.
#[test]
fn the_real_shell_can_be_localized() {
    let page = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../frontend/src/index.html"
    ))
    .unwrap();
    assert!(page.contains("<html lang=\"en\""));
}
