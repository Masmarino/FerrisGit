//! What a description, a comment or a commit message refers to: people with `@name`, issues it closes with `closes #12`.

/// A text that names more people than this notifies the first ones.
const MAX_MENTIONS: usize = 20;

/// What closes an issue when it comes before its number.
const CLOSING_WORDS: [&str; 9] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

/// The text without its code, where `@name` and `#12` mean something else.
fn without_code(text: &str) -> String {
    let mut prose = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let start = line.trim_start();
        let marks = |mark: char| {
            let rest = start.trim_start_matches(mark);
            &start[..start.len() - rest.len()]
        };
        let opening = [marks('`'), marks('~')]
            .into_iter()
            .find(|marks| marks.len() >= 3);
        match (fence, opening) {
            (Some(open), Some(close)) if close.starts_with(open) => fence = None,
            (None, Some(open)) => fence = Some(open),
            (None, None) => {
                prose.push_str(line);
                prose.push('\n');
            }
            _ => {}
        }
    }
    without_code_spans(&prose)
}

/// Each run of backquotes up to the next one as long, replaced by a space. One left open is plain text.
fn without_code_spans(text: &str) -> String {
    let mut prose = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = rest[start..].trim_start_matches('`');
        let length = rest.len() - start - after.len();
        prose.push_str(&rest[..start]);
        let mut search = after;
        rest = loop {
            let Some(at) = search.find('`') else {
                break after;
            };
            let beyond = search[at..].trim_start_matches('`');
            if search.len() - at - beyond.len() == length {
                break beyond;
            }
            search = beyond;
        };
        prose.push(' ');
    }
    prose.push_str(rest);
    prose
}

/// The names after an `@`, in lower case, each once. Neither an address (`a@b.c`) nor a package (`@scope/name`).
pub fn mentions(text: &str) -> Vec<String> {
    let text = without_code(text).replace("\\_", "_");
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let mut names: Vec<String> = Vec::new();
    for (at, _) in text.match_indices('@') {
        let joined = text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || "_-./@".contains(c));
        let after = &text[at + 1..];
        let end = after.find(|c| !is_name(c)).unwrap_or(after.len());
        let name = after[..end].to_lowercase();
        if joined
            || name.is_empty()
            || after[end..].starts_with(['/', '@'])
            || names.contains(&name)
        {
            continue;
        }
        names.push(name);
        if names.len() == MAX_MENTIONS {
            break;
        }
    }
    names
}

/// The issues a commit message or a merge request closes: `closes #12`, `Fixes: #3, #4 and #5`.
pub fn closed_issues(text: &str) -> Vec<i32> {
    #[derive(PartialEq)]
    enum After {
        Anything,
        ClosingWord,
        Issue,
    }
    let mut after = After::Anything;
    let mut numbers: Vec<i32> = Vec::new();
    for word in without_code(text).split_whitespace() {
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '#');
        if let Some(number) = bare.strip_prefix('#').and_then(|n| n.parse().ok()) {
            if after == After::ClosingWord {
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
                after = if word.ends_with(',') {
                    After::ClosingWord
                } else {
                    After::Issue
                };
                continue;
            }
            after = After::Anything;
        } else if CLOSING_WORDS.contains(&bare.to_lowercase().as_str())
            || (after == After::Issue && ["and", "&"].contains(&word))
        {
            after = After::ClosingWord;
        } else {
            after = After::Anything;
        }
    }
    numbers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mention_is_a_name_after_an_at_sign() {
        assert_eq!(
            mentions("@Ana, see (@bob-2) and **@c_d**.\n@ana again, @e\\_f"),
            ["ana", "bob-2", "c_d", "e_f"]
        );
    }

    #[test]
    fn addresses_packages_and_code_mention_nobody() {
        for text in [
            "ana@example.com",
            "@scope/package",
            "@ alone @",
            "`@ana`",
            "``a ` @ana``",
            "```\n@ana\n```",
            "~~~~sh\n@ana\n~~~\n@bob\n~~~~",
            "https://host/@ana",
        ] {
            assert_eq!(mentions(text), Vec::<String>::new(), "{text}");
        }
        assert_eq!(mentions("a ` left open @ana"), ["ana"]);
        assert_eq!(mentions("```\n@ana\n```\n@bob"), ["bob"]);
    }

    #[test]
    fn a_text_mentions_a_limited_number_of_people() {
        let text: String = (0..100).map(|n| format!("@user{n} ")).collect();
        assert_eq!(mentions(&text).len(), MAX_MENTIONS);
    }

    #[test]
    fn a_closing_word_closes_the_issues_after_it() {
        assert_eq!(closed_issues("fix(): login, closes #12"), [12]);
        assert_eq!(closed_issues("Fixes: #3, #4 and #5. See #6"), [3, 4, 5]);
        assert_eq!(closed_issues("(Resolved #7)\n\n**closes** #8"), [7, 8]);
        assert_eq!(closed_issues("closes #1 closes #1"), [1]);
    }

    #[test]
    fn a_number_alone_closes_nothing() {
        for text in [
            "feat(): types (#202)",
            "see #12",
            "closes the door, #12",
            "closes #12abc",
            "`closes #12`",
            "closes owner/repo#12",
            "closes #99999999999",
            "fixing #12",
        ] {
            assert_eq!(closed_issues(text), Vec::<i32>::new(), "{text}");
        }
        assert_eq!(closed_issues("closes #1 and see #2"), [1]);
    }
}
