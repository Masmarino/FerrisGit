use axum::Json;
use axum::extract::{Path, State};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::reaction::{Reaction, ReactionKind, ReactionSubject};
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use schemars::JsonSchema;
use serde::Serialize;
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get, put};
use crate::routes::issues::find_accessible_issue;
use crate::routes::merge_requests::find_accessible_merge_request;
use crate::routes::user_ref::UserRef;
use crate::state::AppState;

/// A reaction, with everyone who left it.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ReactionResponse {
    /// `null` on the description.
    comment_id: Option<Uuid>,
    name: &'static str,
    emoji: &'static str,
    /// The first who left it first.
    users: Vec<UserRef>,
}

/// One entry per comment and reaction, those of a comment in the order they are shown.
fn grouped(reactions: Vec<Reaction>) -> Vec<ReactionResponse> {
    let mut groups: Vec<ReactionResponse> = Vec::new();
    for kind in ReactionKind::all() {
        for reaction in reactions.iter().filter(|reaction| reaction.kind == kind) {
            let user = UserRef {
                id: reaction.user_id,
                username: reaction.username.clone(),
            };
            match groups
                .iter_mut()
                .find(|group| group.name == kind.name() && group.comment_id == reaction.comment_id)
            {
                Some(group) => group.users.push(user),
                None => groups.push(ReactionResponse {
                    comment_id: reaction.comment_id,
                    name: kind.name(),
                    emoji: kind.emoji(),
                    users: vec![user],
                }),
            }
        }
    }
    groups
}

/// What a reaction is left on. Whoever can read it can react: it says less than a comment.
async fn issue(
    state: &AppState,
    user_id: Uuid,
    repository_id: Uuid,
    number: i32,
) -> Result<ReactionSubject, DomainError> {
    let reader = CollaboratorRole::Reader;
    let (issue, _) = find_accessible_issue(state, user_id, repository_id, number, reader).await?;
    Ok(ReactionSubject::Issue(issue.id))
}

async fn merge_request(
    state: &AppState,
    user_id: Uuid,
    id: Uuid,
) -> Result<ReactionSubject, DomainError> {
    find_accessible_merge_request(state, user_id, id, CollaboratorRole::Reader).await?;
    Ok(ReactionSubject::MergeRequest(id))
}

async fn list(
    state: &AppState,
    subject: ReactionSubject,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    Ok(Json(grouped(state.reactions.list(subject).await?)))
}

async fn add(
    state: &AppState,
    subject: ReactionSubject,
    comment_id: Option<Uuid>,
    user_id: Uuid,
    name: &str,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let kind = ReactionKind::parse(name)?;
    state
        .reactions
        .add(subject, comment_id, user_id, kind)
        .await?;
    list(state, subject).await
}

async fn remove(
    state: &AppState,
    subject: ReactionSubject,
    comment_id: Option<Uuid>,
    user_id: Uuid,
    name: &str,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let kind = ReactionKind::parse(name)?;
    state
        .reactions
        .remove(subject, comment_id, user_id, kind)
        .await?;
    list(state, subject).await
}

async fn list_of_issue(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number)): Path<(Uuid, i32)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = issue(&state, user_id, repository_id, number).await?;
    list(&state, subject).await
}

async fn add_to_issue(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number, name)): Path<(Uuid, i32, String)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = issue(&state, user_id, repository_id, number).await?;
    add(&state, subject, None, user_id, &name).await
}

async fn remove_from_issue(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number, name)): Path<(Uuid, i32, String)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = issue(&state, user_id, repository_id, number).await?;
    remove(&state, subject, None, user_id, &name).await
}

async fn add_to_issue_comment(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number, comment_id, name)): Path<(Uuid, i32, Uuid, String)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = issue(&state, user_id, repository_id, number).await?;
    add(&state, subject, Some(comment_id), user_id, &name).await
}

async fn remove_from_issue_comment(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, number, comment_id, name)): Path<(Uuid, i32, Uuid, String)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = issue(&state, user_id, repository_id, number).await?;
    remove(&state, subject, Some(comment_id), user_id, &name).await
}

async fn list_of_merge_request(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = merge_request(&state, user_id, id).await?;
    list(&state, subject).await
}

async fn add_to_merge_request(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((id, name)): Path<(Uuid, String)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = merge_request(&state, user_id, id).await?;
    add(&state, subject, None, user_id, &name).await
}

async fn remove_from_merge_request(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((id, name)): Path<(Uuid, String)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = merge_request(&state, user_id, id).await?;
    remove(&state, subject, None, user_id, &name).await
}

async fn add_to_merge_request_comment(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((id, comment_id, name)): Path<(Uuid, Uuid, String)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = merge_request(&state, user_id, id).await?;
    add(&state, subject, Some(comment_id), user_id, &name).await
}

async fn remove_from_merge_request_comment(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((id, comment_id, name)): Path<(Uuid, Uuid, String)>,
) -> Result<Json<Vec<ReactionResponse>>, ApiError> {
    let subject = merge_request(&state, user_id, id).await?;
    remove(&state, subject, Some(comment_id), user_id, &name).await
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/repositories/{repository_id}/issues/{number}/reactions",
            get(
                list_of_issue,
                "List the reactions to an issue and its comments",
            ),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/reactions/{name}",
            put(add_to_issue, "React to an issue")
                .delete(remove_from_issue, "Take a reaction to an issue back"),
        )
        .route(
            "/repositories/{repository_id}/issues/{number}/comments/{comment_id}/reactions/{name}",
            put(add_to_issue_comment, "React to a comment of an issue").delete(
                remove_from_issue_comment,
                "Take a reaction to a comment of an issue back",
            ),
        )
        .route(
            "/merge-requests/{id}/reactions",
            get(
                list_of_merge_request,
                "List the reactions to a merge request and its comments",
            ),
        )
        .route(
            "/merge-requests/{id}/reactions/{name}",
            put(add_to_merge_request, "React to a merge request").delete(
                remove_from_merge_request,
                "Take a reaction to a merge request back",
            ),
        )
        .route(
            "/merge-requests/{id}/comments/{comment_id}/reactions/{name}",
            put(
                add_to_merge_request_comment,
                "React to a comment of a merge request",
            )
            .delete(
                remove_from_merge_request_comment,
                "Take a reaction to a comment of a merge request back",
            ),
        )
}
