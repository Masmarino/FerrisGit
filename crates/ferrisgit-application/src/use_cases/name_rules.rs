const MAX_NAME_LENGTH: usize = 100;

/// Usernames, group names and repo names all become a URL path segment. No `.` on purpose: a name ending in `.git`
/// would send the owner's own pages to the git handler.
pub(crate) fn is_valid_path_name(name: &str) -> bool {
    (1..=MAX_NAME_LENGTH).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}
