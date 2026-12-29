//! Reading paths, TOML and version numbers, without a full parser.

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub(super) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub(super) fn depth(dir: &str) -> usize {
    if dir.is_empty() {
        0
    } else {
        dir.matches('/').count() + 1
    }
}

pub(super) fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// Whether `dir` is `root` or below it.
pub(super) fn is_inside(dir: &str, root: &str) -> bool {
    root.is_empty() || dir == root || dir.starts_with(&format!("{root}/"))
}

/// A `[name]` table header, alone on its line (`[workspace]`, not `[workspace.dependencies]`).
pub(super) fn toml_has_table(text: &str, name: &str) -> bool {
    text.lines().any(|line| line.trim() == format!("[{name}]"))
}

/// The string value of the first `key = "value"` line: enough for the few keys read here, without a TOML parser.
pub(super) fn toml_string(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        if name.trim() != key {
            return None;
        }
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'');
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// `1`, `1.98` or `1.98.1`. Digits and dots only, so the value is safe in a pipeline file or a shell command.
pub(super) fn is_plain_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() <= 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

/// The major version in `v22.4.1`, `22`, `^26.10.0`, `>=20 <23`: the first number.
pub(super) fn major_version(text: &str) -> Option<String> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let digits: String = text[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (!digits.is_empty()).then_some(digits)
}

/// `1.23` from `1.23.4`; `None` without a minor.
pub(super) fn major_minor(text: &str) -> Option<String> {
    let mut parts = text.split('.');
    let major = parts
        .next()
        .filter(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))?;
    let minor: String = parts
        .next()?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (!minor.is_empty()).then(|| format!("{major}.{minor}"))
}

/// The first `major.minor` in a version or a range (`>=3.11`, `3.12.4`).
pub(super) fn major_minor_in(text: &str) -> Option<String> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    major_minor(
        text[start..]
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .next()?,
    )
}
