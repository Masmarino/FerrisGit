use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use ferrisgit_application::use_cases::authenticate_git_request::{
    AuthenticateGitRequestUseCase, GitAccess,
};
use ferrisgit_application::use_cases::create_pipeline::pipelines_of_push;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::merge_request::MergeRequestStatus;
use ferrisgit_domain::wiki::{NewWiki, wiki_disk_path_for};
use ferrisgit_infrastructure::git_backend::SmartHttpRequest;
use ferrisgit_infrastructure::git_receive_pack::{is_push_probe, parse_commands, refusal_response};
use futures_util::StreamExt;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

use crate::git_auth::parse_basic_auth;
use crate::state::AppState;

/// There has to be at least one segment (owner or group) before the `.git` one.
fn find_git_segment(segments: &[&str]) -> Option<usize> {
    let idx = segments.iter().position(|s| s.ends_with(".git"))?;
    (idx > 0).then_some(idx)
}

pub fn is_git_request_path(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    find_git_segment(&segments).is_some()
}

/// The four requests of the Git protocol. Anything else is a 404: the older protocol that fetches a repository file by file
/// would show the refs that are hidden, and `git http-backend` must never read a request differently from the checks made
/// here. The discovery of a push counts as a write, so anonymous users can't read it on public repos.
fn classify_access(method: &Method, rest: &str, query_string: &str) -> Option<GitAccess> {
    match (method, rest, query_string) {
        (&Method::GET, "info/refs", "service=git-upload-pack") => Some(GitAccess::Read),
        (&Method::GET, "info/refs", "service=git-receive-pack") => Some(GitAccess::Write),
        (&Method::POST, UPLOAD_PACK, _) => Some(GitAccess::Read),
        (&Method::POST, RECEIVE_PACK, _) => Some(GitAccess::Write),
        _ => None,
    }
}

const UPLOAD_PACK: &str = "git-upload-pack";
const RECEIVE_PACK: &str = "git-receive-pack";

/// The admin's `max_push_size_mb`, within what the server accepts to hold in memory.
fn push_limit(max_push_size_mb: i32) -> usize {
    (max_push_size_mb.max(0) as usize).min(MAX_BUFFERED_GIT_BODY_MB) * 1024 * 1024
}

/// Reads a body of at most `limit` bytes. One that stops coming is given up, so that it doesn't keep its place.
async fn read_body(body: Body, limit: usize, time: Duration) -> Result<Bytes, StatusCode> {
    let read = async {
        let mut chunks = body.into_data_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = tokio::time::timeout(BODY_IDLE_TIMEOUT, chunks.next())
            .await
            .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        {
            let chunk = chunk.map_err(|_| StatusCode::BAD_REQUEST)?;
            if bytes.len() + chunk.len() > limit {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Bytes::from(bytes))
    };
    tokio::time::timeout(time, read)
        .await
        .unwrap_or(Err(StatusCode::REQUEST_TIMEOUT))
}

/// A place in `places`, or a 503 when none is free for a while.
async fn take_place(places: &Arc<Semaphore>) -> Result<OwnedSemaphorePermit, Response> {
    match tokio::time::timeout(PLACE_TIMEOUT, places.clone().acquire_owned()).await {
        Ok(Ok(place)) => Ok(place),
        _ => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            [(axum::http::header::RETRY_AFTER, "30")],
            "too many Git requests at once, try again later",
        )
            .into_response()),
    }
}

fn should_trigger_pipeline_creation(access: &GitAccess, rest: &str, status: u16) -> bool {
    matches!(access, GitAccess::Write) && rest.ends_with("git-receive-pack") && status == 200
}

/// A push of every tag of a repository must not flood the runners, nor keep `git push` waiting for long.
const MAX_PIPELINES_PER_PUSH: usize = 20;

/// One pipeline per branch or tag the push moved. Awaited before the git response goes out so a client that pushes and
/// lists pipelines right away sees the new ones. The price is a slightly slower `git push`. Failures are logged and
/// swallowed.
async fn trigger_pipeline_creation(
    state: &AppState,
    repo: &ferrisgit_domain::repository::Repository,
    triggered_by: Uuid,
    body: &[u8],
) {
    let updates = match parse_commands(body) {
        Ok(commands) => commands.updates,
        // Not worth more than a debug line: git sends a request with no command to probe the server before a large push.
        Err(err) => {
            tracing::debug!(error = %err, repository_id = %repo.id, "a push with no readable command creates no pipeline");
            return;
        }
    };
    let refs = tokio::try_join!(
        state.branch_reader.list_branches(&repo.disk_path),
        state.tags.list_tags(&repo.disk_path),
    );
    let (branches, tags) = match refs {
        Ok(refs) => refs,
        Err(err) => {
            tracing::error!(error = %err, repository_id = %repo.id, "failed to read the refs of a repository after a push");
            return;
        }
    };
    super::push_mirrors::mirror_after_refs_moved(
        state,
        repo.id,
        updates.iter().map(|u| u.ref_name.clone()).collect(),
    );
    let mut pushed = pipelines_of_push(&updates, &branches, &tags);
    if pushed.len() > MAX_PIPELINES_PER_PUSH {
        tracing::warn!(repository_id = %repo.id, refs = pushed.len(), "a push moved more refs than get a pipeline");
        pushed.truncate(MAX_PIPELINES_PER_PUSH);
    }

    let use_case = state.create_pipeline();
    for pipeline in pushed {
        let commit_sha = pipeline.commit_sha;
        if let Err(err) = use_case
            .execute(
                repo.id,
                &repo.disk_path,
                &commit_sha,
                triggered_by,
                pipeline.trigger,
            )
            .await
        {
            tracing::error!(error = %err, repository_id = %repo.id, commit_sha, "failed to create pipeline after push");
        }
    }
}

/// The push RPC itself, as opposed to its `info/refs` advertisement.
fn is_receive_pack_rpc(access: &GitAccess, rest: &str) -> bool {
    matches!(access, GitAccess::Write) && rest == "git-receive-pack"
}

/// Checks a push against the repository's protected branches before `git http-backend` sees it, and answers in its
/// place when the push is refused: every ref is reported `ng`, with the reason, so `git push` prints why. `None` lets
/// the push through. A push whose commands can't be read is refused outright while the repository protects a branch,
/// since there is no telling what it would move. The probe that comes before a large push moves nothing and passes:
/// refusing it would refuse the push behind it, whichever branch that one updates.
async fn refuse_protected_branch_updates(
    state: &AppState,
    repo: &ferrisgit_domain::repository::Repository,
    pusher_id: Option<Uuid>,
    body: &[u8],
) -> Option<Response> {
    if is_push_probe(body) {
        return None;
    }
    let forbidden = |message: String| Some((StatusCode::FORBIDDEN, message).into_response());
    let commands = match parse_commands(body) {
        Ok(commands) => commands,
        Err(err) => {
            return match state.protected_branches.list(repo.id).await {
                Ok(rules) if rules.is_empty() => None,
                Ok(_) => forbidden(format!(
                    "this repository has protected branches and the push could not be checked: {err}"
                )),
                Err(err) => {
                    tracing::error!(error = %err, repository_id = %repo.id, "failed to read the protected branches of a repository");
                    Some(StatusCode::INTERNAL_SERVER_ERROR.into_response())
                }
            };
        }
    };
    // Only a user token pushes: runner tokens are refused before this point.
    let pusher_id = pusher_id?;
    let refusals = match state
        .protected_branches
        .refused_updates(repo, pusher_id, &commands.updates)
        .await
    {
        Ok(refusals) => refusals,
        Err(err) => {
            tracing::error!(error = %err, repository_id = %repo.id, "failed to check a push against the protected branches");
            return Some(StatusCode::INTERNAL_SERVER_ERROR.into_response());
        }
    };
    if refusals.is_empty() {
        return None;
    }
    if !commands.wants_report_status() {
        let reasons: Vec<&str> = refusals.iter().map(|r| r.reason.as_str()).collect();
        return forbidden(reasons.join("\n"));
    }
    let response = Response::builder()
        .status(StatusCode::OK)
        .header(
            axum::http::header::CONTENT_TYPE,
            "application/x-git-receive-pack-result",
        )
        .header(axum::http::header::CACHE_CONTROL, "no-cache")
        .body(axum::body::Body::from(refusal_response(
            &commands, &refusals,
        )));
    match response {
        Ok(response) => Some(response),
        Err(err) => {
            tracing::error!(error = %err, "failed to build a push refusal");
            Some(StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
    }
}

/// The journal keeps the last tip seen per source branch: the first sighting only stores it, a changed tip records
/// the move. Failures are logged and swallowed.
async fn record_pushed_commits(
    state: &AppState,
    repo: &ferrisgit_domain::repository::Repository,
    actor: Uuid,
) {
    let branches = match state.branch_reader.list_branches(&repo.disk_path).await {
        Ok(branches) => branches,
        Err(err) => {
            tracing::error!(error = %err, repository_id = %repo.id, "failed to list branches to record pushed commits");
            return;
        }
    };
    let merge_requests = match state
        .merge_requests
        .list_for_repository_filtered(repo.id, None, None)
        .await
    {
        Ok(merge_requests) => merge_requests,
        Err(err) => {
            tracing::error!(error = %err, repository_id = %repo.id, "failed to list merge requests to record pushed commits");
            return;
        }
    };
    for merge_request in merge_requests
        .iter()
        .filter(|mr| mr.status == MergeRequestStatus::Open)
    {
        let Some(tip) = branches
            .iter()
            .find(|b| b.name == merge_request.source_branch)
            .map(|b| b.tip_sha.as_str())
        else {
            continue;
        };
        match state.merge_request_events.head_sha(merge_request.id).await {
            Ok(None) => {
                if let Err(err) = state
                    .merge_request_events
                    .set_head_sha(merge_request.id, tip)
                    .await
                {
                    tracing::error!(error = %err, merge_request_id = %merge_request.id, "failed to store the initial head of a merge request");
                }
            }
            Ok(Some(previous)) if previous != tip => {
                state
                    .merge_request_activity
                    .commits_pushed(merge_request.id, actor, &previous, tip)
                    .await;
                crate::routes::merge_requests::run_merge_request_pipeline(
                    state,
                    merge_request,
                    repo,
                    actor,
                )
                .await;
                if let Err(err) = state
                    .merge_request_events
                    .set_head_sha(merge_request.id, tip)
                    .await
                {
                    tracing::error!(error = %err, merge_request_id = %merge_request.id, "failed to advance the head of a merge request");
                }
            }
            Ok(Some(_)) => {}
            Err(err) => {
                tracing::error!(error = %err, merge_request_id = %merge_request.id, "failed to read the head of a merge request")
            }
        }
    }
}

/// Repoints the wiki's `HEAD` if the first push landed on a branch other than `main`. Failures are logged and
/// swallowed.
async fn heal_wiki_head_after_push(state: &AppState, wiki_disk_path: &str) {
    if let Err(err) = state.wiki_writer.heal_dangling_head(wiki_disk_path).await {
        tracing::error!(error = %err, wiki_disk_path, "failed to heal a possibly-dangling wiki HEAD after push");
    }
}

/// Has to run before `trigger_pipeline_creation`, which lists the branches and `HEAD`: a first push leaves it dangling.
async fn heal_repo_head_after_push(state: &AppState, disk_path: &str) {
    if let Err(err) = state.git_backend.heal_dangling_head(disk_path).await {
        tracing::error!(error = %err, disk_path, "failed to heal a possibly-dangling repository HEAD after push");
    }
}

/// Infrastructure failures are a 500 with no challenge. Everything else is the same 401, so the failing check
/// isn't revealed.
fn map_auth_error(err: &DomainError) -> Response {
    match err {
        DomainError::Infrastructure(msg) => {
            tracing::error!(error = %msg, "infrastructure error authenticating git request");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        _ => (
            StatusCode::UNAUTHORIZED,
            [(
                axum::http::header::WWW_AUTHENTICATE,
                "Basic realm=\"FerrisGit\"",
            )],
            "unauthorized",
        )
            .into_response(),
    }
}

pub async fn git_smart_http(state: AppState, req: axum::extract::Request) -> Response {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path().to_string();
    let segments: Vec<String> = path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let segment_refs: Vec<&str> = segments.iter().map(String::as_str).collect();

    let Some(git_idx) = find_git_segment(&segment_refs) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let rest = segments[git_idx + 1..].join("/");
    let query_string = parts.uri.query().unwrap_or("").to_string();
    let Some(access) = classify_access(&parts.method, &rest, &query_string) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let mut resolve_segments = segments[..git_idx].to_vec();
    let repo_git_segment = &segments[git_idx];
    let (repo_name, is_wiki) = match repo_git_segment.strip_suffix(".wiki.git") {
        Some(name) => (name.to_string(), true),
        None => (
            repo_git_segment
                .strip_suffix(".git")
                .unwrap_or(repo_git_segment)
                .to_string(),
            false,
        ),
    };
    resolve_segments.push(repo_name);

    let resolve_use_case = ferrisgit_application::use_cases::resolve_path::ResolvePathUseCase::new(
        state.users.clone(),
        state.groups.clone(),
        state.repositories.clone(),
    );
    let repo = match resolve_use_case.execute(&resolve_segments).await {
        Ok(ferrisgit_application::use_cases::resolve_path::ResolvedPath::PersonalRepository(
            repo,
        )) => repo,
        Ok(ferrisgit_application::use_cases::resolve_path::ResolvedPath::GroupRepository {
            repository,
            ..
        }) => repository,
        // A path that is a group, or doesn't resolve, gets the same 401 as any auth failure so existence isn't
        // revealed.
        _ => return map_auth_error(&DomainError::NotFound("repository".to_string())),
    };

    let credentials = parse_basic_auth(&parts.headers);

    let use_case = AuthenticateGitRequestUseCase::new(
        state.api_tokens.clone(),
        state.access_tokens.clone(),
        state.events.clone(),
        state.runners.clone(),
        state.job_clone_tokens.clone(),
        state.repository_collaborators.clone(),
        state.groups.clone(),
        state.group_membership.clone(),
        state.public_pages_settings.clone(),
    );
    let (repo, pusher_id) = match use_case.execute(credentials, repo, access).await {
        Ok(resolved) => resolved,
        Err(err) => return map_auth_error(&err),
    };

    let gzip = match parts.headers.get(axum::http::header::CONTENT_ENCODING) {
        None => false,
        Some(encoding) if encoding == "identity" => false,
        // Git compresses a fetch that names many commits, and never a push, which has to be read here.
        Some(encoding) if rest == UPLOAD_PACK && (encoding == "gzip" || encoding == "x-gzip") => {
            true
        }
        Some(_) => return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response(),
    };

    // Only now: until here anyone can be asking, and a body costs memory and a place in the queue. The place is kept as
    // long as the body is.
    let mut places = Vec::new();
    let mut push_place = None;
    let body_bytes = match rest.as_str() {
        RECEIVE_PACK => {
            let max_push_size_mb = match state.system_settings.get().await {
                Ok(settings) => settings.max_push_size_mb,
                Err(err) => {
                    tracing::error!(error = %err, "failed to read system settings for push-size enforcement");
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
            };
            push_place = match take_place(&state.git_body_semaphore).await {
                Ok(place) => Some(place),
                Err(busy) => return busy,
            };
            read_body(body, push_limit(max_push_size_mb), BODY_TIMEOUT).await
        }
        UPLOAD_PACK => {
            match take_place(&state.git_places.fetch_bodies).await {
                Ok(place) => places.push(place),
                Err(busy) => return busy,
            }
            read_body(body, MAX_FETCH_BODY_BYTES, FETCH_BODY_TIMEOUT).await
        }
        _ => Ok(Bytes::new()),
    };
    let body_bytes = match body_bytes {
        Ok(bytes) => bytes,
        Err(status) => return status.into_response(),
    };

    let disk_path = if is_wiki {
        match access {
            GitAccess::Read => match state.wikis.find_by_repository_id(repo.id).await {
                Ok(Some(wiki)) => wiki.disk_path,
                Ok(None) => return StatusCode::NOT_FOUND.into_response(),
                Err(err) => {
                    tracing::error!(error = %err, "failed to look up wiki for read access");
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
            },
            GitAccess::Write => {
                let wiki_disk_path = wiki_disk_path_for(&repo.disk_path);
                if let Err(err) = state
                    .wiki_writer
                    .ensure_wiki_repo_exists(&wiki_disk_path)
                    .await
                {
                    tracing::error!(error = %err, "failed to lazily initialize wiki repo for push");
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
                match state
                    .wikis
                    .find_or_create(NewWiki {
                        repository_id: repo.id,
                        disk_path: wiki_disk_path.clone(),
                    })
                    .await
                {
                    Ok(wiki) => wiki.disk_path,
                    Err(err) => {
                        tracing::error!(error = %err, "failed to record wiki row for push");
                        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                    }
                }
            }
        }
    } else {
        repo.disk_path.clone()
    };

    if !is_wiki
        && is_receive_pack_rpc(&access, &rest)
        && let Some(refusal) =
            refuse_protected_branch_updates(&state, &repo, pusher_id, &body_bytes).await
    {
        return refusal;
    }

    let content_type = parts
        .headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    if push_place.is_none() {
        match take_place(&state.git_places.reads).await {
            Ok(place) => places.push(place),
            Err(busy) => return busy,
        }
    }
    let smart_http_request = SmartHttpRequest {
        path_info: format!("/{rest}"),
        method: parts.method.to_string(),
        query_string,
        content_type,
        gzip,
        body: body_bytes.clone(),
        places,
    };

    match state
        .git_backend
        .handle_smart_http(&disk_path, smart_http_request)
        .await
    {
        Ok(response) => {
            // The answer to a push is short, and its refs have moved once it is over. A clone goes out as git writes it.
            let answer = if push_place.is_some() {
                match response.body.read_all().await {
                    Ok(answer) => Body::from(answer),
                    Err(err) => {
                        tracing::error!(error = %err, disk_path, "the answer to a push was cut");
                        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                    }
                }
            } else {
                Body::from_stream(response.body.into_stream())
            };
            if !is_wiki && should_trigger_pipeline_creation(&access, &rest, response.status) {
                heal_repo_head_after_push(&state, &disk_path).await;
                if let Some(pusher_id) = pusher_id {
                    trigger_pipeline_creation(&state, &repo, pusher_id, &body_bytes).await;
                    record_pushed_commits(&state, &repo, pusher_id).await;
                }
            }
            // Despite the name, for a wiki this only means a successful receive-pack.
            if is_wiki && should_trigger_pipeline_creation(&access, &rest, response.status) {
                heal_wiki_head_after_push(&state, &disk_path).await;
            }
            let mut builder = Response::builder()
                .status(StatusCode::from_u16(response.status).unwrap_or(StatusCode::OK));
            for (name, value) in &response.headers {
                if !name.eq_ignore_ascii_case("content-type") {
                    builder = builder.header(name, value);
                }
            }
            match builder
                .header(axum::http::header::CONTENT_TYPE, response.content_type)
                .body(answer)
            {
                Ok(response) => response,
                Err(err) => {
                    tracing::error!(error = %err, "git http-backend produced an invalid response header");
                    StatusCode::INTERNAL_SERVER_ERROR.into_response()
                }
            }
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Ceiling on a buffered push, in MiB, so keep it near a realistic maximum. Bigger pushes get a 413 whatever
/// `max_push_size_mb` says. Checking Content-Length instead wouldn't help, git clients send large pushes chunked.
const MAX_BUFFERED_GIT_BODY_MB: usize = 600;

/// Caps the pushes held at once, from their first byte until git has stored them. Eight at the ceiling is about 4.7 GiB
/// worst case.
pub const MAX_CONCURRENT_GIT_BODY_BUFFERS: usize = 8;

/// What a client asks for when it fetches: the ids it wants and those it has, compressed. Anyone can send one to a public
/// repository. Git itself refuses more (`http.maxRequestBuffer`).
const MAX_FETCH_BODY_BYTES: usize = 10 * 1024 * 1024;
const FETCH_BODY_TIMEOUT: Duration = Duration::from_secs(2 * 60);

/// How long a request waits for a place before it is told to come back later.
const PLACE_TIMEOUT: Duration = Duration::from_secs(60);

/// How many clients are served at once, apart from pushes, which have their own places.
pub struct GitPlaces {
    /// Bodies of fetches being read or held.
    pub fetch_bodies: Arc<Semaphore>,
    /// `git` processes preparing or sending an answer.
    pub reads: Arc<Semaphore>,
}

impl Default for GitPlaces {
    fn default() -> Self {
        Self {
            fetch_bodies: Arc::new(Semaphore::new(64)),
            reads: Arc::new(Semaphore::new(32)),
        }
    }
}

const BODY_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const BODY_TIMEOUT: Duration = Duration::from_secs(60 * 60);

#[cfg(test)]
mod git_http_tests {
    use super::*;

    #[test]
    fn a_path_without_a_dot_git_segment_is_not_a_git_request() {
        assert!(!is_git_request_path("/repositories"));
        assert!(!is_git_request_path("/acme/backend"));
        assert!(is_git_request_path("/florian/hello.git/info/refs"));
        assert!(is_git_request_path(
            "/acme/backend/terraform-modules.git/info/refs"
        ));
    }

    #[test]
    fn find_git_segment_requires_at_least_one_segment_before_it() {
        assert_eq!(find_git_segment(&["hello.git"]), None);
        assert_eq!(find_git_segment(&["florian", "hello.git"]), Some(1));
        assert_eq!(
            find_git_segment(&["acme", "backend", "terraform-modules.git"]),
            Some(2)
        );
        assert_eq!(find_git_segment(&["repositories"]), None);
    }

    #[test]
    fn only_the_four_requests_of_the_protocol_have_an_access() {
        let discovery = |query| classify_access(&Method::GET, "info/refs", query);
        assert!(discovery("service=git-receive-pack") == Some(GitAccess::Write));
        assert!(discovery("service=git-upload-pack") == Some(GitAccess::Read));
        assert!(discovery("").is_none());
        assert!(discovery("service=git%2Dreceive-pack").is_none());
        assert!(discovery("service=git-upload-pack&service=git-receive-pack").is_none());

        let rpc = |method, rest| classify_access(method, rest, "");
        assert!(rpc(&Method::POST, "git-receive-pack") == Some(GitAccess::Write));
        assert!(rpc(&Method::POST, "git-upload-pack") == Some(GitAccess::Read));
        assert!(rpc(&Method::GET, "git-receive-pack").is_none());
        assert!(rpc(&Method::POST, "x/git-receive-pack").is_none());
        assert!(rpc(&Method::GET, "HEAD").is_none());
    }

    #[tokio::test]
    async fn a_body_over_its_limit_is_refused() {
        let body = || Body::from("0123456789");
        assert_eq!(
            read_body(body(), 10, BODY_TIMEOUT).await.unwrap(),
            b"0123456789"[..]
        );
        assert_eq!(
            read_body(body(), 9, BODY_TIMEOUT).await,
            Err(StatusCode::PAYLOAD_TOO_LARGE)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_that_stops_coming_is_given_up() {
        let chunks = futures_util::stream::iter([Ok::<_, std::io::Error>("start")])
            .chain(futures_util::stream::pending());
        assert_eq!(
            read_body(Body::from_stream(chunks), 100, BODY_TIMEOUT).await,
            Err(StatusCode::REQUEST_TIMEOUT)
        );
    }

    #[test]
    fn infrastructure_error_maps_to_500_with_no_www_authenticate_header() {
        let response = map_auth_error(&DomainError::Infrastructure(
            "db connection lost".to_string(),
        ));

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(
            !response
                .headers()
                .contains_key(axum::http::header::WWW_AUTHENTICATE)
        );
    }

    #[test]
    fn unauthorized_error_maps_to_401_with_www_authenticate_header() {
        let response = map_auth_error(&DomainError::Unauthorized("bad credentials".to_string()));

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::WWW_AUTHENTICATE)
                .unwrap(),
            "Basic realm=\"FerrisGit\""
        );
    }

    #[test]
    fn other_domain_errors_also_map_to_401_uniformly() {
        for err in [
            DomainError::NotFound("repo".to_string()),
            DomainError::Validation("bad input".to_string()),
            DomainError::Conflict("conflict".to_string()),
        ] {
            let response = map_auth_error(&err);
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            assert!(
                response
                    .headers()
                    .contains_key(axum::http::header::WWW_AUTHENTICATE)
            );
        }
    }

    #[test]
    fn only_a_successful_write_to_the_receive_pack_rpc_endpoint_triggers_pipeline_creation() {
        assert!(should_trigger_pipeline_creation(
            &GitAccess::Write,
            "git-receive-pack",
            200
        ));
        assert!(!should_trigger_pipeline_creation(
            &GitAccess::Write,
            "git-receive-pack",
            500
        ));
        assert!(!should_trigger_pipeline_creation(
            &GitAccess::Write,
            "info/refs",
            200
        ));
        assert!(!should_trigger_pipeline_creation(
            &GitAccess::Read,
            "git-upload-pack",
            200
        ));
    }

    /// 500 is the `max_push_size_mb` default.
    #[test]
    fn the_static_body_ceiling_stays_a_safety_net_just_above_the_default_configurable_limit() {
        const DEFAULT_MAX_PUSH_SIZE_MB: usize = 500;
        const {
            assert!(
                MAX_BUFFERED_GIT_BODY_MB > DEFAULT_MAX_PUSH_SIZE_MB,
                "the ceiling must sit above the configurable default, or ordinary pushes get a confusing 413"
            );
            assert!(
                MAX_BUFFERED_GIT_BODY_MB <= 2 * DEFAULT_MAX_PUSH_SIZE_MB,
                "a push is held in memory up to this much; keep it close to a realistic maximum"
            );
        }
    }

    #[test]
    fn a_push_is_limited_by_the_setting_then_by_the_ceiling() {
        assert_eq!(push_limit(1), 1024 * 1024);
        assert_eq!(push_limit(500), 500 * 1024 * 1024);
        assert_eq!(push_limit(5_000), MAX_BUFFERED_GIT_BODY_MB * 1024 * 1024);
        assert_eq!(push_limit(-1), 0);
    }
}
