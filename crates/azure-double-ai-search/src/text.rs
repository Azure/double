//! Full-text matching: the words of a searchable field, and the terms of a
//! [simple query](https://learn.microsoft.com/azure/search/query-simple-syntax).
//!
//! Azure's default analyzer splits text into words by the rules of
//! [Unicode text segmentation](https://unicode.org/reports/tr29/) and makes them lowercase. This
//! module follows those rules for text that separates its words, which Chinese, Japanese, and Thai
//! text doesn't.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::indexes::Document;
use crate::schema::Field;
use crate::wire::Problem;

/// The terms of a simple query.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Query {
    /// Matches every document, as `*` and an empty query do.
    Everything,
    /// Matches documents that hold any of these words or all of them.
    Words(Vec<String>),
}

impl Query {
    /// Reads `search`, and refuses the operators of the simple syntax other than a lone `*`.
    pub(crate) fn read(search: &str) -> Result<Self, Problem> {
        let search = search.trim();
        if search.is_empty() || search == "*" {
            return Ok(Self::Everything);
        }
        if let Some(operator) = search.chars().find(|found| "+|\"()\\".contains(*found)) {
            return Err(Problem::Unmodeled(format!("the query operator {operator}")));
        }
        search
            .split_whitespace()
            .map(|term| {
                if term.starts_with('-') || term.ends_with('*') {
                    return Err(Problem::Unmodeled(format!("the query term {term}")));
                }
                // Azure makes a phrase or separate terms of such a term, depending on its mode.
                match <[String; 1]>::try_from(words(term)) {
                    Ok([word]) => Ok(word),
                    Err(_) => Err(Problem::Unmodeled(format!(
                        "the query term {term}, which isn't one word"
                    ))),
                }
            })
            .collect::<Result<_, _>>()
            .map(Self::Words)
    }

    /// Whether `fields` of `document` match: together they hold every word when `all` is set, and
    /// any of them otherwise.
    pub(crate) fn matches(&self, document: &Document, fields: &[&Field], all: bool) -> bool {
        let Self::Words(terms) = self else {
            return true;
        };
        let held: BTreeSet<String> = fields
            .iter()
            .filter_map(|field| document.get(&field.name))
            .flat_map(|value| match value {
                Value::Array(items) => items.as_slice(),
                single => std::slice::from_ref(single),
            })
            .filter_map(Value::as_str)
            .flat_map(words)
            .collect();
        if all {
            terms.iter().all(|term| held.contains(term))
        } else {
            terms.iter().any(|term| held.contains(term))
        }
    }
}

/// The lowercase words of `text`.
fn words(text: &str) -> Vec<String> {
    let characters: Vec<char> = text.chars().collect();
    let mut words = vec![String::new()];
    for (at, character) in characters.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| characters[at]);
        let joins = character.is_alphanumeric()
            || *character == '_'
            || joins_neighbors(*character, before, characters.get(at + 1).copied());
        match words.last_mut() {
            Some(word) if joins => word.extend(character.to_lowercase()),
            _ => words.push(String::new()),
        }
    }
    words.retain(|word| word.contains(char::is_alphanumeric));
    words
}

/// Whether the punctuation `character` stays inside a word: between two letters, as in `don't` and
/// `example.com`, or between two digits, as in `1,000.5`.
fn joins_neighbors(character: char, before: Option<char>, after: Option<char>) -> bool {
    let both = |test: fn(char) -> bool| before.is_some_and(test) && after.is_some_and(test);
    match character {
        '.' | '\'' | '\u{2018}' | '\u{2019}' => both(char::is_alphabetic) || both(char::is_numeric),
        ':' | '\u{b7}' => both(char::is_alphabetic),
        ',' | ';' => both(char::is_numeric),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Query, words};
    use crate::wire::Problem;

    #[test]
    fn text_splits_into_lowercase_words() {
        for (text, expected) in [
            (
                "Quiet hotel, near the Lake!",
                vec!["quiet", "hotel", "near", "the", "lake"],
            ),
            ("Wi-Fi", vec!["wi", "fi"]),
            (
                "don't visit example.com.",
                vec!["don't", "visit", "example.com"],
            ),
            ("1,000.5 or 3,a", vec!["1,000.5", "or", "3", "a"]),
            ("room_2 _ -", vec!["room_2"]),
            ("Été", vec!["été"]),
        ] {
            assert_eq!(words(text), expected, "{text}");
        }
    }

    #[test]
    fn a_query_is_everything_or_words() {
        for everything in ["", "  ", "*"] {
            assert_eq!(Query::read(everything), Ok(Query::Everything));
        }
        assert_eq!(
            Query::read("Lake, view"),
            Ok(Query::Words(vec!["lake".to_owned(), "view".to_owned()]))
        );
    }

    #[test]
    fn a_query_with_an_operator_is_refused() {
        for query in [
            "lake + view",
            "lake|view",
            "\"lake view\"",
            "(lake)",
            "a\\b",
            "-lake",
            "lak*",
            "lake *",
            "wi-fi",
            "!",
        ] {
            assert!(
                matches!(Query::read(query), Err(Problem::Unmodeled(_))),
                "{query}"
            );
        }
    }
}
