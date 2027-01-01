use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue_type::{
    IssueTypeConversion, IssueTypeDefinition, IssueTypeLayer, IssueTypeScheme, IssueTypeScope,
    IssueTypeStorePort,
};
use uuid::Uuid;

/// Knows which repositories use a type only from what the test says.
#[derive(Default)]
pub struct FakeIssueTypes {
    layers: Mutex<HashMap<IssueTypeScope, IssueTypeLayer>>,
    using: Mutex<Vec<(Uuid, String)>>,
    conversions: Mutex<Vec<IssueTypeConversion>>,
}

impl FakeIssueTypes {
    pub fn use_in(&self, repository_id: Uuid, key: &str) {
        self.using
            .lock()
            .unwrap()
            .push((repository_id, key.to_string()));
    }

    pub fn conversions(&self) -> Vec<IssueTypeConversion> {
        self.conversions.lock().unwrap().clone()
    }

    fn change(&self, scope: IssueTypeScope, change: impl FnOnce(&mut IssueTypeLayer)) {
        let mut layers = self.layers.lock().unwrap();
        change(layers.entry(scope).or_insert_with(|| empty(scope)));
    }
}

fn empty(scope: IssueTypeScope) -> IssueTypeLayer {
    IssueTypeLayer {
        scope,
        types: Vec::new(),
        scheme: None,
    }
}

#[async_trait]
impl IssueTypeStorePort for FakeIssueTypes {
    async fn layers(&self, scopes: &[IssueTypeScope]) -> Result<Vec<IssueTypeLayer>, DomainError> {
        let layers = self.layers.lock().unwrap();
        Ok(scopes
            .iter()
            .map(|scope| layers.get(scope).cloned().unwrap_or_else(|| empty(*scope)))
            .collect())
    }

    async fn save(
        &self,
        scope: IssueTypeScope,
        definition: &IssueTypeDefinition,
    ) -> Result<(), DomainError> {
        self.change(scope, |layer| {
            match layer
                .types
                .iter_mut()
                .find(|kept| kept.key == definition.key)
            {
                Some(kept) => *kept = definition.clone(),
                None => layer.types.push(definition.clone()),
            }
        });
        Ok(())
    }

    async fn delete(
        &self,
        scope: IssueTypeScope,
        key: &str,
        conversion: Option<&IssueTypeConversion>,
    ) -> Result<(), DomainError> {
        self.change(scope, |layer| layer.types.retain(|kept| kept.key != key));
        self.conversions.lock().unwrap().extend(conversion.cloned());
        Ok(())
    }

    async fn set_scheme(
        &self,
        scope: IssueTypeScope,
        scheme: Option<&IssueTypeScheme>,
    ) -> Result<(), DomainError> {
        self.change(scope, |layer| layer.scheme = scheme.cloned());
        Ok(())
    }

    async fn usage(&self, _scope: IssueTypeScope) -> Result<HashMap<String, i64>, DomainError> {
        Ok(HashMap::new())
    }

    /// Whatever the scope: a test only names the repositories under it.
    async fn repositories_using(
        &self,
        _scope: IssueTypeScope,
        key: &str,
    ) -> Result<Vec<Uuid>, DomainError> {
        Ok(self
            .using
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, used)| used == key)
            .map(|(repository_id, _)| *repository_id)
            .collect())
    }
}
