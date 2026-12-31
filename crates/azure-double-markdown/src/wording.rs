//! Wording rules for one line of documentation.
//!
//! A line holds no words that date a statement, no word from the list the
//! documentation instructions avoid, no sentence that opens with "There is",
//! "There's", or "There are", no curly quotes, and no em dash outside a
//! quotation.
//!
//! The rules skip inline code and read the rest of the line, including HTML
//! comments. The two word rules leave out link targets, URLs, and paths, which
//! aren't prose. A caller that reads a whole page leaves out fenced code blocks,
//! with [`crate::lines`], and quoted lines.

use crate::without_code;

/// Words that tie a statement to the time it was written. The documentation
/// describes the product as it is, in present tense, and leaves out temporary
/// conditions.
const TEMPORAL: [&str; 4] = ["yet", "currently", "for now", "today"];

/// Words that the documentation instructions avoid, in each form. The
/// instructions also list "trust" and the verb "shape". The rule leaves them
/// out, because a certificate's trust and the shape of a response are the
/// plain names of those things, and the rule can't tell them from a claim.
const AVOIDED: [&str; 13] = [
    "truth", "truths", "honest", "honestly", "honesty", "earn", "earns", "earned", "earning",
    "fold", "folds", "folded", "folding",
];

const OPENERS: [&str; 4] = ["There is ", "There's ", "There\u{2019}s ", "There are "];

const CURLY: [char; 4] = ['\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}'];

const EM_DASH: char = '\u{2014}';

/// What breaks a rule on one Markdown line, one message for each finding.
#[must_use]
pub fn check(line: &str) -> Vec<String> {
    let mut findings = Vec::new();
    let prose = without_code(line);
    let words = without_targets(&prose);
    for word in TEMPORAL {
        if contains_word(&words, word) {
            findings.push(format!(
                "\"{word}\" dates the statement. Describe the product as it is, in present tense, and leave out the time."
            ));
        }
    }
    for word in AVOIDED {
        if contains_lone_word(&words, word) {
            findings.push(format!(
                "\"{word}\" is a word that the documentation instructions avoid. Say what happens in plain words."
            ));
        }
    }
    for opener in OPENERS {
        if opens_sentence(&prose, opener) {
            findings.push(format!(
                "A sentence opens with \"{}\". Start it with the thing it describes, as in \"Azure Double has no ...\".",
                opener.trim_end()
            ));
        }
    }
    if prose.contains(CURLY) {
        findings.push("The line has a curly quote. Use a straight quote instead.".into());
    }
    if outside_quotation(&prose, EM_DASH) {
        findings.push(
            "The line has an em dash outside a quotation. Use a comma, a colon, or a new sentence instead."
                .into(),
        );
    }
    findings
}

/// Whether `text` holds `word`, in any case, between non-letters.
fn contains_word(text: &str, word: &str) -> bool {
    let lower = text.to_lowercase();
    lower.match_indices(word).any(|(start, _)| {
        let before = lower[..start].chars().next_back();
        let after = lower[start + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// Whether `opener` starts the line's text or follows the end of a sentence.
/// Emphasis markers don't change the rendered words, so they come off first.
fn opens_sentence(text: &str, opener: &str) -> bool {
    let text = text.replace(['*', '_'], "");
    text.match_indices(opener).any(|(start, _)| {
        let before = text[..start].trim_end();
        before.is_empty()
            || before.ends_with(['.', '!', '?', ':', '|', '-', '*', '#', '(', '"', '\''])
    })
}

/// Returns the line's prose for the word rules: without the target of each
/// inline link or link reference definition, and without each word that holds
/// a `/`, which is a URL or a path.
fn without_targets(prose: &str) -> String {
    let definition = prose
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("]:"))
        .filter(|(label, _)| !label.contains(']'));
    if let Some((label, _)) = definition {
        return label.to_owned();
    }
    let mut text = String::new();
    let mut rest = prose;
    while let Some(at) = rest.find("](") {
        text.push_str(&rest[..at]);
        text.push(' ');
        let target = &rest[at + 2..];
        rest = target.find(')').map_or("", |end| &target[end + 1..]);
    }
    text.push_str(rest);
    text.split_whitespace()
        .filter(|word| !word.contains('/'))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `text` holds `word` as `contains_word` finds it, and not joined to
/// another word by `-`, `_`, or `.`, as in "two-fold", `fold_left`, or
/// `fold.rs`. Those are other words and names.
fn contains_lone_word(text: &str, word: &str) -> bool {
    // Whether the two characters beside the word, nearest first, join it to
    // another word.
    let joined = |nearest: Option<char>, beyond: Option<char>| match nearest {
        Some(character) if character.is_alphanumeric() => true,
        Some('-' | '_' | '.') => beyond.is_some_and(char::is_alphanumeric),
        _ => false,
    };
    let lower = text.to_lowercase();
    lower.match_indices(word).any(|(start, _)| {
        let mut before = lower[..start].chars().rev();
        let mut after = lower[start + word.len()..].chars();
        !joined(before.next(), before.next()) && !joined(after.next(), after.next())
    })
}

/// Whether `text` holds `character` outside a quotation, which a pair of
/// straight double quotes on the line encloses. With an odd number of quotes
/// on the line, only a character before the first quote is outside for sure.
fn outside_quotation(text: &str, character: char) -> bool {
    let paired = text.matches('"').count().is_multiple_of(2);
    text.match_indices(character).any(|(start, _)| {
        let before = text[..start].matches('"').count();
        before == 0 || (paired && before.is_multiple_of(2))
    })
}
