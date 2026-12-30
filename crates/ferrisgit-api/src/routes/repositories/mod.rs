use axum::Json;
use axum::extract::{Path, Query, State};
use axum::response::NoContent;
use chrono::{DateTime, Utc};
use ferrisgit_application::use_cases::cancel_pipeline::CancelPipelineUseCase;
use ferrisgit_application::use_cases::create_repository::CreateRepositoryUseCase;
use ferrisgit_application::use_cases::delete_repository::DeleteRepositoryUseCase;
use ferrisgit_application::use_cases::relocate_repository::RelocateRepositoryUseCase;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::repository::{Repository, RepositoryNamespace, RepositoryVisibility};
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_domain::settings::RepositorySettingsUpdate;
use ferrisgit_domain::text_limits::{PAGE_SIZE, Page, check_text};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::{
    effective_role_in_group_chain, require_group_chain_role, require_role, require_role_by_id,
    role_label_or_reader,
};
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get, post};
use crate::routes::user_ref::require_user;
use crate::state::AppState;

mod browse;

pub(crate) use browse::{
    BlobResponse, CommitsQuery, LanguagesResponse, ReadmeResponse, TreeQuery, blob_response,
    commits_response, contributors_response, graph_response, languages_response, read_git,
    readme_response, tree_response,
};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct CreateRepositoryRequest {
    name: String,
    visibility: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    ci_enabled: Option<bool>,
    #[serde(default)]
    required_approvals: Option<i32>,
    #[serde(default)]
    pipeline_file_path: Option<String>,
    #[serde(default)]
    group_path: Option<String>,
}

/// Every field is optional and only the ones sent change. A new `name` or `namespace` (a username or a group path)
/// moves the repository, and its old path keeps working as a redirect.
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct UpdateRepositoryRequest {
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    namespace: Option<String>,
}

/// The namespace a repository can be transferred to by `caller_id`: their own (named by their username), or a group they
/// maintain, the same rule as for creating a repository there.
async fn destination_namespace(
    state: &AppState,
    caller_id: Uuid,
    path: &str,
) -> Result<RepositoryNamespace, DomainError> {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let not_allowed = || {
        DomainError::Validation(
            "a repository can only be transferred to your own namespace or to a group you maintain"
                .to_string(),
        )
    };
    let first = segments.first().ok_or_else(not_allowed)?;
    if segments.len() == 1
        && let Some(user) = state.users.find_by_username(first).await?
    {
        return if user.id == caller_id {
            Ok(RepositoryNamespace::User(user.id))
        } else {
            Err(not_allowed())
        };
    }
    let mut parent_id: Option<Uuid> = None;
    for segment in &segments {
        let group = state
            .groups
            .find_child_by_name(parent_id, segment)
            .await?
            .ok_or_else(not_allowed)?;
        parent_id = Some(group.id);
    }
    let group_id = parent_id.ok_or_else(not_allowed)?;
    require_group_chain_role(state, caller_id, group_id, CollaboratorRole::Maintainer)
        .await
        .map_err(|_| not_allowed())?;
    Ok(RepositoryNamespace::Group(group_id))
}

#[derive(Deserialize, JsonSchema)]
struct ListRepositoriesQuery {
    /// Only those you starred.
    #[serde(default)]
    starred: bool,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RepositoryResponse {
    id: Uuid,
    name: String,
    description: String,
    owner: String,
    /// The caller's role, `null` for an anonymous visitor of a public repository.
    role: Option<String>,
    visibility: String,
    created_at: DateTime<Utc>,
    /// Its full path, one name per item: the owner or the groups, then the repository.
    path: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    star_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_starred: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size_bytes: Option<u64>,
}

impl RepositoryResponse {
    /// A listing entry: no star or size fields in the JSON. For a group's repositories, resolve the caller's `role`
    /// once per group rather than per repository.
    pub(crate) fn new(
        repo: &Repository,
        owner: String,
        role: Option<String>,
        path: Vec<String>,
    ) -> Self {
        Self {
            id: repo.id,
            name: repo.name.clone(),
            description: repo.description.clone(),
            owner,
            role,
            visibility: repo.visibility.as_str().to_string(),
            created_at: repo.created_at,
            path,
            star_count: None,
            is_starred: None,
            size_bytes: None,
        }
    }

    fn with_stats(self, star_count: i64, is_starred: bool, size_bytes: Option<u64>) -> Self {
        Self {
            star_count: Some(star_count),
            is_starred: Some(is_starred),
            size_bytes,
            ..self
        }
    }
}

/// `None` when the size can't be read, a repository page isn't worth failing over it.
async fn directory_size(state: &AppState, repo: &Repository) -> Option<u64> {
    let git_backend = state.git_backend.clone();
    let disk_path = repo.disk_path.clone();
    tokio::task::spawn_blocking(move || git_backend.directory_size(&disk_path))
        .await
        .ok()
        .and_then(|r| r.ok())
}

/// If you already have the group's `ancestor_chain`, build the path from it instead.
pub(crate) async fn repository_path(
    state: &AppState,
    repo: &Repository,
    owner_username: &str,
) -> Result<Vec<String>, DomainError> {
    match repo.group_id {
        None => Ok(vec![owner_username.to_string(), repo.name.clone()]),
        Some(group_id) => {
            let chain = state.groups.ancestor_chain(group_id).await?;
            let mut path: Vec<String> = chain.into_iter().map(|g| g.name).collect();
            path.push(repo.name.clone());
            Ok(path)
        }
    }
}

async fn create(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Json(req): Json<CreateRepositoryRequest>,
) -> Result<Json<RepositoryResponse>, ApiError> {
    let visibility = RepositoryVisibility::parse(&req.visibility)?;
    if let Some(limit) = state.system_settings.get().await?.max_repositories_per_user
        && state.repositories.count_created_by(user_id).await? >= i64::from(limit)
    {
        return Err(DomainError::Conflict(format!(
            "this instance lets each person create {limit} repositories: delete one first, or ask the administrator"
        ))
        .into());
    }
    let settings_update = RepositorySettingsUpdate {
        pipeline_file_path: req.pipeline_file_path,
        ci_enabled: req.ci_enabled,
        required_approvals: req.required_approvals,
        pipeline_must_succeed: None,
        default_merge_method: None,
    };

    let (group_id, group_path_names): (Option<Uuid>, Option<Vec<String>>) = match &req.group_path {
        None => (None, None),
        Some(path) => {
            let mut parent_id: Option<Uuid> = None;
            let mut group = None;
            for segment in path.split('/').filter(|s| !s.is_empty()) {
                let found = state
                    .groups
                    .find_child_by_name(parent_id, segment)
                    .await?
                    .ok_or_else(|| DomainError::NotFound("group".to_string()))?;
                parent_id = Some(found.id);
                group = Some(found);
            }
            let group = group.ok_or_else(|| {
                DomainError::Validation("groupPath must not be empty".to_string())
            })?;
            let (chain, _) =
                require_group_chain_role(&state, user_id, group.id, CollaboratorRole::Maintainer)
                    .await?;
            let names: Vec<String> = chain.into_iter().map(|g| g.name).collect();
            (Some(group.id), Some(names))
        }
    };

    let use_case = CreateRepositoryUseCase::new(
        state.repositories.clone(),
        state.repository_settings.clone(),
    );
    let git_backend = &state.git_backend;

    let repo = use_case
        .execute(
            user_id,
            req.name,
            req.description,
            group_id,
            visibility,
            settings_update,
            |disk_path| run_blocking(|| git_backend.init_bare_repo(disk_path)),
        )
        .await?;

    let caller = require_user(&state, user_id).await?;
    let path = match group_path_names {
        Some(mut names) => {
            names.push(repo.name.clone());
            names
        }
        None => vec![caller.username.clone(), repo.name.clone()],
    };
    Ok(Json(RepositoryResponse::new(
        &repo,
        caller.username,
        Some("owner".to_string()),
        path,
    )))
}

async fn list(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Query(query): Query<ListRepositoriesQuery>,
) -> Result<Json<Vec<RepositoryResponse>>, ApiError> {
    let caller = require_user(&state, user_id).await?;

    let mut responses: Vec<RepositoryResponse> = state
        .repositories
        .list_for_owner(user_id)
        .await?
        .into_iter()
        .map(|r| {
            let path = vec![caller.username.clone(), r.name.clone()];
            RepositoryResponse::new(&r, caller.username.clone(), Some("owner".to_string()), path)
        })
        .collect();

    for collaboration in state
        .repository_collaborators
        .list_collaborations_for_user(user_id)
        .await?
    {
        let repo = collaboration.repository;
        let path = repository_path(&state, &repo, &collaboration.owner_username).await?;
        responses.push(RepositoryResponse::new(
            &repo,
            collaboration.owner_username,
            Some(collaboration.role.as_str().to_string()),
            path,
        ));
    }

    // Include repositories reached only through group membership, otherwise inherited access would list nothing.
    let mut owner_usernames: std::collections::HashMap<Uuid, String> =
        std::collections::HashMap::new();
    let member_group_ids = state.groups.list_member_group_ids(user_id).await?;
    for group_id in member_group_ids {
        let repos = state.repositories.list_for_group(group_id).await?;
        if repos.is_empty() {
            continue;
        }
        // A group's repositories share the chain and the caller's role, so resolve them once per group.
        let chain = state.groups.ancestor_chain(group_id).await?;
        let group_path: Vec<String> = chain.iter().map(|g| g.name.clone()).collect();
        let role = role_label_or_reader(
            effective_role_in_group_chain(state.group_membership.as_ref(), &chain, user_id).await?,
        );
        for repo in repos {
            let owner_username = if let Some(name) = owner_usernames.get(&repo.owner_id) {
                name.clone()
            } else {
                let owner = require_user(&state, repo.owner_id).await?;
                owner_usernames.insert(repo.owner_id, owner.username.clone());
                owner.username
            };
            let mut path = group_path.clone();
            path.push(repo.name.clone());
            responses.push(RepositoryResponse::new(
                &repo,
                owner_username,
                Some(role.clone()),
                path,
            ));
        }
    }

    // A repository can show up both as collaborator and through a group. Keep the first, the collaborator one,
    // since its role is more precise.
    let mut seen_ids = std::collections::HashSet::new();
    responses.retain(|r| seen_ids.insert(r.id));

    if query.starred {
        let starred_ids: std::collections::HashSet<Uuid> = state
            .repository_stars
            .list_starred_for_user(user_id)
            .await?
            .into_iter()
            .collect();
        responses.retain(|r| starred_ids.contains(&r.id));
    }

    Ok(Json(responses))
}

/// An old path, kept as a redirect after a rename or a transfer, answers with the repository as it is now.
async fn get_one(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path((owner, name)): Path<(String, String)>,
) -> Result<Json<RepositoryResponse>, ApiError> {
    let repo = require_role(&state, user_id, &owner, &name, CollaboratorRole::Reader).await?;
    Ok(Json(repository_summary(&state, repo, Some(user_id)).await?))
}

async fn get_by_id(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<RepositoryResponse>, ApiError> {
    let repo = require_role_by_id(&state, user_id, id, CollaboratorRole::Reader).await?;
    Ok(Json(repository_summary(&state, repo, Some(user_id)).await?))
}

/// `viewer` is `None` for an anonymous visitor of a public repository: no role, no stars.
pub(crate) async fn repository_summary(
    state: &AppState,
    repo: Repository,
    viewer: Option<Uuid>,
) -> Result<RepositoryResponse, ApiError> {
    let owner = require_user(state, repo.owner_id).await?.username;
    let (role, path) = match repo.group_id {
        None => {
            let role = match viewer {
                None => None,
                Some(user_id) if repo.owner_id == user_id => Some("owner".to_string()),
                Some(user_id) => Some(role_label_or_reader(
                    state
                        .repository_collaborators
                        .get_role(repo.id, user_id)
                        .await?,
                )),
            };
            (role, vec![owner.clone(), repo.name.clone()])
        }
        Some(group_id) => {
            let chain = state.groups.ancestor_chain(group_id).await?;
            let role = match viewer {
                None => None,
                Some(user_id) => {
                    let group_role = effective_role_in_group_chain(
                        state.group_membership.as_ref(),
                        &chain,
                        user_id,
                    )
                    .await?;
                    let direct_role = state
                        .repository_collaborators
                        .get_role(repo.id, user_id)
                        .await?;
                    let best = match (group_role, direct_role) {
                        (Some(a), Some(b)) => a.max(b),
                        (Some(a), None) | (None, Some(a)) => a,
                        // Public repositories skip the role check, so no role at all just means Reader.
                        (None, None) => CollaboratorRole::Reader,
                    };
                    Some(best.as_str().to_string())
                }
            };
            let mut path: Vec<String> = chain.into_iter().map(|g| g.name).collect();
            path.push(repo.name.clone());
            (role, path)
        }
    };

    let star_count = state.repository_stars.count_for_repository(repo.id).await?;
    let is_starred = match viewer {
        Some(user_id) => state.repository_stars.is_starred(repo.id, user_id).await?,
        None => false,
    };
    let size_bytes = directory_size(state, &repo).await;

    Ok(RepositoryResponse::new(&repo, owner, role, path)
        .with_stats(star_count, is_starred, size_bytes))
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct StarResponse {
    star_count: i64,
    is_starred: bool,
}

async fn star_by_id(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<StarResponse>, ApiError> {
    require_role_by_id(&state, user_id, id, CollaboratorRole::Reader).await?;
    state.repository_stars.add(id, user_id).await?;
    let star_count = state.repository_stars.count_for_repository(id).await?;
    Ok(Json(StarResponse {
        star_count,
        is_starred: true,
    }))
}

async fn unstar_by_id(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<StarResponse>, ApiError> {
    require_role_by_id(&state, user_id, id, CollaboratorRole::Reader).await?;
    state.repository_stars.remove(id, user_id).await?;
    let star_count = state.repository_stars.count_for_repository(id).await?;
    Ok(Json(StarResponse {
        star_count,
        is_starred: false,
    }))
}

/// Same guard as the other repository settings. Renaming or transferring needs the Maintainer role on the repository,
/// and on the destination group. Making a repository private drops it from the public catalog and
/// anonymous pages immediately, they read the stored visibility on every request.
async fn update_by_id(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateRepositoryRequest>,
) -> Result<Json<RepositoryResponse>, ApiError> {
    let mut repo = require_role_by_id(&state, user_id, id, CollaboratorRole::Maintainer).await?;
    let visibility = req
        .visibility
        .as_deref()
        .map(RepositoryVisibility::parse)
        .transpose()?;
    if req.namespace.is_some() {
        require_owner(&repo, user_id)?;
    }
    if req.name.is_some() || req.namespace.is_some() {
        let namespace = match req.namespace.as_deref() {
            Some(path) => Some(destination_namespace(&state, user_id, path).await?),
            None => None,
        };
        let git_backend = state.git_backend.clone();
        repo = RelocateRepositoryUseCase::new(state.repositories.clone())
            .execute(repo, req.name, namespace, |from, to| {
                run_blocking(|| git_backend.move_repo(from, to))
            })
            .await?;
    }
    if let Some(description) = &req.description {
        check_text("a description", description)?;
    }
    if req.description.is_none() && visibility.is_none() {
        return Ok(Json(repository_summary(&state, repo, Some(user_id)).await?));
    }
    let updated = state
        .repositories
        .update_details(id, req.description, visibility)
        .await?;
    Ok(Json(
        repository_summary(&state, updated, Some(user_id)).await?,
    ))
}

/// A personal repository belongs to one person: a collaborator, even a Maintainer, neither takes it away nor deletes it.
/// One in a group belongs to the group, whose Maintainers decide.
fn require_owner(repo: &Repository, user_id: Uuid) -> Result<(), DomainError> {
    if repo.group_id.is_none() && repo.owner_id != user_id {
        return Err(DomainError::Forbidden(
            "only the owner of a personal repository can transfer or delete it".to_string(),
        ));
    }
    Ok(())
}

async fn delete_by_id(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<NoContent, ApiError> {
    let repo = require_role_by_id(&state, user_id, id, CollaboratorRole::Maintainer).await?;
    require_owner(&repo, user_id)?;

    stop_pipelines(&state, id).await?;

    let use_case = DeleteRepositoryUseCase::new(
        state.repositories.clone(),
        state.release_asset_storage.clone(),
    );
    use_case
        .execute(id, |repo| remove_git_storage(&state, repo))
        .await?;

    Ok(NoContent)
}

/// Before a repository is deleted: once its rows are gone, nothing knows of the jobs that run on Kubernetes any more, nor
/// of the secrets they hold.
pub(crate) async fn stop_pipelines(state: &AppState, id: Uuid) -> Result<(), ApiError> {
    let cancel = CancelPipelineUseCase::new(
        state.pipelines.clone(),
        state.jobs.clone(),
        state.job_execution.clone(),
        state.pipeline_events.clone(),
    );
    let mut page = Page::default();
    loop {
        let pipelines = state.pipelines.list_for_repository(id, page).await?;
        for pipeline in &pipelines {
            if pipeline.status.is_active()
                && let Err(err) = cancel.execute(pipeline.id).await
            {
                tracing::warn!(error = %err, pipeline_id = %pipeline.id, "failed to stop a pipeline of a repository that is deleted");
            }
        }
        if pipelines.len() < PAGE_SIZE as usize {
            break;
        }
        page = page.next();
    }
    Ok(())
}

/// A filesystem failure is only logged, the deletion already happened. Also used when an admin deletes a user.
/// Also drops the repository's job artifacts and reports, in the background: their rows went with the repository's.
pub(crate) fn remove_git_storage(state: &AppState, repo: &Repository) {
    let artifact_storage = state.job_artifact_storage.clone();
    let report_storage = state.job_report_storage.clone();
    let repository_id = repo.id;
    tokio::spawn(async move {
        if let Err(e) = artifact_storage
            .delete_all_for_repository(repository_id)
            .await
        {
            tracing::warn!(error = %e, %repository_id, "failed to remove repository's job artifacts");
        }
        if let Err(e) = report_storage
            .delete_all_for_repository(repository_id)
            .await
        {
            tracing::warn!(error = %e, %repository_id, "failed to remove repository's job reports");
        }
    });
    let git_backend = state.git_backend.clone();
    let disk_path = repo.disk_path.clone();
    let wiki_disk_path = ferrisgit_domain::wiki::wiki_disk_path_for(&disk_path);
    let repository_id = repo.id;
    run_blocking(move || {
        if let Err(e) = git_backend.remove_bare_repo(&disk_path) {
            tracing::warn!(error = %e, %repository_id, "failed to remove repository's bare git directory");
        }
        if let Err(e) = git_backend.remove_bare_repo(&wiki_disk_path) {
            tracing::warn!(error = %e, %repository_id, "failed to remove repository's wiki git directory");
        }
    });
}

/// Runs a short blocking filesystem call. `block_in_place` panics on a current-thread runtime, which is what
/// `#[sqlx::test]` uses, so there it runs inline.
fn run_blocking<T>(work: impl FnOnce() -> T) -> T {
    if tokio::runtime::Handle::current().runtime_flavor()
        == tokio::runtime::RuntimeFlavor::MultiThread
    {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/repositories",
            post(create, "Create a repository")
                .get(list, "List the repositories you have access to"),
        )
        .route(
            "/repositories/{owner}/{name}",
            get(get_one, "Get a user's repository by name"),
        )
        .route(
            "/repositories/by-id/{id}",
            get(get_by_id, "Get a repository")
                .patch(update_by_id, "Update, rename or transfer a repository")
                .delete(delete_by_id, "Delete a repository"),
        )
        .route(
            "/repositories/by-id/{id}/star",
            post(star_by_id, "Star a repository").delete(unstar_by_id, "Unstar a repository"),
        )
        .merge(browse::router())
}
