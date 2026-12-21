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
/// a letter, a digit, `-`, or `_`.
///
/// A link's target, the label of a reference link, which is one of `labels`,
/// an HTML tag or comment, and the `_` that marks emphasis aren't text a reader
/// sees. Whether an `_` marks emphasis follows `CommonMark`'s flanking rules,
/// so the `_` in `snake_case` and both in `foo__bar` stay. A backslash before
/// punctuation makes it text. A character reference, such as `&amp;`, is the
/// character it names, and an autolink, such as `<https://example.com>`, is
/// its address. Inside a code span, every character is text. A heading that
/// repeats an earlier one gets `-1`, `-2`, and so on, which `anchors` adds.
fn slug(heading: &str, labels: &HashSet<String>) -> String {
    fn push(slug: &mut String, character: char) {
        if character.is_alphanumeric() || matches!(character, '-' | '_') {
            slug.extend(character.to_lowercase());
        } else if character == ' ' {
            slug.push('-');
        }
    }
    let mut slug = String::new();
    for piece in emphasized(visible(heading, labels)) {
        match piece {
            Piece::Text(character) => push(&mut slug, character),
            Piece::Run(run) => (0..run.left).for_each(|_| slug.push('_')),
        }
    }
    slug
}

/// A part of a heading as a reader sees it: a character of text, or a run of
/// `_` that can mark emphasis.
#[derive(Clone, Copy)]
enum Piece {
    Text(char),
    Run(Run),
}

/// A run of `_` outside code.
#[derive(Clone, Copy)]
struct Run {
    /// How many `_` the run has.
    length: usize,
    /// How many of them no emphasis has used yet; these are text.
    left: usize,
    /// Whether the run can open emphasis.
    open: bool,
    /// Whether the run can close emphasis.
    close: bool,
}

/// Returns the pieces of the heading that a reader can see, with each run of
/// `_` outside code kept whole for `emphasized` to read.
fn visible(heading: &str, labels: &HashSet<String>) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut rest = heading;
    while let Some(character) = rest.chars().next() {
        let before = heading[..heading.len() - rest.len()].chars().next_back();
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
                pieces.extend(code.chars().map(Piece::Text));
                rest = &body[end + run..];
                continue;
            }
            pieces.extend(rest[..run].chars().map(Piece::Text));
            rest = body;
            continue;
        }
        if character == '_' {
            let length = rest.len() - rest.trim_start_matches('_').len();
            let after = rest[length..].chars().next();
            let (open, close) = flanking(before, after);
            pieces.push(Piece::Run(Run {
                length,
                left: length,
                open,
                close,
            }));
            rest = &rest[length..];
            continue;
        }
        rest = &rest[character.len_utf8()..];
        if character == '\\'
            && let Some(escaped) = rest.chars().next().filter(char::is_ascii_punctuation)
        {
            pieces.push(Piece::Text(escaped));
            rest = &rest[escaped.len_utf8()..];
        } else if character == ']' && rest.starts_with('(') {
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
            pieces.push(Piece::Text(named));
            rest = &rest[length..];
        } else if character == '<'
            && let Some(length) = autolink(rest)
        {
            pieces.extend(rest[..length].chars().map(Piece::Text));
            rest = &rest[length + 1..];
        } else if character == '<'
            && let Some(length) = html(rest)
        {
            rest = &rest[length..];
        } else {
            pieces.push(Piece::Text(character));
        }
    }
    pieces
}

/// Returns whether a run of `_` between the characters `before` and `after`
/// can open and can close emphasis, by `CommonMark`'s flanking rules. The
/// start and the end of the heading count as whitespace.
fn flanking(before: Option<char>, after: Option<char>) -> (bool, bool) {
    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let punctuation = |c: Option<char>| {
        c.is_some_and(|c| {
            c.is_ascii_punctuation()
                || !(c.is_alphanumeric() || c.is_whitespace() || c.is_control())
        })
    };
    let left = !space(after) && (!punctuation(after) || space(before) || punctuation(before));
    let right = !space(before) && (!punctuation(before) || space(after) || punctuation(after));
    (
        left && (!right || punctuation(before)),
        right && (!left || punctuation(after)),
    )
}

/// Matches the runs of `_` that close emphasis with the nearest runs before
/// them that open it, as `CommonMark` does, and leaves in each run only the
/// `_` that no emphasis uses.
fn emphasized(mut pieces: Vec<Piece>) -> Vec<Piece> {
    for closer in 0..pieces.len() {
        while let Piece::Run(close) = pieces[closer] {
            if !close.close || close.left == 0 {
                break;
            }
            // A run that can both open and close matches no run whose length
            // makes the sum a multiple of 3, unless both lengths are.
            let opener = (0..closer).rev().find(|&index| {
                matches!(pieces[index], Piece::Run(open) if open.open
                    && open.left > 0
                    && !((open.close || close.open)
                        && (open.length + close.length) % 3 == 0
                        && !(open.length % 3 == 0 && close.length % 3 == 0)))
            });
            let Some(opener) = opener else {
                break;
            };
            let Piece::Run(open) = pieces[opener] else {
                break;
            };
            let used = if open.left >= 2 && close.left >= 2 {
                2
            } else {
                1
            };
            if let Piece::Run(run) = &mut pieces[opener] {
                run.left -= used;
            }
            if let Piece::Run(run) = &mut pieces[closer] {
                run.left -= used;
            }
            // Runs inside the emphasis can no longer open one that ends later.
            for piece in &mut pieces[opener + 1..closer] {
                if let Piece::Run(run) = piece {
                    run.open = false;
                }
            }
        }
    }
    pieces
}

/// Returns the length of the address of the autolink whose `<` comes just
/// before `text`, as in `<https://example.com>` or `<dev@example.com>`, or
/// `None` when `text` starts no autolink.
fn autolink(text: &str) -> Option<usize> {
    let end = text.find('>')?;
    let address = &text[..end];
    if address.is_empty() || address.contains(|c: char| c.is_whitespace() || c == '<') {
        return None;
    }
    let uri = address.split_once(':').is_some_and(|(scheme, _)| {
        (2..=32).contains(&scheme.len())
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    let email = address.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.is_empty()
            && !address.contains('\\')
            && domain.split('.').all(|label| {
                !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            })
    });
    (uri || email).then_some(end)
}

/// Returns the length, with its `>`, of the HTML tag or comment whose `<`
/// comes just before `text`, or `None` when `text` starts neither. A tag has a
/// name of letters, digits, and `-`, and an opening tag can have attributes,
/// with or without values, and end with `/`. Other text after a `<` is text.
fn html(text: &str) -> Option<usize> {
    if let Some(comment) = text.strip_prefix("!--") {
        return comment.find("-->").map(|end| 3 + end + 3);
    }
    let (closing, body) = match text.strip_prefix('/') {
        Some(body) => (true, body),
        None => (false, text),
    };
    if !body.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let name = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(body.len());
    let mut rest = &body[name..];
    if !closing {
        loop {
            let trimmed = rest.trim_start();
            let spaced = trimmed.len() < rest.len();
            let attribute = trimmed
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '-')))
                .unwrap_or(trimmed.len());
            if !spaced
                || attribute == 0
                || !trimmed.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '_' | ':'))
            {
                break;
            }
            rest = &trimmed[attribute..];
            if let Some(value) = rest.trim_start().strip_prefix('=') {
                let value = value.trim_start();
                rest = if let Some(quote @ ('"' | '\'')) = value.chars().next() {
                    let end = value[1..].find(quote)?;
                    &value[end + 2..]
                } else {
                    let end = value
                        .find(|c: char| {
                            c.is_whitespace() || matches!(c, '"' | '\'' | '=' | '<' | '>' | '`')
                        })
                        .unwrap_or(value.len());
                    if end == 0 {
                        return None;
                    }
                    &value[end..]
                };
            }
        }
    }
    let rest = rest.trim_start();
    let rest = if closing {
        rest
    } else {
        rest.strip_prefix('/').unwrap_or(rest)
    };
    rest.starts_with('>').then(|| text.len() - rest.len() + 1)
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
    fn an_underscore_that_is_no_emphasis_stays_in_the_fragment() {
        for (heading, fragment) in [
            ("foo__bar", "foo__bar"),
            (
                "A snake__case and a_b_c name",
                "a-snake__case-and-a_b_c-name",
            ),
            ("The __init__ method", "the-init-method"),
            ("A _b_c_ d", "a-b_c-d"),
            ("foo_ bar_", "foo_-bar_"),
            ("_one", "_one"),
            ("An \\_escaped\\_ word", "an-_escaped_-word"),
            (
                "A __strong _and_ emphasized__ word",
                "a-strong-and-emphasized-word",
            ),
            ("Use `__x__` and __y__", "use-__x__-and-y"),
        ] {
            assert_eq!(slug(heading, &HashSet::new()), fragment, "{heading}");
        }
    }

    #[test]
    fn a_fence_inside_a_block_quote_or_a_list_item_hides_its_headings() {
        let page = "> ## Quoted\n>\n> ```\n> # Ghost\n> ```\n\n> > ~~~\n> > # Deep\n> > ~~~\n\n- ```\n  # Listed\n  ```\n\n> ```\n# After a quote\n\n- ```\n  code\n# After a list\n";
        let found = anchors(page);

        for anchor in ["quoted", "after-a-quote", "after-a-list"] {
            assert!(found.contains(anchor), "{anchor}: {found:?}");
        }
        for anchor in ["ghost", "deep", "listed"] {
            assert!(!found.contains(anchor), "{anchor}: {found:?}");
        }
    }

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
