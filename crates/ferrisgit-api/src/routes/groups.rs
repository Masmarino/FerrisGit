use axum::Json;
use axum::extract::{Path, State};
use axum::response::NoContent;
use chrono::{DateTime, Utc};
use ferrisgit_application::use_cases::add_group_member::AddGroupMemberUseCase;
use ferrisgit_application::use_cases::create_group::CreateGroupUseCase;
use ferrisgit_application::use_cases::delete_group::DeleteGroupUseCase;
use ferrisgit_application::use_cases::remove_group_member::RemoveGroupMemberUseCase;
use ferrisgit_application::use_cases::set_group_member_role::SetGroupMemberRoleUseCase;
use ferrisgit_domain::group::Group;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::{
    effective_role_in_group_chain, require_group_chain_role, require_group_role_by_id,
    role_label_or_reader,
};
use crate::error::ApiError;
use crate::openapi::{ApiRouter, delete, get, patch, post};
use crate::routes::user_ref::require_user;
use crate::state::AppState;

#[derive(Deserialize, JsonSchema)]
struct CreateGroupRequest {
    name: String,
    #[serde(default)]
    description: String,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct GroupResponse {
    id: Uuid,
    parent_group_id: Option<Uuid>,
    name: String,
    description: String,
    created_at: DateTime<Utc>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WritableGroupResponse {
    id: Uuid,
    path: String,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct GroupMembershipResponse {
    id: Uuid,
    path: String,
    role: String,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct GroupMemberResponse {
    user_id: Uuid,
    username: String,
    role: String,
    created_at: DateTime<Utc>,
}

#[derive(Deserialize, JsonSchema)]
struct AddGroupMemberRequest {
    username: String,
    role: String,
}

#[derive(Deserialize, JsonSchema)]
struct SetGroupMemberRoleRequest {
    role: String,
}

impl From<Group> for GroupResponse {
    fn from(group: Group) -> Self {
        GroupResponse {
            id: group.id,
            parent_group_id: group.parent_group_id,
            name: group.name,
            description: group.description,
            created_at: group.created_at,
        }
    }
}

async fn create_root(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Json(req): Json<CreateGroupRequest>,
) -> Result<Json<GroupResponse>, ApiError> {
    let use_case = CreateGroupUseCase::new(
        state.groups.clone(),
        state.group_membership.clone(),
        state.users.clone(),
    );
    let group = use_case
        .execute(user_id, None, req.name, req.description)
        .await?;
    Ok(Json(group.into()))
}

async fn create_subgroup(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(parent_id): Path<Uuid>,
    Json(req): Json<CreateGroupRequest>,
) -> Result<Json<GroupResponse>, ApiError> {
    let use_case = CreateGroupUseCase::new(
        state.groups.clone(),
        state.group_membership.clone(),
        state.users.clone(),
    );
    let group = use_case
        .execute(user_id, Some(parent_id), req.name, req.description)
        .await?;
    Ok(Json(group.into()))
}

async fn writable(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<WritableGroupResponse>>, ApiError> {
    let groups = state.groups.list_writable_groups(user_id).await?;
    Ok(Json(
        groups
            .into_iter()
            .map(|g| WritableGroupResponse {
                id: g.group.id,
                path: g.path,
            })
            .collect(),
    ))
}

/// Unlike `writable`, not limited to groups the caller can create things in. Costs one `ancestor_chain` call per
/// group, to build the display path.
async fn member(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<GroupMembershipResponse>>, ApiError> {
    let ids = state.groups.list_member_group_ids(user_id).await?;
    let mut result = Vec::with_capacity(ids.len());
    for id in ids {
        let chain = state.groups.ancestor_chain(id).await?;
        let path = chain
            .iter()
            .map(|g| g.name.as_str())
            .collect::<Vec<_>>()
            .join("/");
        let role = role_label_or_reader(
            effective_role_in_group_chain(state.group_membership.as_ref(), &chain, user_id).await?,
        );
        result.push(GroupMembershipResponse { id, path, role });
    }
    Ok(Json(result))
}

async fn delete_group(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<NoContent, ApiError> {
    require_group_role_by_id(&state, user_id, id, CollaboratorRole::Maintainer).await?;
    let use_case = DeleteGroupUseCase::new(state.groups.clone(), state.repositories.clone());
    use_case.execute(id).await?;
    Ok(NoContent)
}

async fn list_members(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(group_id): Path<Uuid>,
) -> Result<Json<Vec<GroupMemberResponse>>, ApiError> {
    require_group_role_by_id(&state, user_id, group_id, CollaboratorRole::Reader).await?;
    let members = state.group_membership.list_members(group_id).await?;
    Ok(Json(
        members
            .into_iter()
            .map(|m| GroupMemberResponse {
                user_id: m.user_id,
                username: m.username,
                role: m.role.as_str().to_string(),
                created_at: m.created_at,
            })
            .collect(),
    ))
}

async fn add_member(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(group_id): Path<Uuid>,
    Json(req): Json<AddGroupMemberRequest>,
) -> Result<(), ApiError> {
    let role = CollaboratorRole::parse(&req.role)?;
    let use_case = AddGroupMemberUseCase::new(
        state.groups.clone(),
        state.group_membership.clone(),
        state.users.clone(),
    );
    use_case
        .execute(group_id, user_id, &req.username, role)
        .await?;
    Ok(())
}

async fn set_member_role(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((group_id, username)): Path<(Uuid, String)>,
    Json(req): Json<SetGroupMemberRoleRequest>,
) -> Result<(), ApiError> {
    let role = CollaboratorRole::parse(&req.role)?;
    let use_case = SetGroupMemberRoleUseCase::new(
        state.groups.clone(),
        state.group_membership.clone(),
        state.users.clone(),
    );
    use_case.execute(group_id, user_id, &username, role).await?;
    Ok(())
}

async fn remove_member(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((group_id, username)): Path<(Uuid, String)>,
) -> Result<(), ApiError> {
    let use_case = RemoveGroupMemberUseCase::new(
        state.groups.clone(),
        state.group_membership.clone(),
        state.users.clone(),
    );
    use_case.execute(group_id, user_id, &username).await?;
    Ok(())
}

async fn list_children(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(group_id): Path<Uuid>,
) -> Result<Json<Vec<GroupResponse>>, ApiError> {
    require_group_role_by_id(&state, user_id, group_id, CollaboratorRole::Reader).await?;
    let children = state.groups.list_children(Some(group_id)).await?;
    Ok(Json(
        children.into_iter().map(GroupResponse::from).collect(),
    ))
}

async fn list_repositories(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(group_id): Path<Uuid>,
) -> Result<Json<Vec<crate::routes::repositories::RepositoryResponse>>, ApiError> {
    let (chain, role) =
        require_group_chain_role(&state, user_id, group_id, CollaboratorRole::Reader).await?;
    // All these repositories share the chain and the caller's role resolved above.
    let group_path: Vec<String> = chain.iter().map(|g| g.name.clone()).collect();
    let role = role.as_str();
    let repos = state.repositories.list_for_group(group_id).await?;
    let mut result = Vec::with_capacity(repos.len());
    for repo in repos {
        let owner = require_user(&state, repo.owner_id).await?.username;
        let mut path = group_path.clone();
        path.push(repo.name.clone());
        result.push(crate::routes::repositories::RepositoryResponse::new(
            &repo,
            owner,
            Some(role.to_string()),
            path,
        ));
    }
    Ok(Json(result))
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route("/groups", post(create_root, "Create a group"))
        .route(
            "/groups/writable",
            get(writable, "List the groups you can create in"),
        )
        .route(
            "/groups/member",
            get(member, "List the groups you belong to"),
        )
        .route(
            "/groups/{id}",
            delete(delete_group, "Delete an empty group"),
        )
        .route(
            "/groups/{id}/subgroups",
            post(create_subgroup, "Create a subgroup"),
        )
        .route(
            "/groups/{id}/members",
            get(list_members, "List the members of a group")
                .post(add_member, "Add a member to a group"),
        )
        .route(
            "/groups/{id}/members/{username}",
            patch(set_member_role, "Change a member's role")
                .delete(remove_member, "Remove a member from a group"),
        )
        .route(
            "/groups/{id}/children",
            get(list_children, "List the subgroups of a group"),
        )
        .route(
            "/groups/{id}/repositories",
            get(list_repositories, "List the repositories of a group"),
        )
}
