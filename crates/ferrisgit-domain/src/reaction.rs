use async_trait::async_trait;
use uuid::Uuid;

use crate::error::DomainError;

/// Every reaction there is, by name, in the order they are shown.
pub const REACTIONS: [(&str, &str); 8] = [
    ("thumbs_up", "👍"),
    ("thumbs_down", "👎"),
    ("laugh", "😄"),
    ("hooray", "🎉"),
    ("confused", "😕"),
    ("heart", "❤️"),
    ("rocket", "🚀"),
    ("eyes", "👀"),
];

/// One of [`REACTIONS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReactionKind(usize);

impl ReactionKind {
    pub fn all() -> impl Iterator<Item = Self> {
        (0..REACTIONS.len()).map(Self)
    }

    pub fn parse(name: &str) -> Result<Self, DomainError> {
        REACTIONS
            .iter()
            .position(|(known, _)| *known == name)
            .map(Self)
            .ok_or_else(|| DomainError::Validation(format!("unknown reaction: {name}")))
    }

    pub fn name(self) -> &'static str {
        REACTIONS[self.0].0
    }

    pub fn emoji(self) -> &'static str {
        REACTIONS[self.0].1
    }
}

/// What a page shows the reactions of, its comments included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionSubject {
    Issue(Uuid),
    MergeRequest(Uuid),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    /// `None` on the description.
    pub comment_id: Option<Uuid>,
    pub kind: ReactionKind,
    pub user_id: Uuid,
    pub username: String,
}

#[async_trait]
pub trait ReactionStorePort: Send + Sync {
    /// The oldest first.
    async fn list(&self, subject: ReactionSubject) -> Result<Vec<Reaction>, DomainError>;
    /// Does nothing if it is already there. `NotFound` when the comment isn't one of the subject.
    async fn add(
        &self,
        subject: ReactionSubject,
        comment_id: Option<Uuid>,
        user_id: Uuid,
        kind: ReactionKind,
    ) -> Result<(), DomainError>;
    /// Does nothing if it isn't there.
    async fn remove(
        &self,
        subject: ReactionSubject,
        comment_id: Option<Uuid>,
        user_id: Uuid,
        kind: ReactionKind,
    ) -> Result<(), DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reaction_is_found_by_its_name() {
        for kind in ReactionKind::all() {
            assert_eq!(ReactionKind::parse(kind.name()).unwrap(), kind);
        }
        assert_eq!(ReactionKind::parse("heart").unwrap().emoji(), "❤️");
        assert!(ReactionKind::parse("👍").is_err());
    }
}
