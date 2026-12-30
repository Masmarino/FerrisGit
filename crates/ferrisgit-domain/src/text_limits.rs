//! How long what people write can be, and how much of a list is read at once. Generous: they only stop what nobody writes
//! by hand, which every reader would then have to load.

use crate::error::DomainError;

pub const MAX_TITLE_CHARS: usize = 255;
pub const MAX_TEXT_CHARS: usize = 256 * 1024;
/// On one issue or merge request, whose page shows them all.
pub const MAX_COMMENTS: i64 = 2_500;
pub const PAGE_SIZE: i64 = 500;

fn check(what: &str, text: &str, limit: usize) -> Result<(), DomainError> {
    // A character takes at least a byte: most texts aren't counted.
    if text.len() > limit && text.chars().count() > limit {
        return Err(DomainError::Validation(format!(
            "{what} is at most {limit} characters"
        )));
    }
    Ok(())
}

/// `what` names it in the message, article included.
pub fn check_title(what: &str, text: &str) -> Result<(), DomainError> {
    check(what, text, MAX_TITLE_CHARS)
}

pub fn check_text(what: &str, text: &str) -> Result<(), DomainError> {
    check(what, text, MAX_TEXT_CHARS)
}

pub fn check_room_for_a_comment(comments: i64) -> Result<(), DomainError> {
    if comments >= MAX_COMMENTS {
        return Err(DomainError::Conflict(format!(
            "there are already {MAX_COMMENTS} comments here, the most there can be"
        )));
    }
    Ok(())
}

/// One page of a list, the first by default. A page shorter than [`PAGE_SIZE`] is the last one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Page(u32);

impl Page {
    /// Counted from 1, as in an address.
    pub fn number(number: Option<u32>) -> Self {
        Self(number.unwrap_or(1).saturating_sub(1))
    }

    pub fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    pub fn offset(self) -> i64 {
        i64::from(self.0) * PAGE_SIZE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_counts_characters_not_bytes() {
        assert!(check_title("a title", &"é".repeat(MAX_TITLE_CHARS)).is_ok());
        let refused = check_title("a title", &"é".repeat(MAX_TITLE_CHARS + 1)).unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("a title is at most 255 characters")
        );
        assert!(check_text("a comment", &"x".repeat(MAX_TEXT_CHARS)).is_ok());
        assert!(check_text("a comment", &"x".repeat(MAX_TEXT_CHARS + 1)).is_err());
        assert!(check_room_for_a_comment(MAX_COMMENTS - 1).is_ok());
        assert!(check_room_for_a_comment(MAX_COMMENTS).is_err());
    }

    #[test]
    fn pages_are_counted_from_one() {
        assert_eq!(Page::number(None).offset(), 0);
        assert_eq!(Page::number(Some(0)).offset(), 0);
        assert_eq!(Page::number(Some(1)), Page::default());
        assert_eq!(Page::number(Some(3)).offset(), 2 * PAGE_SIZE);
        assert_eq!(Page::default().next(), Page::number(Some(2)));
    }
}
