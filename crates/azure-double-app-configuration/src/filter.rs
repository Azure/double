//! The key and label filters of `GET /kv` and `GET /revisions`, as
//! [Key-value](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value#filtering)
//! and [Key-value revisions](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-revisions#filtering)
//! document them: `*` matches everything, a filter that ends in an unescaped `*` matches the
//! names that start with the text before it, an unescaped `,` separates at most [`MOST`]
//! alternatives, and a backslash escapes the next character. Only revisions take a leading `*`,
//! which matches the names that end with the text after it, or that contain the text between two.
//! A label filter that is empty or a NUL character (sent as `%00`) matches the key-values that
//! have no label. Any other use of a reserved character is refused.

/// The most alternatives that one filter lists.
const MOST: usize = 5;

/// One parsed filter: any of its alternatives matches.
pub(crate) struct Filter {
    alternatives: Vec<Alternative>,
}

enum Alternative {
    /// Matches any name, including no label.
    Any,
    /// Matches only no label.
    NoLabel,
    /// Matches names equal to the text.
    Exact(String),
    /// Matches names that start with the text.
    Prefix(String),
    /// Matches names that end with the text.
    Suffix(String),
    /// Matches names that contain the text.
    Contains(String),
}

impl Alternative {
    /// The alternative with `text` after a leading `*` when `open`, and before a trailing `*`
    /// when `wildcard`.
    fn new(text: String, open: bool, wildcard: bool) -> Self {
        match (open, wildcard) {
            (false, false) if text.is_empty() || text == "\0" => Self::NoLabel,
            (false, false) => Self::Exact(text),
            (_, _) if text.is_empty() => Self::Any,
            (false, true) => Self::Prefix(text),
            (true, false) => Self::Suffix(text),
            (true, true) => Self::Contains(text),
        }
    }
}

impl Filter {
    /// Parses `text`, where `leading` allows a `*` before other text. The error says what's
    /// wrong, with the position of the character counted from 1.
    pub(crate) fn parse(text: &str, leading: bool) -> Result<Self, String> {
        let mut alternatives = Vec::new();
        let mut current = String::new();
        // Whether the alternative starts with a `*` that has text after it, ends with a `*`, and
        // has any character yet.
        let (mut open, mut wildcard, mut started) = (false, false, false);
        let mut chars = text.chars().zip(1usize..).peekable();
        while let Some((next, position)) = chars.next() {
            let invalid = || format!("({position}): Invalid character");
            match next {
                ',' => {
                    let text = std::mem::take(&mut current);
                    alternatives.push(Alternative::new(text, open, wildcard));
                    (open, wildcard, started) = (false, false, false);
                    continue;
                }
                '*' if chars.peek().is_none_or(|(after, _)| *after == ',') => wildcard = true,
                '*' if leading && !started => open = true,
                '*' => return Err(invalid()),
                '\\' => match chars.next() {
                    Some((escaped, _)) => current.push(escaped),
                    None => return Err(invalid()),
                },
                other => current.push(other),
            }
            started = true;
        }
        alternatives.push(Alternative::new(current, open, wildcard));
        if alternatives.len() > MOST {
            return Err(format!(": At most {MOST} values are allowed"));
        }
        Ok(Self { alternatives })
    }

    /// Whether `name` matches, where `None` is a key-value without a label.
    pub(crate) fn matches(&self, name: Option<&str>) -> bool {
        self.alternatives
            .iter()
            .any(|alternative| match (alternative, name) {
                (Alternative::Any, _) | (Alternative::NoLabel, None) => true,
                (Alternative::Exact(text), Some(name)) => name == text,
                (Alternative::Prefix(text), Some(name)) => name.starts_with(text.as_str()),
                (Alternative::Suffix(text), Some(name)) => name.ends_with(text.as_str()),
                (Alternative::Contains(text), Some(name)) => name.contains(text.as_str()),
                _ => false,
            })
    }
}

/// Whether `filter`, which `None` leaves out, matches `name`.
pub(crate) fn passes(filter: Option<&Filter>, name: Option<&str>) -> bool {
    filter.is_none_or(|filter| filter.matches(name))
}

#[cfg(test)]
mod tests {
    use super::Filter;

    fn matches(filter: &str, name: Option<&str>) -> bool {
        Filter::parse(filter, true).expect("a filter").matches(name)
    }

    fn error(filter: &str, leading: bool) -> Option<String> {
        Filter::parse(filter, leading).err()
    }

    #[test]
    fn reads_wildcards_lists_escapes_and_no_label() {
        assert!(matches("*", Some("app:item:001")));
        assert!(matches("*", None));
        assert!(matches("app:item:*", Some("app:item:001")));
        assert!(!matches("app:item:*", Some("other:001")));
        assert!(!matches("app:item:*", None));
        assert!(matches("prod", Some("prod")));
        assert!(!matches("prod", Some("production")));
        assert!(!matches("prod", None));
        assert!(matches("a,b", Some("b")));
        assert!(matches("a*,b", Some("ab")));
        assert!(matches("a\\,b", Some("a,b")));
        assert!(!matches("a\\,b", Some("a")));
        assert!(matches("a\\*", Some("a*")));
        assert!(!matches("a\\*", Some("ab")));
        assert!(matches("\\0", Some("0")), "any character can be escaped");
        for no_label in ["", "\0", "prod,\0"] {
            assert!(matches(no_label, None), "{no_label:?}");
            assert!(!matches(no_label, Some("test")), "{no_label:?}");
        }
    }

    #[test]
    fn reads_a_leading_wildcard_where_it_is_allowed() {
        assert!(matches("*prod", Some("pre-prod")));
        assert!(!matches("*prod", Some("production")));
        assert!(matches("*prod*", Some("pre-production")));
        assert!(!matches("*prod*", Some("test")));
        assert!(!matches("*prod*", None));
        assert!(matches("test,*prod", Some("pre-prod")));
        assert_eq!(
            error("*prod", false).as_deref(),
            Some("(1): Invalid character")
        );
        assert_eq!(
            error("test,*prod", false).as_deref(),
            Some("(6): Invalid character")
        );
    }

    #[test]
    fn refuses_misplaced_reserved_characters_and_long_lists() {
        for leading in [false, true] {
            assert_eq!(
                error("a*b", leading).as_deref(),
                Some("(2): Invalid character")
            );
            assert_eq!(
                error("ab\\", leading).as_deref(),
                Some("(3): Invalid character")
            );
            assert_eq!(error("a,b,c,d,e", leading), None);
            assert_eq!(
                error("a,b,c,d,e,f", leading).as_deref(),
                Some(": At most 5 values are allowed")
            );
        }
    }
}
