use std::collections::HashMap;
use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::group::GroupStorePort;
use ferrisgit_domain::issue_type::{
    IssueTypeConversion, IssueTypeDefinition, IssueTypeLayer, IssueTypeScheme, IssueTypeScope,
    IssueTypeStorePort, IssueTypes, check_room_for_a_type, free_key,
};
use ferrisgit_domain::repository::{Repository, RepositoryStorePort};
use uuid::Uuid;

/// Whose types are read or changed.
#[derive(Clone, Copy)]
pub enum IssueTypeOwner<'a> {
    Repository(&'a Repository),
    Group(Uuid),
}

impl IssueTypeOwner<'_> {
    pub fn scope(self) -> IssueTypeScope {
        match self {
            IssueTypeOwner::Repository(repository) => IssueTypeScope::Repository(repository.id),
            IssueTypeOwner::Group(id) => IssueTypeScope::Group(id),
        }
    }
}

async fn layers_of(
    types: &dyn IssueTypeStorePort,
    groups: &dyn GroupStorePort,
    owner: IssueTypeOwner<'_>,
) -> Result<Vec<IssueTypeLayer>, DomainError> {
    let nearest_group = match owner {
        IssueTypeOwner::Repository(repository) => repository.group_id,
        IssueTypeOwner::Group(id) => Some(id),
    };
    let mut scopes: Vec<IssueTypeScope> = match nearest_group {
        Some(id) => groups
            .ancestor_chain(id)
            .await?
            .into_iter()
            .map(|group| IssueTypeScope::Group(group.id))
            .collect(),
        None => Vec::new(),
    };
    if let IssueTypeOwner::Repository(repository) = owner {
        scopes.push(IssueTypeScope::Repository(repository.id));
    }
    types.layers(&scopes).await
}

/// The types in force in a repository or a group.
pub async fn issue_types_of(
    types: &dyn IssueTypeStorePort,
    groups: &dyn GroupStorePort,
    owner: IssueTypeOwner<'_>,
) -> Result<IssueTypes, DomainError> {
    Ok(IssueTypes::resolve(&layers_of(types, groups, owner).await?))
}

/// Changes the types of a repository, or those a group gives to everything under it.
pub struct ManageIssueTypesUseCase {
    types: Arc<dyn IssueTypeStorePort>,
    groups: Arc<dyn GroupStorePort>,
    repositories: Arc<dyn RepositoryStorePort>,
}

impl ManageIssueTypesUseCase {
    pub fn new(
        types: Arc<dyn IssueTypeStorePort>,
        groups: Arc<dyn GroupStorePort>,
        repositories: Arc<dyn RepositoryStorePort>,
    ) -> Self {
        Self {
            types,
            groups,
            repositories,
        }
    }

    async fn layers(&self, owner: IssueTypeOwner<'_>) -> Result<Vec<IssueTypeLayer>, DomainError> {
        layers_of(self.types.as_ref(), self.groups.as_ref(), owner).await
    }

    pub async fn list(&self, owner: IssueTypeOwner<'_>) -> Result<IssueTypes, DomainError> {
        Ok(IssueTypes::resolve(&self.layers(owner).await?))
    }

    pub async fn usage(
        &self,
        owner: IssueTypeOwner<'_>,
    ) -> Result<HashMap<String, i64>, DomainError> {
        self.types.usage(owner.scope()).await
    }

    /// The key is made from the name, whatever `definition` holds. Gives the key back.
    pub async fn create(
        &self,
        owner: IssueTypeOwner<'_>,
        definition: IssueTypeDefinition,
    ) -> Result<String, DomainError> {
        let mut definition = definition.checked()?;
        let layers = self.layers(owner).await?;
        check_room_for_a_type(layers.last().map_or(0, |own| own.types.len()))?;
        let known = IssueTypes::resolve(&layers);
        definition.key = free_key(&definition.name, "type", |key| known.find(key).is_some());
        self.types.save(owner.scope(), &definition).await?;
        Ok(definition.key)
    }

    /// Changes a type of this scope, or redefines here one that comes from above. Its level stays: the issues that have it
    /// are already placed.
    pub async fn update(
        &self,
        owner: IssueTypeOwner<'_>,
        definition: IssueTypeDefinition,
    ) -> Result<(), DomainError> {
        let layers = self.layers(owner).await?;
        let known = IssueTypes::resolve(&layers);
        let current = known
            .find(&definition.key)
            .ok_or_else(|| DomainError::NotFound("issue type".to_string()))?;
        if current.definition.level != definition.level {
            return Err(DomainError::Validation(
                "the level of a type can't change: create another type, then convert the issues"
                    .to_string(),
            ));
        }
        let definition = definition.checked()?;
        let own = layers.last().map_or(&[][..], |own| &own.types);
        if !own.iter().any(|kept| kept.key == definition.key) {
            check_room_for_a_type(own.len())?;
        }
        self.types.save(owner.scope(), &definition).await
    }

    /// Removes what this scope defines. A redefined type gets its inherited definition back; otherwise the issues that have
    /// it need `replacement`, a type of the same level.
    pub async fn delete(
        &self,
        owner: IssueTypeOwner<'_>,
        key: &str,
        replacement: Option<&str>,
    ) -> Result<(), DomainError> {
        let scope = owner.scope();
        let layers = self.layers(owner).await?;
        let removed = layers
            .last()
            .and_then(|own| own.types.iter().find(|kept| kept.key == key))
            .cloned();
        let Some(removed) = removed else {
            return Err(match IssueTypes::resolve(&layers).find(key) {
                Some(_) => DomainError::Validation(
                    "this type isn't defined here: stop offering it instead of deleting it"
                        .to_string(),
                ),
                None => DomainError::NotFound("issue type".to_string()),
            });
        };

        let mut orphans = Vec::new();
        for repository_id in self.types.repositories_using(scope, key).await? {
            let Some(repository) = self.repositories.find_by_id(repository_id).await? else {
                continue;
            };
            let layers = self.layers(IssueTypeOwner::Repository(&repository)).await?;
            let left = IssueTypes::resolve(&without(layers, scope, key));
            if !left
                .find(key)
                .is_some_and(|known| known.definition.level == removed.level)
            {
                orphans.push(repository_id);
            }
        }
        if orphans.is_empty() {
            return self.types.delete(scope, key, None).await;
        }

        let Some(replacement) = replacement else {
            return Err(DomainError::Conflict(format!(
                "issues still have the type {}: give the one that replaces it",
                removed.name
            )));
        };
        let left = IssueTypes::resolve(&without(layers, scope, key));
        if !left
            .find(replacement)
            .is_some_and(|known| known.definition.level == removed.level)
        {
            return Err(DomainError::Validation(format!(
                "{replacement} can't replace this type: it must exist here and have the same level"
            )));
        }
        let conversion = IssueTypeConversion {
            repository_ids: orphans,
            to: replacement.to_string(),
        };
        self.types.delete(scope, key, Some(&conversion)).await
    }

    /// `None` goes back to what is inherited.
    pub async fn set_scheme(
        &self,
        owner: IssueTypeOwner<'_>,
        scheme: Option<IssueTypeScheme>,
    ) -> Result<(), DomainError> {
        if let Some(scheme) = &scheme {
            self.list(owner).await?.check_scheme(scheme)?;
        }
        self.types.set_scheme(owner.scope(), scheme.as_ref()).await
    }
}

fn without(
    mut layers: Vec<IssueTypeLayer>,
    scope: IssueTypeScope,
    key: &str,
) -> Vec<IssueTypeLayer> {
    for layer in &mut layers {
        if layer.scope == scope {
            layer.types.retain(|kept| kept.key != key);
        }
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeGroups, FakeIssueTypes, FakeRepositories};
    use crate::use_cases::fixtures;
    use ferrisgit_domain::issue_type::IssueLevel;

    struct Setup {
        types: Arc<FakeIssueTypes>,
        use_case: ManageIssueTypesUseCase,
        group_id: Uuid,
        /// Both are in the group.
        repository: Repository,
        other: Repository,
    }

    impl Setup {
        fn new() -> Self {
            let group = fixtures::group(None, "team");
            let in_group = || Repository {
                group_id: Some(group.id),
                ..fixtures::repository_with_id(Uuid::new_v4(), Uuid::new_v4())
            };
            let (repository, other) = (in_group(), in_group());
            let types = Arc::new(FakeIssueTypes::default());
            Self {
                use_case: ManageIssueTypesUseCase::new(
                    types.clone(),
                    Arc::new(FakeGroups::new(vec![group.clone()])),
                    Arc::new(FakeRepositories::new(vec![
                        repository.clone(),
                        other.clone(),
                    ])),
                ),
                types,
                group_id: group.id,
                repository,
                other,
            }
        }

        fn group(&self) -> IssueTypeOwner<'_> {
            IssueTypeOwner::Group(self.group_id)
        }

        fn repository(&self) -> IssueTypeOwner<'_> {
            IssueTypeOwner::Repository(&self.repository)
        }

        async fn name_of(&self, owner: IssueTypeOwner<'_>, key: &str) -> Option<String> {
            let types = self.use_case.list(owner).await.unwrap();
            types.find(key).map(|known| known.definition.name.clone())
        }
    }

    fn definition(key: &str, name: &str, level: IssueLevel) -> IssueTypeDefinition {
        IssueTypeDefinition {
            key: key.to_string(),
            name: name.to_string(),
            description: String::new(),
            icon: "flag".to_string(),
            color: "#112233".to_string(),
            level,
            template: String::new(),
            fields: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_type_of_the_group_is_in_its_repositories_which_can_redefine_it() {
        let setup = Setup::new();
        let incident = || definition("", "Incident", IssueLevel::Standard);
        let key = setup
            .use_case
            .create(setup.group(), incident())
            .await
            .unwrap();
        assert_eq!(key, "incident");
        assert_eq!(
            setup.name_of(setup.repository(), "incident").await,
            Some("Incident".to_string())
        );
        let second = setup
            .use_case
            .create(setup.repository(), incident())
            .await
            .unwrap();
        assert_eq!(second, "incident-2", "the group's key is taken");

        let here = definition("incident", "Outage", IssueLevel::Standard);
        setup
            .use_case
            .update(setup.repository(), here)
            .await
            .unwrap();
        assert_eq!(
            setup.name_of(setup.repository(), "incident").await,
            Some("Outage".to_string())
        );
        assert_eq!(
            setup
                .name_of(IssueTypeOwner::Repository(&setup.other), "incident")
                .await,
            Some("Incident".to_string())
        );

        setup.types.use_in(setup.repository.id, "incident");
        setup
            .use_case
            .delete(setup.repository(), "incident", None)
            .await
            .unwrap();
        assert_eq!(
            setup.name_of(setup.repository(), "incident").await,
            Some("Incident".to_string()),
            "the group's is back, and no issue had to change"
        );
        assert!(setup.types.conversions().is_empty());
    }

    #[tokio::test]
    async fn the_level_of_a_type_stays() {
        let setup = Setup::new();
        let result = setup
            .use_case
            .update(
                setup.repository(),
                definition("bug", "Bug", IssueLevel::Epic),
            )
            .await;
        assert!(matches!(result, Err(DomainError::Validation(_))));
        let result = setup
            .use_case
            .update(
                setup.repository(),
                definition("story", "Story", IssueLevel::Standard),
            )
            .await;
        assert!(matches!(result, Err(DomainError::NotFound(_))));
    }

    #[tokio::test]
    async fn deleting_a_used_type_converts_the_issues_that_lose_it() {
        let setup = Setup::new();
        let incident = definition("", "Incident", IssueLevel::Standard);
        setup
            .use_case
            .create(setup.group(), incident)
            .await
            .unwrap();
        // The other repository has its own definition, which stays.
        let own = definition("incident", "Outage", IssueLevel::Standard);
        setup
            .use_case
            .update(IssueTypeOwner::Repository(&setup.other), own)
            .await
            .unwrap();
        setup.types.use_in(setup.repository.id, "incident");
        setup.types.use_in(setup.other.id, "incident");

        let delete = async |replacement| {
            setup
                .use_case
                .delete(setup.group(), "incident", replacement)
                .await
        };
        assert!(matches!(delete(None).await, Err(DomainError::Conflict(_))));
        for wrong in ["epic", "story", "incident"] {
            let refused = delete(Some(wrong)).await;
            assert!(
                matches!(refused, Err(DomainError::Validation(_))),
                "{wrong}"
            );
        }
        delete(Some("bug")).await.unwrap();
        assert_eq!(
            setup.types.conversions(),
            [IssueTypeConversion {
                repository_ids: vec![setup.repository.id],
                to: "bug".to_string()
            }]
        );
    }

    #[tokio::test]
    async fn only_what_is_defined_here_is_deleted() {
        let setup = Setup::new();
        let result = setup.use_case.delete(setup.group(), "bug", None).await;
        assert!(matches!(result, Err(DomainError::Validation(_))));
        let result = setup.use_case.delete(setup.group(), "story", None).await;
        assert!(matches!(result, Err(DomainError::NotFound(_))));
    }

    #[tokio::test]
    async fn a_scheme_is_checked_then_forgotten() {
        let setup = Setup::new();
        let scheme = |disabled: &[&str]| {
            Some(IssueTypeScheme {
                disabled: disabled.iter().map(ToString::to_string).collect(),
                ..IssueTypeScheme::default()
            })
        };
        let set = async |scheme| setup.use_case.set_scheme(setup.repository(), scheme).await;
        assert!(set(scheme(&["bug", "feature", "task"])).await.is_err());

        set(scheme(&["bug"])).await.unwrap();
        let types = setup.use_case.list(setup.repository()).await.unwrap();
        assert!(!types.find("bug").unwrap().enabled);
        set(None).await.unwrap();
        let types = setup.use_case.list(setup.repository()).await.unwrap();
        assert!(types.find("bug").unwrap().enabled);
    }
}
