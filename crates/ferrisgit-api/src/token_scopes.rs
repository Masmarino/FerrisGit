//! What an API token needs for each route. Routes are named by their template (`MatchedPath`), so a repository called
//! `issues` can't change which rule applies. Anything this table doesn't name is refused to tokens: a new route stays
//! session-only until it is given a scope here.

use axum::http::Method;
use ferrisgit_domain::access_token::{ScopeArea, ScopeLevel, TokenScope};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenAccess {
    /// Says who the token belongs to or what the instance allows, nothing more.
    AnyToken,
    /// Every one of these. More than one for a route whose answer spans several areas.
    Requires(Vec<TokenScope>),
    SessionOnly,
}

fn scoped(area: ScopeArea, level: ScopeLevel) -> TokenAccess {
    TokenAccess::Requires(vec![TokenScope::new(area, level)])
}

fn level_of(method: &Method) -> ScopeLevel {
    if method == Method::GET || method == Method::HEAD {
        ScopeLevel::Read
    } else {
        ScopeLevel::Write
    }
}

/// `template` is the matched route with its `/api` prefix.
pub fn required_access(method: &Method, template: &str) -> TokenAccess {
    let Some(path) = template.strip_prefix("/api/") else {
        return TokenAccess::SessionOnly;
    };
    let segments: Vec<&str> = path.split('/').collect();
    let level = level_of(method);

    match segments.as_slice() {
        ["auth", "me"] if method == Method::GET => TokenAccess::AnyToken,
        ["settings", "public"] => TokenAccess::AnyToken,

        // What they create outlives the token: an account, a link that sets a password, a runner.
        ["admin", "users" | "runners", ..] if method == Method::POST => TokenAccess::SessionOnly,
        ["admin", "users", _, "admin"] => TokenAccess::SessionOnly,
        ["admin", ..] => scoped(ScopeArea::Admin, level),

        // Their answers mix repositories, issues and merge requests, so a token must be able to read all three.
        ["search"] | ["dashboard", ..] | ["notifications", ..] => TokenAccess::Requires(vec![
            TokenScope::new(ScopeArea::Repositories, level),
            TokenScope::new(ScopeArea::Issues, level),
            TokenScope::new(ScopeArea::MergeRequests, level),
        ]),

        ["resolve", ..] => scoped(ScopeArea::Repositories, level),

        // These write to a branch, as a push does.
        ["merge-requests", _, "merge"]
        | ["merge-requests", _, "comments", _, "apply-suggestion"] => TokenAccess::Requires(vec![
            TokenScope::new(ScopeArea::MergeRequests, ScopeLevel::Write),
            TokenScope::new(ScopeArea::Repositories, ScopeLevel::Write),
        ]),
        ["merge-requests", ..] => scoped(ScopeArea::MergeRequests, level),
        ["pipelines", ..] => scoped(ScopeArea::Pipelines, level),
        // These two only compute from their body: they are POSTs that change nothing.
        ["pipeline-definitions", ..] => scoped(ScopeArea::Pipelines, ScopeLevel::Read),
        ["labels", ..] | ["milestones", ..] => scoped(ScopeArea::Issues, level),

        [
            "groups",
            _,
            area @ ("runners" | "runner-registration-token"),
            ..,
        ] => runners_access(method, area),
        [
            "groups",
            _,
            "labels" | "milestones" | "issue-types" | "issue-type-scheme",
            ..,
        ] => scoped(ScopeArea::Issues, level),
        ["groups", ..] => scoped(ScopeArea::Repositories, level),

        // Commits to a new branch and opens a merge request on it, whatever the route is called.
        ["repositories", _, "pipeline-definition", "proposal"] => TokenAccess::Requires(vec![
            TokenScope::new(ScopeArea::Pipelines, ScopeLevel::Write),
            TokenScope::new(ScopeArea::Repositories, ScopeLevel::Write),
            TokenScope::new(ScopeArea::MergeRequests, ScopeLevel::Write),
        ]),

        ["repositories", id, area, ..] if id.starts_with('{') => {
            repository_area(method, area, level)
        }
        ["repositories", ..] => scoped(ScopeArea::Repositories, level),

        _ => TokenAccess::SessionOnly,
    }
}

/// A runner reads the code and receives the variables of what it serves: changing one takes both scopes. Its token never
/// expires, so adding one, or the registration token that adds them, stays with sessions.
fn runners_access(method: &Method, area: &str) -> TokenAccess {
    if method == Method::POST && area != "runner-settings" {
        return TokenAccess::SessionOnly;
    }
    match level_of(method) {
        ScopeLevel::Read => scoped(ScopeArea::Pipelines, ScopeLevel::Read),
        ScopeLevel::Write => TokenAccess::Requires(vec![
            TokenScope::new(ScopeArea::Pipelines, ScopeLevel::Write),
            TokenScope::new(ScopeArea::Repositories, ScopeLevel::Write),
        ]),
    }
}

fn repository_area(method: &Method, area: &str, level: ScopeLevel) -> TokenAccess {
    match area {
        "issues" | "issue-types" | "issue-type-scheme" | "labels" | "milestones" => {
            scoped(ScopeArea::Issues, level)
        }
        "merge-requests" => scoped(ScopeArea::MergeRequests, level),
        "pipelines"
        | "pipeline-definition"
        | "pipeline-schedules"
        | "ci-variables"
        | "ci-secrets"
        | "findings" => scoped(ScopeArea::Pipelines, level),
        "releases" | "tags" => scoped(ScopeArea::Releases, level),
        "runners" | "runner-registration-token" | "runner-settings" => runners_access(method, area),
        // A webhook's URL often carries a secret, and its deliveries hold whole payloads.
        "webhooks" => scoped(ScopeArea::Repositories, ScopeLevel::Write),
        // A mirror pushes with stored credentials, to a server outside: reading them is managing them.
        "push-mirrors" => scoped(ScopeArea::Repositories, ScopeLevel::Write),
        _ => scoped(ScopeArea::Repositories, level),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(value: &str) -> TokenAccess {
        TokenAccess::Requires(vec![value.parse().unwrap()])
    }

    fn get(template: &str) -> TokenAccess {
        required_access(&Method::GET, template)
    }

    fn post(template: &str) -> TokenAccess {
        required_access(&Method::POST, template)
    }

    #[test]
    fn a_route_nobody_listed_is_refused_to_tokens() {
        assert_eq!(get("/api/something-new"), TokenAccess::SessionOnly);
        assert_eq!(post("/api/something-new/{id}"), TokenAccess::SessionOnly);
        assert_eq!(get("/not-the-api"), TokenAccess::SessionOnly);
    }

    #[test]
    fn what_manages_credentials_or_the_account_stays_with_sessions() {
        for template in [
            "/api/tokens",
            "/api/tokens/{id}",
            "/api/access-tokens",
            "/api/access-tokens/{id}",
            "/api/auth/device/{user_code}",
            "/api/auth/device/{user_code}/approve",
            "/api/auth/device/{user_code}/passkey",
            "/api/auth/device/{user_code}/deny",
            "/api/auth/me/password",
            "/api/auth/me/language",
            "/api/auth/me/theme",
            "/api/auth/logout-all",
            "/api/me/mfa",
            "/api/me/mfa/totp/disable",
            "/api/me/mfa/passkeys/{id}/delete",
        ] {
            assert_eq!(get(template), TokenAccess::SessionOnly, "GET {template}");
            assert_eq!(post(template), TokenAccess::SessionOnly, "POST {template}");
        }
    }

    #[test]
    fn a_token_changes_a_runner_but_adds_none() {
        for template in [
            "/api/repositories/{repository_id}/runners",
            "/api/repositories/{repository_id}/runner-registration-token",
            "/api/repositories/{repository_id}/runner-settings",
            "/api/groups/{id}/runners",
            "/api/groups/{id}/runner-registration-token",
        ] {
            assert_eq!(get(template), scope("pipelines:read"), "GET {template}");
            let write = TokenAccess::Requires(vec![
                "pipelines:write".parse().unwrap(),
                "repositories:write".parse().unwrap(),
            ]);
            for method in [Method::PUT, Method::PATCH, Method::DELETE] {
                assert_eq!(
                    required_access(&method, template),
                    write,
                    "{method} {template}"
                );
            }
            if !template.ends_with("runner-settings") {
                assert_eq!(post(template), TokenAccess::SessionOnly, "POST {template}");
            }
        }
        assert_eq!(post("/api/me/runners"), TokenAccess::SessionOnly);
    }

    #[test]
    fn an_administrators_token_creates_nothing_that_outlives_it() {
        for template in [
            "/api/admin/users",
            "/api/admin/users/invite",
            "/api/admin/users/{id}/invitation",
            "/api/admin/users/{id}/reset-password",
            "/api/admin/runners",
        ] {
            assert_eq!(post(template), TokenAccess::SessionOnly, "POST {template}");
        }
        assert_eq!(
            required_access(&Method::PUT, "/api/admin/users/{id}/admin"),
            TokenAccess::SessionOnly
        );
        assert_eq!(
            required_access(&Method::DELETE, "/api/admin/users/{id}"),
            scope("admin:write")
        );
    }

    #[test]
    fn identity_is_readable_by_any_token_but_not_writable() {
        assert_eq!(get("/api/auth/me"), TokenAccess::AnyToken);
        assert_eq!(
            required_access(&Method::PATCH, "/api/auth/me"),
            TokenAccess::SessionOnly
        );
    }

    #[test]
    fn reading_and_writing_ask_for_different_levels() {
        let template = "/api/repositories/{repository_id}/issues";
        assert_eq!(get(template), scope("issues:read"));
        assert_eq!(
            required_access(&Method::HEAD, template),
            scope("issues:read")
        );
        assert_eq!(post(template), scope("issues:write"));
        assert_eq!(
            required_access(&Method::DELETE, template),
            scope("issues:write")
        );
    }

    #[test]
    fn changing_who_receives_a_variable_takes_the_scope_that_replaces_it() {
        let template = "/api/repositories/{repository_id}/ci-variables";
        assert_ne!(post(template), get(template));
        assert_eq!(
            required_access(&Method::PATCH, &format!("{template}/{{id}}")),
            post(template)
        );
    }

    #[test]
    fn what_writes_to_a_branch_takes_the_scope_of_a_push() {
        for template in [
            "/api/merge-requests/{id}/merge",
            "/api/merge-requests/{id}/comments/{comment_id}/apply-suggestion",
        ] {
            let TokenAccess::Requires(scopes) = post(template) else {
                panic!("{template} must be scoped");
            };
            let scopes: Vec<String> = scopes.iter().map(ToString::to_string).collect();
            assert_eq!(scopes, ["merge-requests:write", "repositories:write"]);
        }
        assert_eq!(
            post("/api/merge-requests/{id}/comments"),
            scope("merge-requests:write")
        );
    }

    #[test]
    fn each_area_of_a_repository_has_its_own_scope() {
        for (template, expected) in [
            ("/api/repositories", "repositories:read"),
            ("/api/repositories/{owner}/{name}", "repositories:read"),
            (
                "/api/repositories/{owner}/{name}/commits",
                "repositories:read",
            ),
            ("/api/repositories/by-id/{id}", "repositories:read"),
            (
                "/api/repositories/by-id/{id}/tree/{ref}",
                "repositories:read",
            ),
            (
                "/api/repositories/{repository_id}/branches",
                "repositories:read",
            ),
            (
                "/api/repositories/{repository_id}/collaborators",
                "repositories:read",
            ),
            ("/api/resolve/{*path}", "repositories:read"),
            ("/api/groups/{id}/children", "repositories:read"),
            (
                "/api/repositories/{repository_id}/issues/{number}",
                "issues:read",
            ),
            ("/api/repositories/{repository_id}/labels", "issues:read"),
            (
                "/api/repositories/{repository_id}/milestones",
                "issues:read",
            ),
            ("/api/groups/{group_id}/labels", "issues:read"),
            ("/api/groups/{group_id}/issue-types", "issues:read"),
            (
                "/api/repositories/{repository_id}/issue-type-scheme",
                "issues:read",
            ),
            ("/api/labels/{id}", "issues:read"),
            (
                "/api/repositories/{repository_id}/merge-requests",
                "merge-requests:read",
            ),
            ("/api/merge-requests/{id}/diff", "merge-requests:read"),
            (
                "/api/repositories/{repository_id}/pipelines",
                "pipelines:read",
            ),
            (
                "/api/repositories/{repository_id}/ci-variables",
                "pipelines:read",
            ),
            (
                "/api/repositories/{repository_id}/pipeline-schedules",
                "pipelines:read",
            ),
            (
                "/api/repositories/{repository_id}/ci-secrets",
                "pipelines:read",
            ),
            (
                "/api/repositories/{repository_id}/ci-secrets/{key}",
                "pipelines:read",
            ),
            ("/api/pipelines/{id}", "pipelines:read"),
            (
                "/api/repositories/{repository_id}/findings",
                "pipelines:read",
            ),
            (
                "/api/repositories/{repository_id}/releases/{tag_name}",
                "releases:read",
            ),
            ("/api/repositories/{repository_id}/tags", "releases:read"),
            ("/api/admin/users", "admin:read"),
            ("/api/admin/audit-log/export", "admin:read"),
            ("/api/admin/settings/smtp", "admin:read"),
        ] {
            assert_eq!(get(template), scope(expected), "{template}");
        }
    }

    #[test]
    fn a_webhook_needs_write_even_to_read_it() {
        assert_eq!(
            get("/api/repositories/{repository_id}/webhooks"),
            scope("repositories:write")
        );
    }

    #[test]
    fn a_push_mirror_needs_write_even_to_read_it() {
        assert_eq!(
            get("/api/repositories/{repository_id}/push-mirrors"),
            scope("repositories:write")
        );
        assert_eq!(
            post("/api/repositories/{repository_id}/push-mirrors/{id}/sync"),
            scope("repositories:write")
        );
    }

    #[test]
    fn a_post_that_only_computes_is_a_read() {
        assert_eq!(
            post("/api/pipeline-definitions/parse"),
            scope("pipelines:read")
        );
    }

    #[test]
    fn a_proposal_needs_write_on_everything_it_touches() {
        let TokenAccess::Requires(scopes) =
            post("/api/repositories/{repository_id}/pipeline-definition/proposal")
        else {
            panic!("a proposal must be scoped");
        };
        assert_eq!(scopes.len(), 3);
        assert!(scopes.iter().all(|s| s.level == ScopeLevel::Write));
    }

    #[test]
    fn what_spans_several_areas_needs_all_of_them() {
        let TokenAccess::Requires(scopes) = get("/api/search") else {
            panic!("search must be scoped");
        };
        assert_eq!(scopes.len(), 3);
    }
}
