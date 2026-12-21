//! The fragment that a link can name in a Markdown file, as GitHub gives it.

use std::collections::{HashMap, HashSet};

use crate::lines::{closing, outside_code};

/// Returns each fragment that a link can name in a Markdown file.
///
/// A fragment is the one GitHub gives each heading, or an `id` of an HTML
/// element or a `name` of an `<a>` element. A heading is a line that starts with one to six `#`, or a
/// line of text above a line of `=` or `-`, and it can be in a block quote.
/// Lines in a code block are no heading.
#[must_use]
pub fn anchors(text: &str) -> HashSet<String> {
    let mut found = HashSet::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let lines = outside_code(text);
    // A label that the page defines makes `[text][label]` a link, whose label
    // a reader doesn't see. Labels match in any case.
    let labels: HashSet<String> = lines
        .iter()
        .filter(|(_, line)| definition(line).is_some())
        .filter_map(|(_, line)| line.strip_prefix('[')?.split_once("]:"))
        .map(|(label, _)| label.trim().to_lowercase())
        .collect();
    for (index, (_, line)) in lines.iter().enumerate() {
        found.extend(explicit(line));
        let line = unquoted(line);
        let title = line.trim_start_matches('#');
        let level = line.len() - title.len();
        let title =
            if (1..=6).contains(&level) && (title.is_empty() || title.starts_with([' ', '\t'])) {
                title.trim().trim_end_matches('#').trim_end()
            } else if !line.is_empty()
                && lines
                    .get(index + 1)
                    .is_some_and(|(_, next)| underline(unquoted(next)))
            {
                line.trim_end()
            } else {
                continue;
            };
        let slug = slug(title, &labels);
        let count = seen.entry(slug.clone()).or_default();
        found.insert(if *count == 0 {
            slug
        } else {
            format!("{slug}-{count}")
        });
        *count += 1;
    }
    found
}

/// Returns the target of the link reference definition that the line is, or
/// `None` for another line.
///
/// After the label and `:`, a definition has one
/// target, then at most a title in quotes or parentheses. A line with other
/// text there is prose, and so is a task list's `[x]:` and a footnote's
/// `[^1]:`. A target in `<` and `>` comes without them.
#[must_use]
pub fn definition(line: &str) -> Option<String> {
    let (label, rest) = line.strip_prefix('[')?.split_once("]:")?;
    if label.starts_with('^')
        || label.contains(['[', ']'])
        || matches!(label.trim(), "" | "x" | "X")
    {
        return None;
    }
    let rest = rest.trim();
    let (target, title) = match rest.strip_prefix('<') {
        Some(rest) => rest.split_once('>')?,
        None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
    };
    let title = title.trim();
    let titled = title.is_empty()
        || (title.len() >= 2
            && [('"', '"'), ('\'', '\''), ('(', ')')]
                .iter()
                .any(|(open, close)| title.starts_with(*open) && title.ends_with(*close)));
    (titled && !target.is_empty()).then(|| target.to_owned())
}

/// Returns the line without the `>` markers of a block quote.
fn unquoted(line: &str) -> &str {
    line.trim_start_matches(['>', ' '])
}

/// Whether the line makes the text above it a heading: `=` or `-` alone,
/// once or more.
fn underline(line: &str) -> bool {
    let line = line.trim_end();
    !line.is_empty() && (line.chars().all(|c| c == '=') || line.chars().all(|c| c == '-'))
}

/// Returns the fragment GitHub gives a heading: its text as a reader sees it,
/// in lowercase, with each space as `-`, and without any character other than
/// a letter, a digit, `-`, or `_`. A link's target, the label of a reference
/// link, which is one of `labels`, an HTML tag, and the `_` of emphasis aren't
/// text a reader sees; an `_` inside a word is. A character reference, such
/// as `&amp;`, is the character it names. Inside a code span, every character
/// is text. A heading that repeats an earlier one
/// gets `-1`, `-2`, and so on, which `anchors` adds.
fn slug(heading: &str, labels: &HashSet<String>) -> String {
    fn push(slug: &mut String, character: char) {
        if character.is_alphanumeric() || matches!(character, '-' | '_') {
            slug.extend(character.to_lowercase());
        } else if character == ' ' {
            slug.push('-');
        }
    }
    let mut slug = String::new();
    let mut previous: Option<char> = None;
    let mut rest = heading;
    while let Some(character) = rest.chars().next() {
        if character == '`' {
            let run = rest.len() - rest.trim_start_matches('`').len();
            let body = &rest[run..];
            if let Some(end) = closing(body, run) {
                let code = &body[..end];
                // One space inside each end of a code span isn't shown.
                let code = code
                    .strip_prefix(' ')
                    .and_then(|code| code.strip_suffix(' '))
                    .filter(|code| !code.trim().is_empty())
                    .unwrap_or(code);
                code.chars().for_each(|c| push(&mut slug, c));
                rest = &body[end + run..];
                previous = Some('`');
                continue;
            }
        }
        rest = &rest[character.len_utf8()..];
        let next = rest.chars().next();
        if character == ']' && rest.starts_with('(') {
            rest = rest.find(')').map_or("", |end| &rest[end + 1..]);
        } else if character == ']'
            && let Some(label) = rest.strip_prefix('[')
            && let Some(end) = label.find(']')
            && labels.contains(&label[..end].trim().to_lowercase())
        {
            rest = &label[end + 1..];
        } else if character == '&'
            && let Some((named, length)) = character_reference(rest)
        {
            push(&mut slug, named);
            rest = &rest[length..];
            previous = Some(named);
            continue;
        } else if character == '<'
            && rest.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic())
            && let Some(end) = rest.find('>')
        {
            rest = &rest[end + 1..];
        } else if character != '_'
            || (previous.is_some_and(char::is_alphanumeric)
                && next.is_some_and(char::is_alphanumeric))
        {
            push(&mut slug, character);
        }
        previous = Some(character);
    }
    slug
}

/// Returns the character that the reference starting `text`, after its `&`,
/// names, and the reference's length in `text` with its `;`. It reads a
/// decimal or hexadecimal number and the names that Markdown pages use.
fn character_reference(text: &str) -> Option<(char, usize)> {
    let (name, _) = text.split_once(';')?;
    let number = name
        .strip_prefix('#')
        .map(|digits| match digits.strip_prefix(['x', 'X']) {
            Some(digits) => u32::from_str_radix(digits, 16),
            None => digits.parse(),
        });
    let named = match (number, name) {
        (Some(number), _) => char::from_u32(number.ok()?)?,
        (None, "amp") => '&',
        (None, "lt") => '<',
        (None, "gt") => '>',
        (None, "quot") => '"',
        (None, "apos") => '\'',
        (None, "nbsp") => '\u{a0}',
        (None, _) => return None,
    };
    Some((named, name.len() + 1))
}

/// Returns the `id` of each HTML element on the line, and the `name` of each
/// `<a>` element, with or without quotes.
fn explicit(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (start, _) in line.match_indices('<') {
        let tag = &line[start + 1..];
        if !tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let mut attributes = tag.split_whitespace();
        let anchor = attributes.next() == Some("a");
        for attribute in attributes {
            let value = attribute
                .strip_prefix("id=")
                .or_else(|| attribute.strip_prefix("name=").filter(|_| anchor));
            found.extend(value.map(|value| value.trim_matches(['"', '\'', '/']).to_owned()));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heading_fragment_leaves_out_markup_and_keeps_code() {
        for (heading, fragment) in [
            ("The _emphasized_ word", "the-emphasized-word"),
            ("The *emphasized* word", "the-emphasized-word"),
            (
                "The **strong** and __strong__ words",
                "the-strong-and-strong-words",
            ),
            ("A snake_case name", "a-snake_case-name"),
            ("Use `--flag <value>` here", "use---flag-value-here"),
            ("Set `_private_` and `` a`b ``", "set-_private_-and-ab"),
            ("A <kbd>key</kbd> and 1 < 2", "a-key-and-1--2"),
            ("Tom &amp; Jerry", "tom--jerry"),
            (
                "A&nbsp;B &lt;C&gt; &quot;D&apos; caf&#233; &#xE9;t&#xe9;",
                "ab-c-d-caf\u{e9}-\u{e9}t\u{e9}",
            ),
            (
                "An &unknown; name, `&amp;` in code, and R&D; done",
                "an-unknown-name-amp-in-code-and-rd-done",
            ),
            ("A [ref link][r] heading", "a-ref-link-heading"),
            (
                "A [ref link][R] and a [collapsed][] one",
                "a-ref-link-and-a-collapsed-one",
            ),
            ("An item[0][none] index", "an-item0none-index"),
        ] {
            let labels = HashSet::from(["r".to_owned(), "collapsed".to_owned()]);
            assert_eq!(slug(heading, &labels), fragment, "{heading}");
        }
    }
}
