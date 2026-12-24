use crate::error::DomainError;

/// The languages FerrisGit is translated into: its interface, as the frontend's `LANGUAGE_LOCALES` lists them, and its
/// e-mails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    French,
    English,
    Spanish,
    Italian,
    German,
}

impl Language {
    pub const ALL: [Language; 5] = [
        Language::French,
        Language::English,
        Language::Spanish,
        Language::Italian,
        Language::German,
    ];

    /// For a reader who asks for none of them, or says nothing, as robots do.
    pub const FALLBACK: Language = Language::English;

    /// The ISO 639-1 code, two letters for each of them.
    pub fn code(self) -> &'static str {
        match self {
            Language::French => "fr",
            Language::English => "en",
            Language::Spanish => "es",
            Language::Italian => "it",
            Language::German => "de",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code().eq_ignore_ascii_case(code))
    }

    /// A language from its code, spaces and case aside. A `Validation` error for any other text.
    pub fn parse(code: &str) -> Result<Self, DomainError> {
        let code = code.trim();
        Self::from_code(code).ok_or_else(|| {
            DomainError::Validation(format!(
                "unknown language: {} (expected one of {})",
                code.to_ascii_lowercase(),
                Self::ALL.map(Language::code).join(", ")
            ))
        })
    }

    /// The language a reader wants most among those of an `Accept-Language` header, compared on the language part only:
    /// `fr-CA` gives French. `None` when it names none of them.
    pub fn negotiate(accept_language: &str) -> Option<Self> {
        let mut best: Option<(f32, Self)> = None;
        for range in accept_language.split(',') {
            let mut parts = range.split(';').map(str::trim);
            let tag = parts.next().unwrap_or_default();
            let Some(language) = Self::from_code(tag.split('-').next().unwrap_or_default()) else {
                continue;
            };
            let weight = match parts.find_map(|part| part.strip_prefix("q=")) {
                None => 1.0,
                Some(weight) => weight.trim().parse().unwrap_or(0.0),
            };
            // The first one listed wins a tie. A weight of 0 means "not this one".
            if weight > best.map_or(0.0, |(weight, _)| weight) {
                best = Some((weight, language));
            }
        }
        best.map(|(_, language)| language)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_read_from_its_code() {
        assert_eq!(Language::parse(" EN ").unwrap(), Language::English);
        for language in Language::ALL {
            assert_eq!(Language::parse(language.code()).unwrap(), language);
            assert_eq!(language.code().len(), 2);
        }
        for unknown in ["", "pt", "fr-FR", "english"] {
            assert!(
                matches!(Language::parse(unknown), Err(DomainError::Validation(_))),
                "{unknown:?}"
            );
        }
    }

    #[test]
    fn the_most_wanted_translated_language_is_negotiated() {
        for (header, expected) in [
            ("fr-CA,fr;q=0.9,en;q=0.8", Some(Language::French)),
            ("en;q=0.5, de;q=0.9", Some(Language::German)),
            ("pt-BR, pt;q=0.9, es;q=0.3", Some(Language::Spanish)),
            ("IT", Some(Language::Italian)),
            ("es, it", Some(Language::Spanish)),
            ("de;q=0, en;q=0.1", Some(Language::English)),
            ("fr;q=beaucoup, en;q=0.1", Some(Language::English)),
            ("fr;q=NaN, en;q=0.1", Some(Language::English)),
            ("*", None),
            ("ja, zh-TW;q=0.8", None),
            ("de;q=0", None),
            ("", None),
            (";;,,q=1", None),
        ] {
            assert_eq!(Language::negotiate(header), expected, "{header:?}");
        }
    }
}
