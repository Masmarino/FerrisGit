use std::collections::HashMap;
use std::collections::hash_map::Entry;

use axum::Json;
use axum::extract::{Path, Query, State};
use ferrisgit_application::use_cases::issue_types::{
    IssueTypeOwner, ManageIssueTypesUseCase, issue_types_of,
};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue_type::{
    IssueField, IssueFieldKind, IssueLevel, IssueType, IssueTypeDefinition, IssueTypeOrigin,
    IssueTypeScheme, IssueTypeScope, IssueTypes,
};
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::{require_group_role_by_id, require_role_by_id};
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get, put};
use crate::state::AppState;

/// Enough of a type to show it on an issue.
#[derive(Serialize, JsonSchema, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueTypeRef {
    key: String,
    name: String,
    icon: String,
    color: String,
    /// `epic`, `standard` or `subtask`.
    level: String,
    /// It is as FerrisGit ships it: an interface translates its name.
    built_in: bool,
}

impl IssueTypeRef {
    /// The type of an issue, even one that no longer exists.
    pub(crate) fn of(types: &IssueTypes, key: &str) -> Self {
        let definition = types.of_issue(key);
        let built_in = types
            .find(key)
            .is_some_and(|known| known.origin == IssueTypeOrigin::BuiltIn);
        IssueTypeRef {
            key: definition.key,
            name: definition.name,
            icon: definition.icon,
            color: definition.color,
            level: definition.level.as_str().to_string(),
            built_in,
        }
    }
}

pub(crate) async fn types_of_repository(
    state: &AppState,
    repository: &Repository,
) -> Result<IssueTypes, DomainError> {
    issue_types_of(
        state.issue_types.as_ref(),
        state.groups.as_ref(),
        IssueTypeOwner::Repository(repository),
    )
    .await
}

/// The types of several repositories, each read once.
#[derive(Default)]
pub(crate) struct TypesByRepository(HashMap<Uuid, IssueTypes>);

impl TypesByRepository {
    pub(crate) async fn type_ref(
        &mut self,
        state: &AppState,
        repository_id: Uuid,
        kind: &str,
    ) -> Result<IssueTypeRef, DomainError> {
        let types = match self.0.entry(repository_id) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(unknown) => {
                let repository = state
                    .repositories
                    .find_by_id(repository_id)
                    .await?
                    .ok_or_else(|| DomainError::NotFound("repository".to_string()))?;
                unknown.insert(types_of_repository(state, &repository).await?)
            }
        };
        Ok(IssueTypeRef::of(types, kind))
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct IssueFieldResponse {
    key: String,
    name: String,
    /// `text`, `number`, `date`, `select`, `checkbox` or `url`.
    kind: String,
    required: bool,
    options: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct IssueTypeResponse {
    key: String,
    name: String,
    description: String,
    icon: String,
    color: String,
    /// `epic`, `standard` or `subtask`.
    level: String,
    template: String,
    fields: Vec<IssueFieldResponse>,
    /// Whether a new issue can have it.
    enabled: bool,
    is_default: bool,
    /// `builtIn`, `group` or `repository`: where this definition is.
    origin: String,
    group_id: Option<Uuid>,
    /// Defined by the repository or the group asked for, not inherited.
    own: bool,
    /// It replaces an inherited type: deleting it brings that one back.
    redefines: bool,
    /// Issues of the repository, or of every repository under the group.
    issue_count: i64,
}

impl IssueTypeResponse {
    fn build(known: IssueType, scope: IssueTypeScope, usage: &HashMap<String, i64>) -> Self {
        let IssueType {
            definition,
            origin,
            redefines,
            enabled,
            is_default,
        } = known;
        let (from, group_id) = match origin {
            IssueTypeOrigin::BuiltIn => ("builtIn", None),
            IssueTypeOrigin::Scope(IssueTypeScope::Group(id)) => ("group", Some(id)),
            IssueTypeOrigin::Scope(IssueTypeScope::Repository(_)) => ("repository", None),
        };
        IssueTypeResponse {
            issue_count: usage.get(&definition.key).copied().unwrap_or(0),
            key: definition.key,
            name: definition.name,
            description: definition.description,
            icon: definition.icon,
            color: definition.color,
            level: definition.level.as_str().to_string(),
            template: definition.template,
            fields: definition
                .fields
                .into_iter()
                .map(|field| IssueFieldResponse {
                    key: field.key,
                    name: field.name,
                    kind: field.kind.as_str().to_string(),
                    required: field.required,
                    options: field.options,
                })
                .collect(),
            enabled,
            is_default,
            origin: from.to_string(),
            group_id,
            own: origin == IssueTypeOrigin::Scope(scope),
            redefines,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct IssueFieldRequest {
    /// Of a field that exists already, to keep what the issues have in it.
    #[serde(default)]
    key: String,
    name: String,
    /// `text`, `number`, `date`, `select`, `checkbox` or `url`.
    kind: String,
    #[serde(default)]
    required: bool,
    /// Of a `select`.
    #[serde(default)]
    options: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct IssueTypeRequest {
    name: String,
    #[serde(default)]
    description: String,
    icon: String,
    /// `#rrggbb`.
    color: String,
    /// `epic`, `standard` or `subtask`. It can't change once the type exists.
    level: String,
    /// What the description of a new issue starts from.
    #[serde(default)]
    template: String,
    #[serde(default)]
    fields: Vec<IssueFieldRequest>,
}

impl IssueTypeRequest {
    fn definition(self, key: String) -> Result<IssueTypeDefinition, DomainError> {
        let fields = self
            .fields
            .into_iter()
            .map(|field| {
                Ok(IssueField {
                    key: field.key,
                    name: field.name,
                    kind: IssueFieldKind::parse(&field.kind)?,
                    required: field.required,
                    options: field.options,
                })
            })
            .collect::<Result<_, DomainError>>()?;
        Ok(IssueTypeDefinition {
            key,
            name: self.name,
            description: self.description,
            icon: self.icon,
            color: self.color,
            level: IssueLevel::parse(&self.level)?,
            template: self.template,
            fields,
        })
    }
}

#[derive(Deserialize, JsonSchema)]
struct DeleteTypeQuery {
    /// The key of the type its issues take. Required when some have it.
    #[serde(default)]
    replacement: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct IssueTypeSchemeRequest {
    /// Every key, in the order they are offered.
    order: Vec<String>,
    /// The keys that new issues can't have.
    #[serde(default)]
    disabled: Vec<String>,
    /// The type of a new issue. `task` without it.
    #[serde(default)]
    default_key: Option<String>,
}

fn manage(state: &AppState) -> ManageIssueTypesUseCase {
    ManageIssueTypesUseCase::new(
        state.issue_types.clone(),
        state.groups.clone(),
        state.repositories.clone(),
    )
}

type TypeList = Result<Json<Vec<IssueTypeResponse>>, ApiError>;

/// Every change answers with the whole list: one type can change the place of the others.
async fn listed(state: &AppState, owner: IssueTypeOwner<'_>) -> TypeList {
    let use_case = manage(state);
    let types = use_case.list(owner).await?;
    let usage = use_case.usage(owner).await?;
    Ok(Json(
        types
            .into_all()
            .into_iter()
            .map(|known| IssueTypeResponse::build(known, owner.scope(), &usage))
            .collect(),
    ))
}

async fn create_in(
    state: &AppState,
    owner: IssueTypeOwner<'_>,
    request: IssueTypeRequest,
) -> TypeList {
    manage(state)
        .create(owner, request.definition(String::new())?)
        .await?;
    listed(state, owner).await
}

async fn update_in(
    state: &AppState,
    owner: IssueTypeOwner<'_>,
    key: String,
    request: IssueTypeRequest,
) -> TypeList {
    manage(state)
        .update(owner, request.definition(key)?)
        .await?;
    listed(state, owner).await
}

async fn delete_in(
    state: &AppState,
    owner: IssueTypeOwner<'_>,
    key: &str,
    query: DeleteTypeQuery,
) -> TypeList {
    manage(state)
        .delete(owner, key, query.replacement.as_deref())
        .await?;
    listed(state, owner).await
}

async fn set_scheme_in(
    state: &AppState,
    owner: IssueTypeOwner<'_>,
    request: Option<IssueTypeSchemeRequest>,
) -> TypeList {
    let scheme = request.map(|request| IssueTypeScheme {
        order: request.order,
        disabled: request.disabled,
        default_key: request.default_key,
    });
    manage(state).set_scheme(owner, scheme).await?;
    listed(state, owner).await
}

async fn list_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
) -> TypeList {
    let repo = require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Reader).await?;
    listed(&state, IssueTypeOwner::Repository(&repo)).await
}

async fn create_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<IssueTypeRequest>,
) -> TypeList {
    let repo = managed_repository(&state, user_id, repository_id).await?;
    create_in(&state, IssueTypeOwner::Repository(&repo), req).await
}

async fn update_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, key)): Path<(Uuid, String)>,
    Json(req): Json<IssueTypeRequest>,
) -> TypeList {
    let repo = managed_repository(&state, user_id, repository_id).await?;
    update_in(&state, IssueTypeOwner::Repository(&repo), key, req).await
}

async fn delete_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((repository_id, key)): Path<(Uuid, String)>,
    Query(query): Query<DeleteTypeQuery>,
) -> TypeList {
    let repo = managed_repository(&state, user_id, repository_id).await?;
    delete_in(&state, IssueTypeOwner::Repository(&repo), &key, query).await
}

async fn set_scheme_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Json(req): Json<IssueTypeSchemeRequest>,
) -> TypeList {
    let repo = managed_repository(&state, user_id, repository_id).await?;
    set_scheme_in(&state, IssueTypeOwner::Repository(&repo), Some(req)).await
}

async fn reset_scheme_for_repository(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
) -> TypeList {
    let repo = managed_repository(&state, user_id, repository_id).await?;
    set_scheme_in(&state, IssueTypeOwner::Repository(&repo), None).await
}

async fn managed_repository(
    state: &AppState,
    user_id: Uuid,
    repository_id: Uuid,
) -> Result<Repository, DomainError> {
    require_role_by_id(state, user_id, repository_id, CollaboratorRole::Maintainer).await
}

async fn list_for_group(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(group_id): Path<Uuid>,
) -> TypeList {
    require_group_role_by_id(&state, user_id, group_id, CollaboratorRole::Reader).await?;
    listed(&state, IssueTypeOwner::Group(group_id)).await
}

async fn create_for_group(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(group_id): Path<Uuid>,
    Json(req): Json<IssueTypeRequest>,
) -> TypeList {
    require_group_role_by_id(&state, user_id, group_id, CollaboratorRole::Maintainer).await?;
    create_in(&state, IssueTypeOwner::Group(group_id), req).await
}

async fn update_for_group(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((group_id, key)): Path<(Uuid, String)>,
    Json(req): Json<IssueTypeRequest>,
) -> TypeList {
    require_group_role_by_id(&state, user_id, group_id, CollaboratorRole::Maintainer).await?;
    update_in(&state, IssueTypeOwner::Group(group_id), key, req).await
}

async fn delete_for_group(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((group_id, key)): Path<(Uuid, String)>,
    Query(query): Query<DeleteTypeQuery>,
) -> TypeList {
    require_group_role_by_id(&state, user_id, group_id, CollaboratorRole::Maintainer).await?;
    delete_in(&state, IssueTypeOwner::Group(group_id), &key, query).await
}

async fn set_scheme_for_group(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(group_id): Path<Uuid>,
    Json(req): Json<IssueTypeSchemeRequest>,
) -> TypeList {
    require_group_role_by_id(&state, user_id, group_id, CollaboratorRole::Maintainer).await?;
    set_scheme_in(&state, IssueTypeOwner::Group(group_id), Some(req)).await
}

async fn reset_scheme_for_group(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(group_id): Path<Uuid>,
) -> TypeList {
    require_group_role_by_id(&state, user_id, group_id, CollaboratorRole::Maintainer).await?;
    set_scheme_in(&state, IssueTypeOwner::Group(group_id), None).await
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/repositories/{repository_id}/issue-types",
            get(
                list_for_repository,
                "List the issue types of a repository, inherited ones included",
            )
            .post(
                create_for_repository,
                "Create an issue type in a repository",
            ),
        )
        .route(
            "/repositories/{repository_id}/issue-types/{key}",
            put(
                update_for_repository,
                "Change an issue type, or redefine an inherited one in a repository",
            )
            .delete(
                delete_for_repository,
                "Delete an issue type of a repository",
            ),
        )
        .route(
            "/repositories/{repository_id}/issue-type-scheme",
            put(
                set_scheme_for_repository,
                "Order the issue types of a repository and choose those it offers",
            )
            .delete(
                reset_scheme_for_repository,
                "Go back to the inherited order of issue types",
            ),
        )
        .route(
            "/groups/{group_id}/issue-types",
            get(
                list_for_group,
                "List the issue types of a group, inherited ones included",
            )
            .post(create_for_group, "Create an issue type in a group"),
        )
        .route(
            "/groups/{group_id}/issue-types/{key}",
            put(
                update_for_group,
                "Change an issue type, or redefine an inherited one in a group",
            )
            .delete(delete_for_group, "Delete an issue type of a group"),
        )
        .route(
            "/groups/{group_id}/issue-type-scheme",
            put(
                set_scheme_for_group,
                "Order the issue types of a group and choose those it offers",
            )
            .delete(
                reset_scheme_for_group,
                "Go back to the inherited order of issue types in a group",
            ),
        )
}
