//! The REST reference in `docs/api/` and the OpenAPI description, which is worked out from the router, must list the same
//! routes: an undocumented route, or a documented one that's gone, fails here.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use ferrisgit_api::routes::api_description;
use serde_json::{Value, json};

/// Served beside the API by `lib.rs`, and so not in its description.
const ROOT_ROUTES: &[&str] = &[
    "GET /health",
    "GET /healthz",
    "GET /readyz",
    "GET /robots.txt",
];

/// Every operation of the description, with its method and path.
fn operations(description: &Value) -> Vec<(String, &Value)> {
    description["paths"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(path, methods)| {
            methods
                .as_object()
                .unwrap()
                .iter()
                .map(move |(method, operation)| {
                    (format!("{} {path}", method.to_uppercase()), operation)
                })
        })
        .collect()
}

/// `METHOD /path` for every heading of that form in the reference, the wildcard of `{*path}` left out as in the
/// description.
fn documented_routes(markdown: &str) -> Vec<String> {
    markdown
        .lines()
        .filter_map(|line| line.strip_prefix("### `")?.strip_suffix('`'))
        .filter(|heading| heading.contains(' '))
        .map(|heading| heading.replace("{*", "{"))
        .collect()
}

fn reference() -> BTreeSet<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/api");
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .flat_map(|path| documented_routes(&fs::read_to_string(path).unwrap()))
        .collect()
}

#[test]
fn the_api_reference_and_the_router_list_the_same_routes() {
    let description = api_description();
    let served: BTreeSet<String> = operations(&description)
        .into_iter()
        .map(|(route, _)| route)
        .chain(ROOT_ROUTES.iter().map(ToString::to_string))
        .collect();
    let documented = reference();

    let undocumented: Vec<_> = served.difference(&documented).cloned().collect();
    let unknown: Vec<_> = documented.difference(&served).cloned().collect();

    assert!(
        undocumented.is_empty(),
        "routes missing from docs/api (add a `### `METHOD path`` heading):\n{}",
        undocumented.join("\n")
    );
    assert!(
        unknown.is_empty(),
        "docs/api documents routes the router does not declare:\n{}",
        unknown.join("\n")
    );
}

/// A new route is refused to access tokens until it is given a scope, which is safe but easy to forget. This makes that
/// a decision: give it a scope in `token_scopes.rs`, or add it here.
const SESSION_ONLY: &[&str] = &[
    "GET /api/access-tokens",
    "POST /api/access-tokens",
    "DELETE /api/access-tokens/{id}",
    // What these create, an account or a runner, would outlive the token.
    "POST /api/admin/runners",
    "POST /api/admin/users",
    "POST /api/admin/users/invite",
    "POST /api/admin/users/{id}/invitation",
    "POST /api/admin/users/{id}/reset-password",
    "PUT /api/admin/users/{id}/admin",
    "POST /api/groups/{id}/runner-registration-token",
    "POST /api/groups/{id}/runners",
    "POST /api/repositories/{repository_id}/runner-registration-token",
    "POST /api/repositories/{repository_id}/runners",
    "GET /api/auth/device/{user_code}",
    "POST /api/auth/device/{user_code}/approve",
    "POST /api/auth/device/{user_code}/deny",
    "POST /api/auth/device/{user_code}/passkey",
    "POST /api/auth/logout-all",
    "PATCH /api/auth/me",
    "PUT /api/auth/me/language",
    "POST /api/auth/me/password",
    "PUT /api/auth/me/theme",
    "GET /api/me/mfa",
    "POST /api/me/mfa/backup-codes/regenerate",
    "POST /api/me/mfa/passkeys/register/finish",
    "POST /api/me/mfa/passkeys/register/start",
    "POST /api/me/mfa/passkeys/{id}/delete",
    "POST /api/me/mfa/totp/confirm",
    "POST /api/me/mfa/totp/disable",
    "POST /api/me/mfa/totp/enroll",
    "DELETE /api/me/runner-registration-token",
    "POST /api/me/runner-registration-token",
    "GET /api/me/runners",
    "POST /api/me/runners",
    "DELETE /api/me/runners/{id}",
    "PATCH /api/me/runners/{id}",
    "GET /api/tokens",
    "POST /api/tokens",
    "DELETE /api/tokens/{id}",
];

#[test]
fn every_route_of_an_account_is_scoped_or_knowingly_kept_from_tokens() {
    let description = api_description();
    let kept: BTreeSet<String> = operations(&description)
        .into_iter()
        .filter(|(_, operation)| operation["security"] == json!([{ "session": [] }]))
        .map(|(route, _)| route)
        .collect();
    let recorded: BTreeSet<String> = SESSION_ONLY.iter().map(ToString::to_string).collect();

    let undecided: Vec<_> = kept.difference(&recorded).collect();
    let open: Vec<_> = recorded.difference(&kept).collect();

    assert!(
        undecided.is_empty(),
        "routes tokens can't reach, with no decision recorded: {undecided:?}"
    );
    assert!(
        open.is_empty(),
        "gone, or open to tokens although SESSION_ONLY says otherwise: {open:?}"
    );
}

#[test]
fn the_heading_extraction_reads_the_method_and_the_path() {
    let markdown = "# Titre\n\n### `GET /api/x/{id}/{*path}`\n\ntexte\n\n### `POST /api/x`\n\n### `mot`\n\n## Autre\n";

    assert_eq!(
        documented_routes(markdown),
        vec!["GET /api/x/{id}/{path}", "POST /api/x"]
    );
}
