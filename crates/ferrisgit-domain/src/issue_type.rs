//! The types an issue can have. Every repository starts with the built-in ones; its groups and then the repository itself
//! add their own, or redefine an inherited one under the same key.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::error::DomainError;
use crate::text_limits::{check_text, check_title};

/// The icons a type can have: the interface draws these.
pub const ISSUE_TYPE_ICONS: [&str; 36] = [
    "bug",
    "sparkles",
    "square-check",
    "layers",
    "list-todo",
    "circle-dot",
    "activity",
    "alert-circle",
    "alert-triangle",
    "book-open",
    "calendar",
    "circle-help",
    "clock",
    "code",
    "download",
    "file",
    "flag",
    "flask-conical",
    "git-branch",
    "globe",
    "image",
    "info",
    "key",
    "link",
    "lock",
    "mail",
    "message-circle",
    "refresh-cw",
    "server",
    "settings",
    "shield-alert",
    "shield-check",
    "smartphone",
    "star",
    "tag",
    "terminal",
];

const MAX_TYPES_PER_SCOPE: usize = 50;
const MAX_FIELDS: usize = 30;
const MAX_OPTIONS: usize = 100;
const MAX_KEY_CHARS: usize = 60;

fn invalid(message: impl Into<String>) -> DomainError {
    DomainError::Validation(message.into())
}

/// Where a type stands: an issue's parent is exactly one level above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueLevel {
    Epic,
    Standard,
    Subtask,
}

impl IssueLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            IssueLevel::Epic => "epic",
            IssueLevel::Standard => "standard",
            IssueLevel::Subtask => "subtask",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "epic" => Ok(IssueLevel::Epic),
            "standard" => Ok(IssueLevel::Standard),
            "subtask" => Ok(IssueLevel::Subtask),
            other => Err(invalid(format!("unknown issue level: {other}"))),
        }
    }

    pub fn of_parent(self) -> Option<Self> {
        match self {
            IssueLevel::Epic => None,
            IssueLevel::Standard => Some(IssueLevel::Epic),
            IssueLevel::Subtask => Some(IssueLevel::Standard),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueFieldKind {
    Text,
    Number,
    Date,
    Select,
    Checkbox,
    Url,
}

impl IssueFieldKind {
    pub fn as_str(self) -> &'static str {
        match self {
            IssueFieldKind::Text => "text",
            IssueFieldKind::Number => "number",
            IssueFieldKind::Date => "date",
            IssueFieldKind::Select => "select",
            IssueFieldKind::Checkbox => "checkbox",
            IssueFieldKind::Url => "url",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "text" => Ok(IssueFieldKind::Text),
            "number" => Ok(IssueFieldKind::Number),
            "date" => Ok(IssueFieldKind::Date),
            "select" => Ok(IssueFieldKind::Select),
            "checkbox" => Ok(IssueFieldKind::Checkbox),
            "url" => Ok(IssueFieldKind::Url),
            other => Err(invalid(format!("unknown field kind: {other}"))),
        }
    }
}

/// Something an issue of the type has on top of its title and description.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueField {
    /// What the values are kept under, so a field can be renamed.
    pub key: String,
    pub name: String,
    pub kind: IssueFieldKind,
    pub required: bool,
    /// Of a `Select` only.
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueTypeDefinition {
    /// What the issues keep: it never changes.
    pub key: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    /// `#rrggbb`.
    pub color: String,
    pub level: IssueLevel,
    /// What the description of a new issue starts from.
    pub template: String,
    pub fields: Vec<IssueField>,
}

/// The values of an issue's fields, by field key.
pub type IssueFieldValues = Map<String, Value>;

impl IssueTypeDefinition {
    /// Cleans what was typed, gives the new fields their key, and refuses what can't be a type.
    pub fn checked(mut self) -> Result<Self, DomainError> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return Err(invalid("a type needs a name"));
        }
        check_title("the name of a type", &self.name)?;
        check_title("the description of a type", &self.description)?;
        check_text("a template", &self.template)?;
        if !ISSUE_TYPE_ICONS.contains(&self.icon.as_str()) {
            return Err(invalid(format!("unknown icon: {}", self.icon)));
        }
        let hex = self.color.strip_prefix('#').unwrap_or_default();
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid("a color is written #rrggbb"));
        }
        if self.fields.len() > MAX_FIELDS {
            return Err(invalid(format!("a type has at most {MAX_FIELDS} fields")));
        }
        let mut names = HashSet::new();
        let mut keys: HashSet<String> = HashSet::new();
        for field in &self.fields {
            if !field.key.is_empty() && !keys.insert(field.key.clone()) {
                return Err(invalid(format!("two fields have the key {}", field.key)));
            }
        }
        for field in &mut self.fields {
            field.name = field.name.trim().to_string();
            if field.name.is_empty() {
                return Err(invalid("a field needs a name"));
            }
            check_title("the name of a field", &field.name)?;
            if !names.insert(field.name.to_lowercase()) {
                return Err(invalid(format!("two fields are named {}", field.name)));
            }
            if field.key.is_empty() {
                field.key = free_key(&field.name, "field", |key| keys.contains(key));
                keys.insert(field.key.clone());
            } else if !is_key(&field.key) {
                return Err(invalid(format!("{} can't be a field key", field.key)));
            }
            check_options(field)?;
        }
        Ok(self)
    }

    /// The values to keep for an issue of this type. What is left empty is dropped.
    pub fn check_values(&self, given: IssueFieldValues) -> Result<IssueFieldValues, DomainError> {
        if let Some(unknown) = given
            .keys()
            .find(|key| !self.fields.iter().any(|field| field.key == **key))
        {
            return Err(invalid(format!("the type has no field {unknown}")));
        }
        let mut kept = IssueFieldValues::new();
        for field in &self.fields {
            match given.get(&field.key).filter(|value| !is_blank(value)) {
                Some(value) => {
                    check_value(field, value)?;
                    kept.insert(field.key.clone(), value.clone());
                }
                None if field.required => {
                    return Err(invalid(format!("the field \"{}\" is required", field.name)));
                }
                None => {}
            }
        }
        Ok(kept)
    }

    /// The part of an issue's values that this type shows.
    pub fn own_values(&self, values: &IssueFieldValues) -> IssueFieldValues {
        values
            .iter()
            .filter(|(key, _)| self.fields.iter().any(|field| field.key == **key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
}

fn check_options(field: &mut IssueField) -> Result<(), DomainError> {
    if field.kind != IssueFieldKind::Select {
        field.options.clear();
        return Ok(());
    }
    if field.options.is_empty() || field.options.len() > MAX_OPTIONS {
        return Err(invalid(format!(
            "the field \"{}\" needs between 1 and {MAX_OPTIONS} options",
            field.name
        )));
    }
    let mut seen = HashSet::new();
    for option in &mut field.options {
        *option = option.trim().to_string();
        check_title("an option", option)?;
        if option.is_empty() || !seen.insert(option.clone()) {
            return Err(invalid(format!(
                "the options of the field \"{}\" must be different and not empty",
                field.name
            )));
        }
    }
    Ok(())
}

/// An unticked box is the same as one never touched.
fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

fn check_value(field: &IssueField, value: &Value) -> Result<(), DomainError> {
    let text = value.as_str();
    let (fits, expected) = match field.kind {
        IssueFieldKind::Text => {
            check_title(&format!("the field \"{}\"", field.name), text.unwrap_or(""))?;
            (text.is_some(), "a text")
        }
        IssueFieldKind::Number => (value.is_number(), "a number"),
        IssueFieldKind::Date => (
            text.is_some_and(|text| NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok()),
            "a date written YYYY-MM-DD",
        ),
        IssueFieldKind::Select => (
            text.is_some_and(|text| field.options.iter().any(|option| option == text)),
            "one of its options",
        ),
        IssueFieldKind::Checkbox => (value.is_boolean(), "true or false"),
        IssueFieldKind::Url => {
            check_title(&format!("the field \"{}\"", field.name), text.unwrap_or(""))?;
            // The interface makes a link of it: no other scheme than these.
            let address = text.unwrap_or("").to_ascii_lowercase();
            let after = address
                .strip_prefix("https://")
                .or_else(|| address.strip_prefix("http://"));
            (
                after.is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace)),
                "an http or https address",
            )
        }
    };
    if fits {
        Ok(())
    } else {
        Err(invalid(format!(
            "the field \"{}\" takes {expected}",
            field.name
        )))
    }
}

fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY_CHARS + 4
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// A key made from a name: `Customer request` gives `customer-request`, then `customer-request-2` if it is taken.
pub fn free_key(name: &str, fallback: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut base = String::new();
    for c in name.to_lowercase().chars() {
        let c = match c {
            'à' | 'á' | 'â' | 'ä' | 'ã' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            base.push(c);
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-');
        }
        if base.len() >= MAX_KEY_CHARS {
            break;
        }
    }
    let base = match base.trim_end_matches('-') {
        "" => fallback,
        base => base,
    };
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|number| format!("{base}-{number}"))
        .find(|key| !taken(key))
        .unwrap_or_default()
}

/// Who owns a definition or a scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IssueTypeScope {
    Group(Uuid),
    Repository(Uuid),
}

/// Which types are offered, in which order, and the one a new issue has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssueTypeScheme {
    /// Keys. The types it doesn't name come last.
    pub order: Vec<String>,
    /// Keys that new issues can't have. Those that already do keep it.
    pub disabled: Vec<String>,
    pub default_key: Option<String>,
}

/// What one scope holds.
#[derive(Debug, Clone)]
pub struct IssueTypeLayer {
    pub scope: IssueTypeScope,
    pub types: Vec<IssueTypeDefinition>,
    pub scheme: Option<IssueTypeScheme>,
}

/// Where the definition in force comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueTypeOrigin {
    BuiltIn,
    Scope(IssueTypeScope),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueType {
    pub definition: IssueTypeDefinition,
    pub origin: IssueTypeOrigin,
    /// A scope above has one under the same key: removing this one brings it back.
    pub redefines: bool,
    pub enabled: bool,
    pub is_default: bool,
}

fn built_in() -> Vec<IssueTypeDefinition> {
    let definition = |key: &str, name: &str, icon: &str, color: &str, level| IssueTypeDefinition {
        key: key.to_string(),
        name: name.to_string(),
        description: String::new(),
        icon: icon.to_string(),
        color: color.to_string(),
        level,
        template: String::new(),
        fields: Vec::new(),
    };
    vec![
        definition("bug", "Bug", "bug", "#dc2626", IssueLevel::Standard),
        definition(
            "feature",
            "Feature",
            "sparkles",
            "#16a34a",
            IssueLevel::Standard,
        ),
        definition(
            "task",
            "Task",
            "square-check",
            "#2563eb",
            IssueLevel::Standard,
        ),
        definition("epic", "Epic", "layers", "#7c3aed", IssueLevel::Epic),
        definition(
            "subtask",
            "Sub-task",
            "list-todo",
            "#0891b2",
            IssueLevel::Subtask,
        ),
    ]
}

/// The types in force in a repository or a group, in the order they are offered.
#[derive(Debug, Clone)]
pub struct IssueTypes(Vec<IssueType>);

impl IssueTypes {
    /// `layers` go from the root group down to the scope itself.
    pub fn resolve(layers: &[IssueTypeLayer]) -> Self {
        let mut types: Vec<IssueType> = built_in()
            .into_iter()
            .map(|definition| IssueType {
                definition,
                origin: IssueTypeOrigin::BuiltIn,
                redefines: false,
                enabled: true,
                is_default: false,
            })
            .collect();
        for layer in layers {
            for definition in &layer.types {
                let origin = IssueTypeOrigin::Scope(layer.scope);
                match types
                    .iter_mut()
                    .find(|known| known.definition.key == definition.key)
                {
                    Some(known) => {
                        known.definition = definition.clone();
                        known.origin = origin;
                        known.redefines = true;
                    }
                    None => types.push(IssueType {
                        definition: definition.clone(),
                        origin,
                        redefines: false,
                        enabled: true,
                        is_default: false,
                    }),
                }
            }
        }
        let scheme = layers.iter().rev().find_map(|layer| layer.scheme.as_ref());
        if let Some(scheme) = scheme {
            types.sort_by_key(|known| {
                scheme
                    .order
                    .iter()
                    .position(|key| *key == known.definition.key)
                    .unwrap_or(usize::MAX)
            });
            for known in &mut types {
                known.enabled = !scheme.disabled.contains(&known.definition.key);
            }
        }
        // Whatever was removed since the scheme was saved, a new issue must still have a type.
        let can_be_default =
            |known: &IssueType| known.enabled && known.definition.level == IssueLevel::Standard;
        let named = |key: &str| {
            types
                .iter()
                .position(|known| known.definition.key == key && can_be_default(known))
        };
        let default = scheme
            .and_then(|scheme| scheme.default_key.as_deref())
            .and_then(named)
            .or_else(|| named("task"))
            .or_else(|| types.iter().position(can_be_default))
            .or_else(|| {
                types
                    .iter()
                    .position(|known| known.definition.key == "task")
            });
        if let Some(position) = default {
            types[position].enabled = true;
            types[position].is_default = true;
        }
        Self(types)
    }

    pub fn all(&self) -> &[IssueType] {
        &self.0
    }

    pub fn into_all(self) -> Vec<IssueType> {
        self.0
    }

    pub fn find(&self, key: &str) -> Option<&IssueType> {
        self.0.iter().find(|known| known.definition.key == key)
    }

    /// The type of an existing issue, even one that is gone: a repository moved to another group leaves its old types.
    pub fn of_issue(&self, key: &str) -> IssueTypeDefinition {
        self.find(key)
            .map(|known| known.definition.clone())
            .unwrap_or_else(|| IssueTypeDefinition {
                key: key.to_string(),
                name: key.to_string(),
                description: String::new(),
                icon: "circle-dot".to_string(),
                color: "#64748b".to_string(),
                level: IssueLevel::Standard,
                template: String::new(),
                fields: Vec::new(),
            })
    }

    /// The type a new issue takes, the default one when none is asked for.
    pub fn offered(&self, key: Option<&str>) -> Result<&IssueTypeDefinition, DomainError> {
        let found = match key {
            Some(key) => self.find(key),
            None => self.0.iter().find(|known| known.is_default),
        };
        let unknown = || invalid(format!("unknown issue kind: {}", key.unwrap_or("none")));
        let known = found.ok_or_else(unknown)?;
        if !known.enabled {
            return Err(invalid(format!(
                "the type {} is no longer offered here",
                known.definition.name
            )));
        }
        Ok(&known.definition)
    }

    pub fn check_scheme(&self, scheme: &IssueTypeScheme) -> Result<(), DomainError> {
        let named = scheme
            .order
            .iter()
            .chain(&scheme.disabled)
            .chain(&scheme.default_key);
        for key in named {
            if self.find(key).is_none() {
                return Err(invalid(format!("unknown issue kind: {key}")));
            }
        }
        let offered = |known: &IssueType| {
            known.definition.level == IssueLevel::Standard
                && !scheme.disabled.contains(&known.definition.key)
        };
        if !self.0.iter().any(offered) {
            return Err(invalid(
                "at least one type of the standard level must stay offered",
            ));
        }
        if let Some(key) = &scheme.default_key
            && !self.find(key).is_some_and(offered)
        {
            return Err(invalid(
                "the default type must be offered, and of the standard level",
            ));
        }
        Ok(())
    }
}

/// Refused past what a settings page can show.
pub fn check_room_for_a_type(types_of_the_scope: usize) -> Result<(), DomainError> {
    if types_of_the_scope >= MAX_TYPES_PER_SCOPE {
        return Err(DomainError::Conflict(format!(
            "there are already {MAX_TYPES_PER_SCOPE} types here, the most there can be"
        )));
    }
    Ok(())
}

/// The issues that change type when theirs is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueTypeConversion {
    pub repository_ids: Vec<Uuid>,
    pub to: String,
}

#[async_trait]
pub trait IssueTypeStorePort: Send + Sync {
    /// One layer per scope, in the same order, even for a scope that holds nothing.
    async fn layers(&self, scopes: &[IssueTypeScope]) -> Result<Vec<IssueTypeLayer>, DomainError>;
    /// Creates the definition of this key in the scope, or replaces it.
    async fn save(
        &self,
        scope: IssueTypeScope,
        definition: &IssueTypeDefinition,
    ) -> Result<(), DomainError>;
    /// Removes the definition and converts the issues, both or neither.
    async fn delete(
        &self,
        scope: IssueTypeScope,
        key: &str,
        conversion: Option<&IssueTypeConversion>,
    ) -> Result<(), DomainError>;
    /// `None` goes back to the inherited one.
    async fn set_scheme(
        &self,
        scope: IssueTypeScope,
        scheme: Option<&IssueTypeScheme>,
    ) -> Result<(), DomainError>;
    /// How many issues have each type, in the repository or in every repository under the group.
    async fn usage(&self, scope: IssueTypeScope) -> Result<HashMap<String, i64>, DomainError>;
    /// The repositories of the scope that have at least one issue of this type.
    async fn repositories_using(
        &self,
        scope: IssueTypeScope,
        key: &str,
    ) -> Result<Vec<Uuid>, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn definition(key: &str, level: IssueLevel) -> IssueTypeDefinition {
        IssueTypeDefinition {
            key: key.to_string(),
            name: key.to_string(),
            description: String::new(),
            icon: "flag".to_string(),
            color: "#112233".to_string(),
            level,
            template: String::new(),
            fields: Vec::new(),
        }
    }

    fn field(key: &str, name: &str, kind: IssueFieldKind, required: bool) -> IssueField {
        IssueField {
            key: key.to_string(),
            name: name.to_string(),
            kind,
            required,
            options: if kind == IssueFieldKind::Select {
                vec!["Low".to_string(), " High ".to_string()]
            } else {
                Vec::new()
            },
        }
    }

    fn layer(
        scope: IssueTypeScope,
        types: Vec<IssueTypeDefinition>,
        scheme: Option<IssueTypeScheme>,
    ) -> IssueTypeLayer {
        IssueTypeLayer {
            scope,
            types,
            scheme,
        }
    }

    fn keys(types: &IssueTypes) -> Vec<&str> {
        types
            .all()
            .iter()
            .map(|known| known.definition.key.as_str())
            .collect()
    }

    fn default_of(types: &IssueTypes) -> &str {
        &types.offered(None).unwrap().key
    }

    #[test]
    fn without_any_layer_there_are_the_built_in_types_and_task_is_the_default() {
        let types = IssueTypes::resolve(&[]);
        assert_eq!(keys(&types), ["bug", "feature", "task", "epic", "subtask"]);
        assert_eq!(default_of(&types), "task");
        assert!(
            types
                .all()
                .iter()
                .all(|known| known.definition.clone().checked().is_ok())
        );
    }

    #[test]
    fn a_scope_adds_types_and_redefines_those_above_it() {
        let (group, repository) = (
            IssueTypeScope::Group(Uuid::new_v4()),
            IssueTypeScope::Repository(Uuid::new_v4()),
        );
        let mut bug = definition("bug", IssueLevel::Standard);
        bug.name = "Defect".to_string();
        let types = IssueTypes::resolve(&[
            layer(
                group,
                vec![definition("incident", IssueLevel::Standard)],
                None,
            ),
            layer(repository, vec![bug], None),
        ]);

        assert_eq!(
            keys(&types),
            ["bug", "feature", "task", "epic", "subtask", "incident"]
        );
        let bug = types.find("bug").unwrap();
        assert_eq!(bug.definition.name, "Defect");
        assert_eq!(bug.origin, IssueTypeOrigin::Scope(repository));
        assert!(bug.redefines);
        let incident = types.find("incident").unwrap();
        assert_eq!(incident.origin, IssueTypeOrigin::Scope(group));
        assert!(!incident.redefines);
    }

    #[test]
    fn the_nearest_scheme_decides() {
        let scheme = |order: &[&str], disabled: &[&str], default_key: Option<&str>| {
            Some(IssueTypeScheme {
                order: order.iter().map(ToString::to_string).collect(),
                disabled: disabled.iter().map(ToString::to_string).collect(),
                default_key: default_key.map(str::to_string),
            })
        };
        let group = layer(
            IssueTypeScope::Group(Uuid::new_v4()),
            vec![],
            scheme(&["epic"], &["bug"], Some("feature")),
        );
        let types = IssueTypes::resolve(std::slice::from_ref(&group));
        assert_eq!(keys(&types), ["epic", "bug", "feature", "task", "subtask"]);
        assert_eq!(default_of(&types), "feature");
        assert!(types.offered(Some("bug")).is_err());

        let repository = layer(
            IssueTypeScope::Repository(Uuid::new_v4()),
            vec![],
            scheme(&[], &["feature"], Some("gone")),
        );
        let types = IssueTypes::resolve(&[group, repository]);
        assert!(types.offered(Some("bug")).is_ok());
        assert_eq!(default_of(&types), "task", "the saved default is gone");
    }

    #[test]
    fn a_scheme_keeps_a_type_to_offer() {
        let types = IssueTypes::resolve(&[]);
        let check = |disabled: &[&str], default_key: Option<&str>| {
            types.check_scheme(&IssueTypeScheme {
                order: vec![],
                disabled: disabled.iter().map(ToString::to_string).collect(),
                default_key: default_key.map(str::to_string),
            })
        };
        assert!(check(&["bug", "epic", "subtask"], Some("task")).is_ok());
        assert!(check(&["bug", "feature", "task"], None).is_err());
        assert!(check(&["task"], Some("task")).is_err());
        assert!(
            check(&[], Some("epic")).is_err(),
            "an epic is never the default"
        );
        assert!(check(&["story"], None).is_err());
    }

    #[test]
    fn the_type_of_an_issue_outlives_its_definition() {
        let gone = IssueTypes::resolve(&[]).of_issue("incident");
        assert_eq!(
            (gone.name.as_str(), gone.level),
            ("incident", IssueLevel::Standard)
        );
    }

    #[test]
    fn a_key_comes_from_the_name() {
        let taken = ["demande-client", "demande-client-2"];
        assert_eq!(
            free_key("  Demande client !", "type", |key| taken.contains(&key)),
            "demande-client-3"
        );
        assert_eq!(free_key("Sécurité", "type", |_| false), "securite");
        assert_eq!(free_key("障害", "type", |_| false), "type");
        assert!(is_key(&free_key(&"a b".repeat(200), "type", |_| false)));
    }

    #[test]
    fn what_cannot_be_a_type_is_refused() {
        let good = definition("incident", IssueLevel::Standard);
        let refused = |change: fn(&mut IssueTypeDefinition)| {
            let mut changed = good.clone();
            change(&mut changed);
            changed.checked().is_err()
        };
        assert!(good.clone().checked().is_ok());
        assert!(refused(|t| t.name = "  ".to_string()));
        assert!(refused(|t| t.icon = "<svg>".to_string()));
        assert!(refused(|t| t.color = "red".to_string()));
        assert!(refused(|t| t.color = "#12345g".to_string()));
        assert!(refused(|t| t.fields = vec![
            field("", "Severity", IssueFieldKind::Text, false),
            field("", "severity", IssueFieldKind::Text, false),
        ]));
        assert!(refused(|t| {
            let mut empty = field("", "Severity", IssueFieldKind::Select, false);
            empty.options.clear();
            t.fields = vec![empty];
        }));
        assert!(refused(|t| t.fields = vec![field(
            "No Spaces",
            "Severity",
            IssueFieldKind::Text,
            false
        )]));
    }

    #[test]
    fn a_new_field_gets_a_key_and_a_kept_one_keeps_its_own() {
        let mut with_fields = definition("incident", IssueLevel::Standard);
        with_fields.fields = vec![
            field("", "Severity", IssueFieldKind::Select, true),
            field("severity", "Renamed since", IssueFieldKind::Text, false),
        ];
        let checked = with_fields.checked().unwrap();
        assert_eq!(checked.fields[0].key, "severity-2");
        assert_eq!(checked.fields[0].options, ["Low", "High"]);
        assert_eq!(checked.fields[1].key, "severity");
    }

    #[test]
    fn a_value_has_to_fit_its_field() {
        let accepts = |kind, value: Value| {
            let mut of_type = definition("incident", IssueLevel::Standard);
            of_type.fields = vec![field("f", "F", kind, false)];
            let of_type = of_type.checked().unwrap();
            of_type
                .check_values(IssueFieldValues::from_iter([("f".to_string(), value)]))
                .is_ok()
        };
        for (kind, good, bad) in [
            (IssueFieldKind::Text, json!("x"), json!(3)),
            (IssueFieldKind::Number, json!(3.5), json!("3.5")),
            (
                IssueFieldKind::Date,
                json!("2027-02-28"),
                json!("2027-02-30"),
            ),
            (IssueFieldKind::Select, json!("High"), json!("Medium")),
            (IssueFieldKind::Checkbox, json!(true), json!("yes")),
            (
                IssueFieldKind::Url,
                json!("https://example.com/a"),
                json!("javascript:alert(1)"),
            ),
        ] {
            assert!(accepts(kind, good), "{kind:?}");
            assert!(!accepts(kind, bad), "{kind:?}");
            assert!(accepts(kind, Value::Null), "{kind:?} left empty");
        }
    }

    #[test]
    fn a_required_field_is_asked_for_and_an_unknown_one_refused() {
        let mut incident = definition("incident", IssueLevel::Standard);
        incident.fields = vec![field("severity", "Severity", IssueFieldKind::Text, true)];
        let values =
            |key: &str, value: &str| IssueFieldValues::from_iter([(key.to_string(), json!(value))]);
        assert!(incident.check_values(IssueFieldValues::new()).is_err());
        assert!(incident.check_values(values("severity", "  ")).is_err());
        assert!(incident.check_values(values("other", "x")).is_err());
        assert_eq!(
            incident.check_values(values("severity", "High")).unwrap(),
            values("severity", "High")
        );
    }
}
