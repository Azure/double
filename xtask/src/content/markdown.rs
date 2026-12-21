//! How the content rules read a Markdown file: which lines are outside a
//! fenced code block, and what a line says outside its inline code.

/// Returns each line outside a fenced code block, with its number, counted
/// from 1, and without its indentation and list item markers. The lines that
/// open and close a fence are left out too.
pub(super) fn lines(text: &str) -> Vec<(usize, &str)> {
    unfenced(text)
        .into_iter()
        .map(|(number, _, trimmed)| (number, trimmed))
        .collect()
}

/// Returns the lines that `lines` returns, without the lines of an indented
/// code block. Such a block starts at a line with four spaces or a tab before
/// it, after an empty line, and runs while the lines are indented or empty.
/// Indentation continues a list item instead when the text before the empty
/// line is a list item or is indented itself, so those lines stay.
pub(super) fn outside_code(text: &str) -> Vec<(usize, &str)> {
    let mut lines = Vec::new();
    let mut code = false;
    let mut after_empty = true;
    let mut margin = true;
    for (number, line, trimmed) in unfenced(text) {
        if trimmed.is_empty() {
            after_empty = true;
            lines.push((number, trimmed));
            continue;
        }
        let indented = line.starts_with("    ") || line.starts_with('\t');
        code = indented && (code || (after_empty && margin));
        after_empty = false;
        if !code {
            // Neither indentation nor a list marker came off the line.
            margin = line == trimmed;
            lines.push((number, trimmed));
        }
    }
    lines
}

/// Returns each line outside a fenced code block: its number, the line as
/// written, and the line without its indentation and list item markers.
fn unfenced(text: &str) -> Vec<(usize, &str, &str)> {
    let mut lines = Vec::new();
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
        if fence.is_none() && marker.is_none() {
            lines.push((index + 1, line, trimmed));
        }
    }
    lines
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
pub(super) fn without_code(line: &str) -> String {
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
pub(super) fn closing(text: &str, run: usize) -> Option<usize> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_outside_a_fence_keep_their_numbers_and_lose_their_list_markers() {
        let text = "# Title\n- one\n  ```console\n  - code\n  ```\n2. two\n";

        assert_eq!(lines(text), [(1, "# Title"), (2, "one"), (6, "two")]);
    }

    #[test]
    fn an_indented_code_block_starts_after_an_empty_line_at_the_margin() {
        let text = "Text.\n\n    code\n\n    more code\nText.\n    wrapped text\n\n- item\n\n    item text\n\nText.\n\n\tcode\n";
        let kept: Vec<usize> = outside_code(text)
            .iter()
            .filter(|(_, line)| !line.is_empty())
            .map(|(number, _)| *number)
            .collect();

        assert_eq!(kept, [1, 6, 7, 9, 11, 13]);
    }

    #[test]
    fn inline_code_becomes_a_space() {
        assert_eq!(without_code("Run `a` and ``b ` c``."), "Run   and  .");
    }
}
