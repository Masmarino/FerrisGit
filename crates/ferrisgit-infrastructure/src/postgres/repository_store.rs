use super::repository_row::RepositoryRow;
use crate::error::{conflict_on_duplicate, infra};
use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::repository::{
    NewRepository, Repository, RepositoryRelocation, RepositoryStorePort, RepositoryVisibility,
};
use ferrisgit_domain::wiki::wiki_disk_path_for;
use sqlx::PgPool;
use uuid::Uuid;

pub struct PostgresRepositoryStore {
    pool: PgPool,
}

impl PostgresRepositoryStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl RepositoryStorePort for PostgresRepositoryStore {
    async fn create(
        &self,
        new_repo: NewRepository,
        disk_path: String,
    ) -> Result<Repository, DomainError> {
        let row = sqlx::query_as!(
            RepositoryRow,
            "INSERT INTO repositories (owner_id, name, group_id, description, disk_path, visibility) VALUES ($1, $2, $3, $4, $5, $6) \
             RETURNING id, owner_id, name, group_id, description, disk_path, visibility, created_at",
            new_repo.owner_id,
            new_repo.name,
            new_repo.group_id,
            new_repo.description,
            disk_path,
            new_repo.visibility.as_str(),
        )
        .fetch_one(&self.pool)
        .await
        .map_err(conflict_on_duplicate(|| match new_repo.group_id {
            Some(_) => format!(
                "a repository named '{}' already exists in this group",
                new_repo.name
            ),
            None => format!("a repository named '{}' already exists", new_repo.name),
        }))?;
        Repository::try_from(row)
    }

    async fn count_created_by(&self, user_id: Uuid) -> Result<i64, DomainError> {
        sqlx::query_scalar("SELECT COUNT(*) FROM repositories WHERE owner_id = $1")
            .bind(user_id)
            .fetch_one(&self.pool)
            .await
            .map_err(infra)
    }

    async fn list_for_owner(&self, owner_id: Uuid) -> Result<Vec<Repository>, DomainError> {
        let rows = sqlx::query_as!(
            RepositoryRow,
            "SELECT id, owner_id, name, group_id, description, disk_path, visibility, created_at FROM repositories WHERE owner_id = $1 AND group_id IS NULL ORDER BY created_at DESC",
            owner_id
        )
            .fetch_all(&self.pool)
            .await
            .map_err(infra)?;
        rows.into_iter().map(Repository::try_from).collect()
    }

    async fn find_by_owner_and_name(
        &self,
        owner_id: Uuid,
        name: &str,
    ) -> Result<Option<Repository>, DomainError> {
        let row = sqlx::query_as!(
            RepositoryRow,
            "SELECT id, owner_id, name, group_id, description, disk_path, visibility, created_at FROM repositories WHERE owner_id = $1 AND name = $2 AND group_id IS NULL",
            owner_id,
            name
        )
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?;
        row.map(Repository::try_from).transpose()
    }

    async fn find_by_group_and_name(
        &self,
        group_id: Uuid,
        name: &str,
    ) -> Result<Option<Repository>, DomainError> {
        let row = sqlx::query_as!(
            RepositoryRow,
            "SELECT id, owner_id, name, description, group_id, disk_path, visibility, created_at FROM repositories WHERE group_id = $1 AND name = $2",
            group_id,
            name
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        Ok(row.map(Repository::try_from).transpose()?)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Repository>, DomainError> {
        let row = sqlx::query_as!(RepositoryRow, "SELECT id, owner_id, name, group_id, description, disk_path, visibility, created_at FROM repositories WHERE id = $1", id)
            .fetch_optional(&self.pool)
            .await
            .map_err(infra)?;
        row.map(Repository::try_from).transpose()
    }

    // Runtime queries from here to `relocate`, so they need no .sqlx entry.
    async fn find_redirect_by_owner_and_name(
        &self,
        owner_id: Uuid,
        name: &str,
    ) -> Result<Option<Repository>, DomainError> {
        let row = sqlx::query_as::<_, RepositoryRow>(
            "SELECT r.id, r.owner_id, r.name, r.group_id, r.description, r.disk_path, r.visibility, r.created_at \
             FROM repository_redirects d JOIN repositories r ON r.id = d.repository_id \
             WHERE d.owner_id = $1 AND d.name = $2",
        )
        .bind(owner_id)
        .bind(name)
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        row.map(Repository::try_from).transpose()
    }

    async fn find_redirect_by_group_and_name(
        &self,
        group_id: Uuid,
        name: &str,
    ) -> Result<Option<Repository>, DomainError> {
        let row = sqlx::query_as::<_, RepositoryRow>(
            "SELECT r.id, r.owner_id, r.name, r.group_id, r.description, r.disk_path, r.visibility, r.created_at \
             FROM repository_redirects d JOIN repositories r ON r.id = d.repository_id \
             WHERE d.group_id = $1 AND d.name = $2",
        )
        .bind(group_id)
        .bind(name)
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?;
        row.map(Repository::try_from).transpose()
    }

    async fn relocate(
        &self,
        id: Uuid,
        relocation: RepositoryRelocation,
    ) -> Result<Repository, DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        let old = sqlx::query_as::<_, RepositoryRow>(
            "SELECT id, owner_id, name, group_id, description, disk_path, visibility, created_at \
             FROM repositories WHERE id = $1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(infra)?
        .ok_or_else(|| DomainError::NotFound("repository".to_string()))?;

        let moved = sqlx::query_as::<_, RepositoryRow>(
            "UPDATE repositories SET name = $2, owner_id = $3, group_id = $4, disk_path = $5 WHERE id = $1 \
             RETURNING id, owner_id, name, group_id, description, disk_path, visibility, created_at",
        )
        .bind(id)
        .bind(&relocation.name)
        .bind(relocation.owner_id)
        .bind(relocation.group_id)
        .bind(&relocation.disk_path)
        .fetch_one(&mut *tx)
        .await
        .map_err(conflict_on_duplicate(|| {
            format!(
                "a repository named '{}' already exists there",
                relocation.name
            )
        }))?;

        sqlx::query("UPDATE wikis SET disk_path = $2 WHERE repository_id = $1")
            .bind(id)
            .bind(wiki_disk_path_for(&relocation.disk_path))
            .execute(&mut *tx)
            .await
            .map_err(infra)?;

        // The new path is the repository's own now: a redirect left there by an earlier move is spent.
        sqlx::query(
            "DELETE FROM repository_redirects WHERE name = $1 \
             AND ((group_id IS NULL AND $3::uuid IS NULL AND owner_id = $2) OR group_id = $3)",
        )
        .bind(&relocation.name)
        .bind(relocation.owner_id)
        .bind(relocation.group_id)
        .execute(&mut *tx)
        .await
        .map_err(infra)?;

        let old_path_moved = old.name != relocation.name
            || old.group_id != relocation.group_id
            || (old.group_id.is_none() && old.owner_id != relocation.owner_id);
        if old_path_moved {
            let leave_redirect = match old.group_id {
                Some(_) => {
                    "INSERT INTO repository_redirects (repository_id, group_id, name) VALUES ($1, $2, $3) \
                     ON CONFLICT (group_id, name) WHERE group_id IS NOT NULL \
                     DO UPDATE SET repository_id = EXCLUDED.repository_id, created_at = now()"
                }
                None => {
                    "INSERT INTO repository_redirects (repository_id, owner_id, name) VALUES ($1, $2, $3) \
                     ON CONFLICT (owner_id, name) WHERE owner_id IS NOT NULL \
                     DO UPDATE SET repository_id = EXCLUDED.repository_id, created_at = now()"
                }
            };
            sqlx::query(leave_redirect)
                .bind(id)
                .bind(old.group_id.unwrap_or(old.owner_id))
                .bind(&old.name)
                .execute(&mut *tx)
                .await
                .map_err(infra)?;
        }

        tx.commit().await.map_err(infra)?;
        Repository::try_from(moved)
    }

    async fn delete(&self, id: Uuid) -> Result<(), DomainError> {
        sqlx::query!("DELETE FROM repositories WHERE id = $1", id)
            .execute(&self.pool)
            .await
            .map_err(infra)?;
        Ok(())
    }

    // Runtime query so it needs no .sqlx entry.
    async fn update_details(
        &self,
        id: Uuid,
        description: Option<String>,
        visibility: Option<RepositoryVisibility>,
    ) -> Result<Repository, DomainError> {
        let row = sqlx::query_as::<_, RepositoryRow>(
            "UPDATE repositories SET description = COALESCE($2, description), visibility = COALESCE($3, visibility) \
             WHERE id = $1 \
             RETURNING id, owner_id, name, group_id, description, disk_path, visibility, created_at",
        )
        .bind(id)
        .bind(description)
        .bind(visibility.map(|v| v.as_str()))
        .fetch_optional(&self.pool)
        .await
        .map_err(infra)?
        .ok_or_else(|| DomainError::NotFound("repository".to_string()))?;
        Repository::try_from(row)
    }

    async fn list_for_group(&self, group_id: Uuid) -> Result<Vec<Repository>, DomainError> {
        let rows = sqlx::query_as!(
            RepositoryRow,
            "SELECT id, owner_id, name, description, group_id, disk_path, visibility, created_at FROM repositories WHERE group_id = $1 ORDER BY name",
            group_id
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(Repository::try_from).collect()
    }

    async fn list_all(&self) -> Result<Vec<Repository>, DomainError> {
        let rows = sqlx::query_as!(RepositoryRow, "SELECT id, owner_id, name, group_id, description, disk_path, visibility, created_at FROM repositories")
            .fetch_all(&self.pool)
            .await
            .map_err(infra)?;
        rows.into_iter().map(Repository::try_from).collect()
    }

    async fn list_public(&self) -> Result<Vec<Uuid>, DomainError> {
        sqlx::query_scalar!("SELECT id FROM repositories WHERE visibility = 'public'")
            .fetch_all(&self.pool)
            .await
            .map_err(infra)
    }

    /// websearch_to_tsquery handles quoted phrases, OR and -term. A query that is only a negation matches most rows,
    /// capped by LIMIT. The 'simple' config (no stemming or stopwords) makes identifiers match exactly. `, id` breaks
    /// rank ties (names are only unique per owner or group): without it tied rows come back in no set order and
    /// the LIMIT cut would be unstable.
    async fn search(
        &self,
        ids: &[Uuid],
        query: &str,
        limit: i64,
    ) -> Result<Vec<Repository>, DomainError> {
        let rows = sqlx::query_as!(
            RepositoryRow,
            "SELECT id, owner_id, name, group_id, description, disk_path, visibility, created_at FROM repositories \
             WHERE id = ANY($1::uuid[]) AND search_vector @@ websearch_to_tsquery('simple', $2) \
             ORDER BY ts_rank_cd(search_vector, websearch_to_tsquery('simple', $2)) DESC, id \
             LIMIT $3",
            ids,
            query,
            limit,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter().map(Repository::try_from).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::test_support::seed_user;

    #[sqlx::test(migrations = "../../migrations")]
    async fn creating_then_finding_a_repository_by_owner_and_name_returns_it(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                format!("{owner_id}/hello.git"),
            )
            .await
            .unwrap();

        let found = store
            .find_by_owner_and_name(owner_id, "hello")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.name, "hello");
        assert_eq!(found.visibility, RepositoryVisibility::Private);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_unique_constraint_violation_maps_to_conflict_not_infrastructure(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "path-1".to_string(),
            )
            .await
            .unwrap();

        let result = store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "path-2".to_string(),
            )
            .await;

        assert!(
            matches!(result, Err(DomainError::Conflict(_))),
            "expected Conflict, got {result:?}"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_unique_constraint_violation_in_a_group_maps_to_a_group_scoped_conflict_message(
        pool: PgPool,
    ) {
        use crate::postgres::group_store::PostgresGroupStore;
        use ferrisgit_domain::group::{GroupStorePort, NewGroup};

        let owner_id = seed_user(&pool, "florian").await;
        let groups = PostgresGroupStore::new(pool.clone());
        let group = groups
            .create(NewGroup {
                parent_group_id: None,
                name: "acme".to_string(),
                description: String::new(),
                created_by: owner_id,
            })
            .await
            .unwrap();

        let store = PostgresRepositoryStore::new(pool);
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: Some(group.id),
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "path-1".to_string(),
            )
            .await
            .unwrap();

        let result = store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: Some(group.id),
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "path-2".to_string(),
            )
            .await;

        match result {
            Err(DomainError::Conflict(message)) => {
                assert_eq!(
                    message,
                    "a repository named 'hello' already exists in this group"
                );
            }
            other => panic!("expected a group-scoped Conflict, got {other:?}"),
        }
    }

    /// `UNIQUE (owner_id, name)` used to collide the personal and group namespaces, since group repos still carry
    /// `owner_id = <creator>`.
    #[sqlx::test(migrations = "../../migrations")]
    async fn a_group_repository_may_share_a_name_with_the_creators_personal_repository(
        pool: PgPool,
    ) {
        use crate::postgres::group_store::PostgresGroupStore;
        use ferrisgit_domain::group::{GroupStorePort, NewGroup};

        let owner_id = seed_user(&pool, "florian").await;
        let groups = PostgresGroupStore::new(pool.clone());
        let group = groups
            .create(NewGroup {
                parent_group_id: None,
                name: "acme".to_string(),
                description: String::new(),
                created_by: owner_id,
            })
            .await
            .unwrap();

        let store = PostgresRepositoryStore::new(pool);
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "api".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "personal-path".to_string(),
            )
            .await
            .unwrap();

        let group_repo = store
            .create(
                NewRepository {
                    owner_id,
                    name: "api".to_string(),
                    group_id: Some(group.id),
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "group-path".to_string(),
            )
            .await
            .unwrap();

        assert_eq!(group_repo.name, "api");
        assert_eq!(group_repo.group_id, Some(group.id));

        let other_group = groups
            .create(NewGroup {
                parent_group_id: None,
                name: "widgets".to_string(),
                description: String::new(),
                created_by: owner_id,
            })
            .await
            .unwrap();
        let other_group_repo = store
            .create(
                NewRepository {
                    owner_id,
                    name: "api".to_string(),
                    group_id: Some(other_group.id),
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "other-group-path".to_string(),
            )
            .await
            .unwrap();
        assert_eq!(other_group_repo.group_id, Some(other_group.id));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_for_owner_returns_only_that_owners_repositories(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let other_owner_id = seed_user(&pool, "other").await;
        let store = PostgresRepositoryStore::new(pool);
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "mine".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "p1".to_string(),
            )
            .await
            .unwrap();
        store
            .create(
                NewRepository {
                    owner_id: other_owner_id,
                    name: "theirs".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "p2".to_string(),
            )
            .await
            .unwrap();

        let repos = store.list_for_owner(owner_id).await.unwrap();
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].name, "mine");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_the_repository(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        let created = store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "path".to_string(),
            )
            .await
            .unwrap();

        let found = store.find_by_id(created.id).await.unwrap().unwrap();

        assert_eq!(found.name, "hello");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn finding_a_repository_by_group_and_name_returns_it(pool: PgPool) {
        use crate::postgres::group_store::PostgresGroupStore;
        use ferrisgit_domain::group::{GroupStorePort, NewGroup};

        let owner_id = seed_user(&pool, "florian").await;
        let groups = PostgresGroupStore::new(pool.clone());
        let group = groups
            .create(NewGroup {
                parent_group_id: None,
                name: "acme".to_string(),
                description: String::new(),
                created_by: owner_id,
            })
            .await
            .unwrap();

        let store = PostgresRepositoryStore::new(pool);
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: Some(group.id),
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                format!("{owner_id}/hello.git"),
            )
            .await
            .unwrap();

        let found = store
            .find_by_group_and_name(group.id, "hello")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.name, "hello");
        assert_eq!(found.group_id, Some(group.id));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_for_group_returns_only_that_groups_repositories(pool: PgPool) {
        use crate::postgres::group_store::PostgresGroupStore;
        use ferrisgit_domain::group::{GroupStorePort, NewGroup};

        let owner_id = seed_user(&pool, "florian").await;
        let groups = PostgresGroupStore::new(pool.clone());
        let group = groups
            .create(NewGroup {
                parent_group_id: None,
                name: "acme".to_string(),
                description: String::new(),
                created_by: owner_id,
            })
            .await
            .unwrap();
        let other_group = groups
            .create(NewGroup {
                parent_group_id: None,
                name: "other".to_string(),
                description: String::new(),
                created_by: owner_id,
            })
            .await
            .unwrap();

        let store = PostgresRepositoryStore::new(pool);
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "in-group".to_string(),
                    group_id: Some(group.id),
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                format!("{owner_id}/in-group.git"),
            )
            .await
            .unwrap();
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "elsewhere".to_string(),
                    group_id: Some(other_group.id),
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                format!("{owner_id}/elsewhere.git"),
            )
            .await
            .unwrap();
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "ungrouped".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                format!("{owner_id}/ungrouped.git"),
            )
            .await
            .unwrap();

        let repos = store.list_for_group(group.id).await.unwrap();
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].name, "in-group");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn search_ranks_a_name_match_above_a_description_only_match(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        let name_match = store
            .create(
                NewRepository {
                    owner_id,
                    name: "widget parser tool".to_string(),
                    group_id: None,
                    description: "does nothing special".to_string(),
                    visibility: RepositoryVisibility::Private,
                },
                "a.git".to_string(),
            )
            .await
            .unwrap();
        let description_match = store
            .create(
                NewRepository {
                    owner_id,
                    name: "unrelated".to_string(),
                    group_id: None,
                    description: "a widget parser tool for legacy data".to_string(),
                    visibility: RepositoryVisibility::Private,
                },
                "b.git".to_string(),
            )
            .await
            .unwrap();

        let results = store
            .search(
                &[name_match.id, description_match.id],
                "widget parser tool",
                8,
            )
            .await
            .unwrap();

        assert_eq!(results.len(), 2);
        assert_eq!(results[0].id, name_match.id);
        assert_eq!(results[1].id, description_match.id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn search_breaks_a_tied_rank_deterministically(pool: PgPool) {
        let owner_a = seed_user(&pool, "florian").await;
        let owner_b = seed_user(&pool, "alice").await;
        let store = PostgresRepositoryStore::new(pool);
        // Two owners so the names can be identical: an exact ts_rank_cd tie.
        let a = store
            .create(
                NewRepository {
                    owner_id: owner_a,
                    name: "widget".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "a.git".to_string(),
            )
            .await
            .unwrap();
        let b = store
            .create(
                NewRepository {
                    owner_id: owner_b,
                    name: "widget".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "b.git".to_string(),
            )
            .await
            .unwrap();

        let results = store.search(&[a.id, b.id], "widget", 8).await.unwrap();

        let mut expected = vec![a.id, b.id];
        expected.sort();
        assert_eq!(
            results.iter().map(|r| r.id).collect::<Vec<_>>(),
            expected,
            "tied-rank rows must come back in a stable, deterministic order"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn search_excludes_a_negated_term_while_still_matching_the_positive_one(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        let wanted = store
            .create(
                NewRepository {
                    owner_id,
                    name: "widget for external use".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "a.git".to_string(),
            )
            .await
            .unwrap();
        let excluded = store
            .create(
                NewRepository {
                    owner_id,
                    name: "widget for internal use".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "b.git".to_string(),
            )
            .await
            .unwrap();

        let results = store
            .search(&[wanted.id, excluded.id], "widget -internal", 8)
            .await
            .unwrap();

        assert_eq!(
            results.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![wanted.id],
            "a leading '-' must exclude repositories matching that term, per websearch_to_tsquery's own syntax"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn search_never_returns_a_repository_outside_the_given_ids(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        let in_scope = store
            .create(
                NewRepository {
                    owner_id,
                    name: "gadget".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "a.git".to_string(),
            )
            .await
            .unwrap();
        let out_of_scope = store
            .create(
                NewRepository {
                    owner_id,
                    name: "gadget-two".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "b.git".to_string(),
            )
            .await
            .unwrap();

        let results = store.search(&[in_scope.id], "gadget", 8).await.unwrap();

        assert_eq!(
            results.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![in_scope.id]
        );
        assert!(!results.iter().any(|r| r.id == out_of_scope.id));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_public_returns_every_public_repository_regardless_of_owner(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let other_owner_id = seed_user(&pool, "alice").await;
        let store = PostgresRepositoryStore::new(pool);
        let private_repo = store
            .create(
                NewRepository {
                    owner_id,
                    name: "private-one".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "a.git".to_string(),
            )
            .await
            .unwrap();
        let public_repo = store
            .create(
                NewRepository {
                    owner_id: other_owner_id,
                    name: "public-one".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Public,
                },
                "b.git".to_string(),
            )
            .await
            .unwrap();

        let results = store.list_public().await.unwrap();

        assert_eq!(results, vec![public_repo.id]);
        assert!(
            !results.contains(&private_repo.id),
            "a private repository must never be returned by list_public"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_repository_removes_it(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        let created = store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "path".to_string(),
            )
            .await
            .unwrap();

        store.delete(created.id).await.unwrap();

        assert!(store.find_by_id(created.id).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_an_unknown_repository_id_is_not_an_error(pool: PgPool) {
        let store = PostgresRepositoryStore::new(pool);

        store.delete(Uuid::new_v4()).await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_all_returns_every_repository_regardless_of_owner(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let other_owner_id = seed_user(&pool, "alice").await;
        let store = PostgresRepositoryStore::new(pool);
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "mine".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                "p1".to_string(),
            )
            .await
            .unwrap();
        store
            .create(
                NewRepository {
                    owner_id: other_owner_id,
                    name: "theirs".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Public,
                },
                "p2".to_string(),
            )
            .await
            .unwrap();

        let repos = store.list_all().await.unwrap();
        assert_eq!(repos.len(), 2);
    }

    async fn seed_repository(store: &PostgresRepositoryStore, owner_id: Uuid) -> Repository {
        store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: "avant".to_string(),
                    visibility: RepositoryVisibility::Private,
                },
                "p".to_string(),
            )
            .await
            .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_details_changes_only_what_is_given_and_never_the_name(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        let repo = seed_repository(&store, owner_id).await;

        let visibility_only = store
            .update_details(repo.id, None, Some(RepositoryVisibility::Public))
            .await
            .unwrap();
        assert_eq!(visibility_only.visibility, RepositoryVisibility::Public);
        assert_eq!(visibility_only.description, "avant");

        let description_only = store
            .update_details(repo.id, Some("après".to_string()), None)
            .await
            .unwrap();
        assert_eq!(description_only.description, "après");
        assert_eq!(description_only.visibility, RepositoryVisibility::Public);

        let emptied = store
            .update_details(repo.id, Some(String::new()), None)
            .await
            .unwrap();
        assert_eq!(emptied.description, "");

        let stored = store.find_by_id(repo.id).await.unwrap().unwrap();
        assert_eq!(stored.name, "hello");
        assert_eq!(stored.owner_id, owner_id);
        assert_eq!(stored.disk_path, "p");
        assert_eq!(stored.visibility, RepositoryVisibility::Public);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_details_moves_a_repository_in_and_out_of_the_public_list(pool: PgPool) {
        let owner_id = seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool);
        let repo = seed_repository(&store, owner_id).await;
        assert!(store.list_public().await.unwrap().is_empty());

        store
            .update_details(repo.id, None, Some(RepositoryVisibility::Public))
            .await
            .unwrap();
        assert_eq!(store.list_public().await.unwrap(), vec![repo.id]);

        store
            .update_details(repo.id, None, Some(RepositoryVisibility::Private))
            .await
            .unwrap();
        assert!(store.list_public().await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_details_on_an_unknown_repository_is_not_found(pool: PgPool) {
        let store = PostgresRepositoryStore::new(pool);

        let result = store
            .update_details(Uuid::new_v4(), Some("x".to_string()), None)
            .await;

        assert!(matches!(result, Err(DomainError::NotFound(_))));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_renamed_repository_is_found_again_through_its_old_name_until_that_name_is_taken(
        pool: PgPool,
    ) {
        let owner_id = crate::postgres::test_support::seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool.clone());
        let repo = store
            .create(
                NewRepository {
                    owner_id,
                    name: "hello".to_string(),
                    group_id: None,
                    description: String::new(),
                    visibility: RepositoryVisibility::Private,
                },
                format!("{owner_id}/hello.git"),
            )
            .await
            .unwrap();
        sqlx::query("INSERT INTO wikis (repository_id, disk_path) VALUES ($1, $2)")
            .bind(repo.id)
            .bind(format!("{owner_id}/hello.wiki.git"))
            .execute(&pool)
            .await
            .unwrap();

        let renamed = store
            .relocate(
                repo.id,
                RepositoryRelocation {
                    name: "world".to_string(),
                    owner_id,
                    group_id: None,
                    disk_path: format!("{owner_id}/world.git"),
                },
            )
            .await
            .unwrap();

        assert_eq!(renamed.name, "world");
        assert_eq!(renamed.disk_path, format!("{owner_id}/world.git"));
        let wiki_path: String =
            sqlx::query_scalar("SELECT disk_path FROM wikis WHERE repository_id = $1")
                .bind(repo.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(wiki_path, format!("{owner_id}/world.wiki.git"));
        assert!(
            store
                .find_by_owner_and_name(owner_id, "hello")
                .await
                .unwrap()
                .is_none()
        );
        let redirected = store
            .find_redirect_by_owner_and_name(owner_id, "hello")
            .await
            .unwrap()
            .expect("the old name redirects");
        assert_eq!(redirected.id, repo.id);

        // Renamed back: the redirect at "hello" is spent, and "world" now redirects.
        store
            .relocate(
                repo.id,
                RepositoryRelocation {
                    name: "hello".to_string(),
                    owner_id,
                    group_id: None,
                    disk_path: format!("{owner_id}/hello.git"),
                },
            )
            .await
            .unwrap();
        assert!(
            store
                .find_redirect_by_owner_and_name(owner_id, "hello")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            store
                .find_redirect_by_owner_and_name(owner_id, "world")
                .await
                .unwrap()
                .map(|r| r.id),
            Some(repo.id)
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn moving_onto_a_taken_path_is_a_conflict_and_changes_nothing(pool: PgPool) {
        let owner_id = crate::postgres::test_support::seed_user(&pool, "florian").await;
        let store = PostgresRepositoryStore::new(pool.clone());
        let new = |name: &str| NewRepository {
            owner_id,
            name: name.to_string(),
            group_id: None,
            description: String::new(),
            visibility: RepositoryVisibility::Private,
        };
        let hello = store
            .create(new("hello"), format!("{owner_id}/hello.git"))
            .await
            .unwrap();
        store
            .create(new("world"), format!("{owner_id}/world.git"))
            .await
            .unwrap();

        let result = store
            .relocate(
                hello.id,
                RepositoryRelocation {
                    name: "world".to_string(),
                    owner_id,
                    group_id: None,
                    disk_path: format!("{owner_id}/world.git"),
                },
            )
            .await;

        assert!(
            matches!(result, Err(DomainError::Conflict(_))),
            "{result:?}"
        );
        assert_eq!(
            store.find_by_id(hello.id).await.unwrap().unwrap().name,
            "hello"
        );
        assert!(
            store
                .find_redirect_by_owner_and_name(owner_id, "hello")
                .await
                .unwrap()
                .is_none()
        );
    }
}
