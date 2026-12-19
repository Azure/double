//! Wording rules for the documentation that the documentation instructions
//! cover: no words that date a statement, no sentence that opens with
//! "There is", "There's", or "There are", and no curly quotes.
//!
//! The rules skip fenced code blocks, inline code, and quoted lines that start
//! with `>`. They read the rest of each line, including link targets and HTML
//! comments.

use std::path::Path;

use super::Finding;

/// Words that tie a statement to the time it was written. The documentation
/// describes the product as it is, in present tense, and leaves out temporary
/// conditions.
const TEMPORAL: [&str; 4] = ["yet", "currently", "for now", "today"];

const OPENERS: [&str; 4] = ["There is ", "There's ", "There\u{2019}s ", "There are "];

const CURLY: [char; 4] = ['\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}'];

/// Whether the rules apply to the file: Markdown under `docs/`, any
/// `README.md`, `CONTRIBUTING.md`, and `AGENTS.md`, except fixtures, which hold
/// test data.
pub(super) fn applies(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let markdown = Path::new(name)
        .extension()
        .is_some_and(|extension| extension == "md");
    let covered = (path.starts_with("docs/") && markdown)
        || name == "README.md"
        || path == "CONTRIBUTING.md"
        || path == "AGENTS.md";
    covered && !path.split('/').any(|part| part == "fixtures")
}

/// Checks each prose line of a Markdown file.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for (index, line) in text.lines().enumerate() {
        // A fence can open on a list item's own line, after its markers. Inside
        // a fence, a list marker is code, so only indentation comes off.
        let trimmed = match fence {
            None => without_list_markers(line),
            Some(_) => line.trim_start(),
        };
        let marker = fence_marker(trimmed);
        match (fence, marker) {
            (None, Some(marker)) => fence = Some(marker),
            // A fence closes only on a run of its own character, at least as
            // long as the one that opened it, with nothing after it.
            (Some((open, length)), Some((character, run)))
                if character == open
                    && run >= length
                    && trimmed[run * character.len_utf8()..].trim().is_empty() =>
            {
                fence = None;
            }
            _ => {}
        }
        if fence.is_some() || marker.is_some() || trimmed.starts_with('>') {
            continue;
        }
        let prose = without_code(without_list_markers(line));
        let mut finding = |message: String| findings.push(Finding::error(path, index + 1, message));
        for word in TEMPORAL {
            if contains_word(&prose, word) {
                finding(format!(
                    "\"{word}\" dates the statement. Describe the product as it is, in present tense, and leave out the time."
                ));
            }
        }
        for opener in OPENERS {
            if opens_sentence(&prose, opener) {
                finding(format!(
                    "A sentence opens with \"{}\". Start it with the thing it describes, as in \"Azure Double has no ...\".",
                    opener.trim_end()
                ));
            }
        }
        if prose.contains(CURLY) {
            finding("The line has a curly quote. Use a straight quote instead.".into());
        }
    }
    findings
}

/// Returns the line without its indentation and the list item markers that
/// start it: `-`, `*`, or `+`, or a number with `.` or `)`, each followed by a
/// space or a tab, as in `CommonMark`.
fn without_list_markers(line: &str) -> &str {
    let mut rest = line.trim_start();
    loop {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let marker = match rest.as_bytes().first() {
            Some(b'-' | b'*' | b'+') => 1,
            _ if (1..=9).contains(&digits)
                && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) =>
            {
                digits + 1
            }
            _ => return rest,
        };
        match rest.as_bytes().get(marker) {
            Some(b' ' | b'\t') => rest = rest[marker..].trim_start(),
            _ => return rest,
        }
    }
}

/// Returns the character and length of the run of three or more backticks or
/// tildes that starts a fence line, or `None` for another line. As in
/// `CommonMark`, a backtick fence's info string can't contain a backtick, so
/// such a line opens no fence; `without_code` then finds any inline code on it,
/// which needs a closing run of the same length.
fn fence_marker(line: &str) -> Option<(char, usize)> {
    let character = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let run = line.chars().take_while(|&c| c == character).count();
    let info = &line[run * character.len_utf8()..];
    (run >= 3 && !(character == '`' && info.contains('`'))).then_some((character, run))
}

/// Returns the line with each inline code span replaced by a space. As in
/// `CommonMark`, a span opens with a run of backticks and closes at the next run
/// of the same length. A run that nothing closes stays text, and so does a
/// backtick escaped with a backslash.
fn without_code(line: &str) -> String {
    let mut prose = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let escapes = rest[..start].len() - rest[..start].trim_end_matches('\\').len();
        if escapes % 2 == 1 {
            prose.push_str(&rest[..=start]);
            rest = &rest[start + 1..];
            continue;
        }
        prose.push_str(&rest[..start]);
        let after = &rest[start..];
        let run = after.len() - after.trim_start_matches('`').len();
        let body = &after[run..];
        if let Some(end) = closing(body, run) {
            prose.push(' ');
            rest = &body[end + run..];
        } else {
            prose.push_str(&after[..run]);
            rest = body;
        }
    }
    prose.push_str(rest);
    prose
}

/// Returns where the first run of exactly `run` backticks starts in `text`.
fn closing(text: &str, run: usize) -> Option<usize> {
    let mut offset = 0;
    while let Some(start) = text[offset..].find('`') {
        let at = offset + start;
        let length = text[at..].len() - text[at..].trim_start_matches('`').len();
        if length == run {
            return Some(at);
        }
        offset = at + length;
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<usize> {
        check("docs/page.md", text)
            .iter()
            .map(|finding| finding.line)
            .collect()
    }

    #[test]
    fn temporal_words_are_found_as_whole_words_in_any_case() {
        let text = "The task doesn't support it yet.\nCurrently, the task runs.\nKeep it for now.\nToday the portal shows it.\nThe yeti eats.\nThe currentlyish rule.\n";

        assert_eq!(lines(text), [1, 2, 3, 4]);
        assert_eq!(
            check("docs/page.md", "Not yet.")[0].to_string(),
            "error: docs/page.md:1: \"yet\" dates the statement. Describe the product as it is, in present tense, and leave out the time."
        );
    }

    #[test]
    fn there_openers_are_found_only_at_the_start_of_a_sentence() {
        let text = "There is a task.\nIt runs. There's a step.\n- There are two.\n| There is a cell |\nIf There is text.\nThe step is there.\nThese are steps.\n";

        assert_eq!(lines(text), [1, 2, 3, 4]);
    }

    #[test]
    fn inline_code_closes_on_a_run_of_the_same_length() {
        assert_eq!(
            lines("The message is `` `x` doesn't run yet ``.\n"),
            Vec::<usize>::new()
        );
        assert_eq!(lines("A lone ` backtick, yet.\n"), [1]);
        assert_eq!(lines("Run ``a`` and `b`, for now.\n"), [1]);
    }

    #[test]
    fn code_quotes_and_fences_are_skipped() {
        let text = "Run `git log --since=yesterday` and `echo yet`.\n> There is a quote with yet.\n```console\n$ echo yet\nThere is output.\n```\n~~~\n```\nyet\n~~~\nThe rule reads this line for now.\n";

        assert_eq!(lines(text), [11]);
    }

    #[test]
    fn a_fence_can_open_on_a_list_item_line() {
        let text = "- ```bash\n  echo yet\n  ```\n\nThe step runs for now.\n";

        assert_eq!(lines(text), [5]);
        assert_eq!(
            lines("1. Run it:\n   2) ~~~\n      There is code.\n      ~~~\n   There is a task.\n"),
            [5]
        );
    }

    #[test]
    fn an_opener_after_an_ordered_list_marker_is_found() {
        assert_eq!(lines("1) There is a task.\n"), [1]);
        assert_eq!(lines("12. There are tasks.\n"), [1]);
        assert_eq!(
            lines("1) If there is a task, run it.\n"),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn a_triple_backtick_span_at_the_start_of_a_line_opens_no_fence() {
        let text =
            "```yet``` is a span, and the rule reads yet after it.\nThere is a line after it.\n";
        assert_eq!(lines(text), [1, 2]);
    }

    #[test]
    fn an_escaped_backtick_opens_no_code_span() {
        assert_eq!(lines("Type \\` today, then type \\` again.\n"), [1]);
    }

    #[test]
    fn an_opener_in_emphasis_is_found() {
        assert_eq!(lines("**There is** a task.\n_There are_ two.\n"), [1, 2]);
    }

    #[test]
    fn a_fence_closes_only_on_its_own_marker() {
        let text = "````markdown\n```bash\necho yet\n```\nThere is code.\n````\nThe rule reads this line for now.\n";

        assert_eq!(lines(text), [7]);
        assert_eq!(lines("```\ncode\n```bash\nyet\n```\nfor now\n"), [6]);
    }

    #[test]
    fn curly_quotes_are_found() {
        assert_eq!(
            lines("The \u{201C}portal\u{201D} opens.\nIt\u{2019}s open.\n"),
            [1, 2]
        );
        assert_eq!(
            lines("The \"portal\" opens.\nIt's open.\n"),
            Vec::<usize>::new()
        );
    }

    /// The `applyTo` globs of the documentation instructions, which `applies`
    /// follows.
    const APPLY_TO: &str = "docs/**/*.md,README.md,**/README.md,CONTRIBUTING.md,AGENTS.md";

    #[test]
    fn the_covered_pages_match_the_documentation_instructions() {
        let instructions =
            include_str!("../../../.github/instructions/documentation.instructions.md");

        assert!(
            instructions
                .lines()
                .any(|line| line == format!("applyTo: \"{APPLY_TO}\"")),
            "Update `applies`, its tests, and APPLY_TO to the instructions' applyTo line."
        );
    }

    #[test]
    fn the_rules_cover_the_documentation_pages() {
        for path in [
            "docs/page.md",
            "docs/services/graph/README.md",
            "README.md",
            "portal/README.md",
            "CONTRIBUTING.md",
            "AGENTS.md",
        ] {
            assert!(applies(path), "{path}");
        }
        for path in [
            "docs/services/services.yaml",
            "SECURITY.md",
            "factory/fixtures/prompts/docs/README.md",
            "xtask/notes.md",
        ] {
            assert!(!applies(path), "{path}");
        }
    }
}
