use std::collections::HashMap;

use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue_type::{
    IssueField, IssueLevel, IssueTypeConversion, IssueTypeDefinition, IssueTypeLayer,
    IssueTypeScheme, IssueTypeScope, IssueTypeStorePort,
};
use sqlx::PgPool;
use sqlx::types::Json;
use uuid::Uuid;

use crate::error::infra;

pub struct PostgresIssueTypeStore {
    pool: PgPool,
}

impl PostgresIssueTypeStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// The two columns of a scope, one of them null.
fn columns(scope: IssueTypeScope) -> (Option<Uuid>, Option<Uuid>) {
    match scope {
        IssueTypeScope::Repository(id) => (Some(id), None),
        IssueTypeScope::Group(id) => (None, Some(id)),
    }
}

#[async_trait]
impl IssueTypeStorePort for PostgresIssueTypeStore {
    async fn layers(&self, scopes: &[IssueTypeScope]) -> Result<Vec<IssueTypeLayer>, DomainError> {
        // Repository and group ids are both random: one list finds the rows of either.
        let ids: Vec<Uuid> = scopes
            .iter()
            .map(|scope| match scope {
                IssueTypeScope::Repository(id) | IssueTypeScope::Group(id) => *id,
            })
            .collect();
        let types = sqlx::query!(
            "SELECT COALESCE(repository_id, group_id) AS \"scope_id!\", key, name, description, icon, color, level, template, \
                    fields AS \"fields: Json<Vec<IssueField>>\" \
             FROM issue_types WHERE repository_id = ANY($1) OR group_id = ANY($1) ORDER BY created_at, key",
            &ids,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        let mut types_of: HashMap<Uuid, Vec<IssueTypeDefinition>> = HashMap::new();
        for row in types {
            types_of
                .entry(row.scope_id)
                .or_default()
                .push(IssueTypeDefinition {
                    key: row.key,
                    name: row.name,
                    description: row.description,
                    icon: row.icon,
                    color: row.color,
                    level: IssueLevel::parse(&row.level)?,
                    template: row.template,
                    fields: row.fields.0,
                });
        }
        let schemes = sqlx::query!(
            "SELECT COALESCE(repository_id, group_id) AS \"scope_id!\", type_order, disabled, default_key \
             FROM issue_type_schemes WHERE repository_id = ANY($1) OR group_id = ANY($1)",
            &ids,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        let mut scheme_of: HashMap<Uuid, IssueTypeScheme> = schemes
            .into_iter()
            .map(|row| {
                let scheme = IssueTypeScheme {
                    order: row.type_order,
                    disabled: row.disabled,
                    default_key: row.default_key,
                };
                (row.scope_id, scheme)
            })
            .collect();
        Ok(scopes
            .iter()
            .zip(ids)
            .map(|(scope, id)| IssueTypeLayer {
                scope: *scope,
                types: types_of.remove(&id).unwrap_or_default(),
                scheme: scheme_of.remove(&id),
            })
            .collect())
    }

    async fn save(
        &self,
        scope: IssueTypeScope,
        definition: &IssueTypeDefinition,
    ) -> Result<(), DomainError> {
        let (repository_id, group_id) = columns(scope);
        let mut tx = self.pool.begin().await.map_err(infra)?;
        // `ON CONFLICT` names one constraint, and a scope is one of two.
        let updated = sqlx::query!(
            "UPDATE issue_types SET name = $4, description = $5, icon = $6, color = $7, template = $8, fields = $9 \
             WHERE key = $3 AND (repository_id = $1 OR group_id = $2)",
            repository_id,
            group_id,
            definition.key,
            definition.name,
            definition.description,
            definition.icon,
            definition.color,
            definition.template,
            Json(&definition.fields) as _,
        )
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        if updated.rows_affected() == 0 {
            sqlx::query!(
                "INSERT INTO issue_types (repository_id, group_id, key, name, description, icon, color, level, template, fields) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
                repository_id,
                group_id,
                definition.key,
                definition.name,
                definition.description,
                definition.icon,
                definition.color,
                definition.level.as_str(),
                definition.template,
                Json(&definition.fields) as _,
            )
            .execute(&mut *tx)
            .await
            .map_err(crate::error::conflict_on_duplicate(|| {
                format!("there is already a type {} here", definition.key)
            }))?;
        }
        tx.commit().await.map_err(infra)
    }

    async fn delete(
        &self,
        scope: IssueTypeScope,
        key: &str,
        conversion: Option<&IssueTypeConversion>,
    ) -> Result<(), DomainError> {
        let (repository_id, group_id) = columns(scope);
        let mut tx = self.pool.begin().await.map_err(infra)?;
        sqlx::query!(
            "DELETE FROM issue_types WHERE key = $3 AND (repository_id = $1 OR group_id = $2)",
            repository_id,
            group_id,
            key,
        )
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        if let Some(conversion) = conversion {
            sqlx::query!(
                "UPDATE issues SET kind = $3 WHERE repository_id = ANY($1) AND kind = $2",
                &conversion.repository_ids,
                key,
                conversion.to,
            )
            .execute(&mut *tx)
            .await
            .map_err(infra)?;
        }
        tx.commit().await.map_err(infra)
    }

    async fn set_scheme(
        &self,
        scope: IssueTypeScope,
        scheme: Option<&IssueTypeScheme>,
    ) -> Result<(), DomainError> {
        let (repository_id, group_id) = columns(scope);
        let mut tx = self.pool.begin().await.map_err(infra)?;
        sqlx::query!(
            "DELETE FROM issue_type_schemes WHERE repository_id = $1 OR group_id = $2",
            repository_id,
            group_id,
        )
        .execute(&mut *tx)
        .await
        .map_err(infra)?;
        if let Some(scheme) = scheme {
            sqlx::query!(
                "INSERT INTO issue_type_schemes (repository_id, group_id, type_order, disabled, default_key) \
                 VALUES ($1, $2, $3, $4, $5)",
                repository_id,
                group_id,
                &scheme.order,
                &scheme.disabled,
                scheme.default_key,
            )
            .execute(&mut *tx)
            .await
            .map_err(crate::error::conflict_on_duplicate(|| {
                "the order of the types was just changed by someone else".to_string()
            }))?;
        }
        tx.commit().await.map_err(infra)
    }

    async fn usage(&self, scope: IssueTypeScope) -> Result<HashMap<String, i64>, DomainError> {
        let (repository_id, group_id) = columns(scope);
        let rows = sqlx::query!(
            "WITH RECURSIVE tree AS ( \
                 SELECT id FROM groups WHERE id = $2 \
                 UNION ALL SELECT g.id FROM groups g JOIN tree ON g.parent_group_id = tree.id \
             ) \
             SELECT i.kind, COUNT(*) AS \"issues!\" FROM issues i \
             WHERE i.repository_id IN ( \
                 SELECT id FROM repositories WHERE id = $1 OR group_id IN (SELECT id FROM tree) \
             ) GROUP BY i.kind",
            repository_id,
            group_id,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(rows.into_iter().map(|row| (row.kind, row.issues)).collect())
    }

    async fn repositories_using(
        &self,
        scope: IssueTypeScope,
        key: &str,
    ) -> Result<Vec<Uuid>, DomainError> {
        let (repository_id, group_id) = columns(scope);
        sqlx::query_scalar!(
            "WITH RECURSIVE tree AS ( \
                 SELECT id FROM groups WHERE id = $2 \
                 UNION ALL SELECT g.id FROM groups g JOIN tree ON g.parent_group_id = tree.id \
             ) \
             SELECT r.id FROM repositories r \
             WHERE (r.id = $1 OR r.group_id IN (SELECT id FROM tree)) \
               AND EXISTS (SELECT 1 FROM issues i WHERE i.repository_id = r.id AND i.kind = $3)",
            repository_id,
            group_id,
            key,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(infra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::issue_store::PostgresIssueStore;
    use crate::postgres::test_support::{seed_repository, seed_user};
    use ferrisgit_domain::issue::{IssueStorePort, NewIssue};
    use ferrisgit_domain::issue_type::IssueFieldKind;

    fn incident() -> IssueTypeDefinition {
        IssueTypeDefinition {
            key: "incident".to_string(),
            name: "Incident".to_string(),
            description: "Something is down".to_string(),
            icon: "flag".to_string(),
            color: "#112233".to_string(),
            level: IssueLevel::Standard,
            template: "## Impact".to_string(),
            fields: vec![IssueField {
                key: "severity".to_string(),
                name: "Severity".to_string(),
                kind: IssueFieldKind::Select,
                required: true,
                options: vec!["Low".to_string(), "High".to_string()],
            }],
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_scope_gets_back_its_types_and_its_scheme_only(pool: PgPool) {
        let owner_id = seed_user(&pool, "owner").await;
        let here = IssueTypeScope::Repository(seed_repository(&pool, owner_id, "here").await);
        let there = IssueTypeScope::Repository(seed_repository(&pool, owner_id, "there").await);
        let store = PostgresIssueTypeStore::new(pool);
        let scheme = IssueTypeScheme {
            order: vec!["incident".to_string()],
            disabled: vec!["bug".to_string()],
            default_key: Some("incident".to_string()),
        };
        store.save(here, &incident()).await.unwrap();
        store.set_scheme(here, Some(&scheme)).await.unwrap();

        let layers = store.layers(&[there, here]).await.unwrap();
        assert_eq!(layers[0].scope, there);
        assert!(layers[0].types.is_empty() && layers[0].scheme.is_none());
        assert_eq!(layers[1].types, [incident()]);
        assert_eq!(layers[1].scheme, Some(scheme));

        let renamed = IssueTypeDefinition {
            name: "Outage".to_string(),
            fields: Vec::new(),
            ..incident()
        };
        store.save(here, &renamed).await.unwrap();
        store.set_scheme(here, None).await.unwrap();
        let layers = store.layers(&[here]).await.unwrap();
        assert_eq!(layers[0].types, [renamed]);
        assert_eq!(layers[0].scheme, None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_group_reaches_the_repositories_of_its_subgroups(pool: PgPool) {
        let owner_id = seed_user(&pool, "owner").await;
        let inside = seed_repository(&pool, owner_id, "inside").await;
        let outside = seed_repository(&pool, owner_id, "outside").await;
        let parent: Uuid = sqlx::query_scalar(
            "INSERT INTO groups (name, description, created_by) VALUES ('team', '', $1) RETURNING id",
        )
        .bind(owner_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let child: Uuid = sqlx::query_scalar(
            "INSERT INTO groups (parent_group_id, name, description, created_by) VALUES ($1, 'sub', '', $2) RETURNING id",
        )
        .bind(parent)
        .bind(owner_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE repositories SET group_id = $1 WHERE id = $2")
            .bind(child)
            .bind(inside)
            .execute(&pool)
            .await
            .unwrap();
        let issues = PostgresIssueStore::new(pool.clone());
        for (repository_id, kind) in [(inside, "incident"), (inside, "bug"), (outside, "incident")]
        {
            issues
                .create(NewIssue {
                    repository_id,
                    author_id: owner_id,
                    title: kind.to_string(),
                    description: String::new(),
                    kind: kind.to_string(),
                    parent_issue_id: None,
                    fields: Default::default(),
                })
                .await
                .unwrap();
        }
        let store = PostgresIssueTypeStore::new(pool);
        let group = IssueTypeScope::Group(parent);
        store.save(group, &incident()).await.unwrap();

        assert_eq!(
            store.usage(group).await.unwrap(),
            HashMap::from([("incident".to_string(), 1), ("bug".to_string(), 1)])
        );
        assert_eq!(
            store.repositories_using(group, "incident").await.unwrap(),
            [inside]
        );

        let conversion = IssueTypeConversion {
            repository_ids: vec![inside],
            to: "bug".to_string(),
        };
        store
            .delete(group, "incident", Some(&conversion))
            .await
            .unwrap();
        assert!(store.layers(&[group]).await.unwrap()[0].types.is_empty());
        let kind_in = async |repository_id| {
            let first = issues.find_by_number(repository_id, 1).await.unwrap();
            first.unwrap().kind
        };
        assert_eq!(kind_in(inside).await, "bug");
        assert_eq!(kind_in(outside).await, "incident", "not under the group");
    }
}
