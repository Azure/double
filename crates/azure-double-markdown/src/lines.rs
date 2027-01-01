//! Which lines of a Markdown file are outside a code block, and what a line says
//! outside its inline code.

use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};

use crate::parser;

/// Returns each line outside a fenced code block, with its number, counted
/// from 1, and without its indentation and list item markers. The lines that
/// open and close a fence are left out too.
#[must_use]
pub fn lines(text: &str) -> Vec<(usize, &str)> {
    unfenced(text)
        .into_iter()
        .map(|(number, _, trimmed, _)| (number, trimmed))
        .collect()
}

/// Returns the lines that `lines` returns, without the lines of an indented
/// code block.
///
/// Such a block is a block of lines indented four spaces or a tab more than their
/// container's text, after an empty line or at the start of the container.
#[must_use]
pub fn outside_code(text: &str) -> Vec<(usize, &str)> {
    unfenced(text)
        .into_iter()
        .filter(|&(_, _, _, indented)| !indented)
        .map(|(number, _, trimmed, _)| (number, trimmed))
        .collect()
}

/// Returns the text of each fenced code block, with the number of its first
/// line, counted from 1, and without the indentation and block quote markers of
/// the block's container. An empty block is left out.
#[must_use]
pub fn fenced(text: &str) -> Vec<(usize, String)> {
    let mut blocks = Vec::new();
    let mut open: Option<(usize, String)> = None;
    let mut inside = false;
    for (event, range) in parser(text).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => inside = true,
            Event::End(TagEnd::CodeBlock) => {
                inside = false;
                blocks.extend(open.take());
            }
            Event::Text(code) if inside => {
                let line = text[..range.start].matches('\n').count() + 1;
                open.get_or_insert((line, String::new())).1.push_str(&code);
            }
            _ => {}
        }
    }
    blocks
}

/// Returns each line outside a fenced code block: its number, the line as
/// written, the line without its indentation and list item markers, and
/// whether the line is in an indented code block.
///
/// The page is read as `CommonMark`, so a fence or an indented code block in a
/// list item or a block quote ends where that container ends, and a fence
/// that nothing closes runs to the end of its container.
fn unfenced(text: &str) -> Vec<(usize, &str, &str, bool)> {
    let breaks: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
    let line = |offset: usize| breaks.partition_point(|&at| at < offset);
    let count = text.lines().count();
    let (mut fenced, mut indented) = (vec![false; count], vec![false; count]);
    for (event, range) in parser(text).into_offset_iter() {
        let Event::Start(Tag::CodeBlock(kind)) = event else {
            continue;
        };
        let code = match kind {
            CodeBlockKind::Fenced(_) => &mut fenced,
            CodeBlockKind::Indented => &mut indented,
        };
        if range.end > range.start {
            for number in line(range.start)..=line(range.end - 1) {
                if let Some(code) = code.get_mut(number) {
                    *code = true;
                }
            }
        }
    }
    text.lines()
        .enumerate()
        .filter(|&(index, _)| !fenced[index])
        .map(|(index, line)| (index + 1, line, without_list_markers(line), indented[index]))
        .collect()
}
/// Returns the line without its indentation and the list item markers that
/// start it: `-`, `*`, or `+`, or a number with `.` or `)`, each followed by a
/// space or a tab, as in `CommonMark`.
#[must_use]
pub fn without_list_markers(line: &str) -> &str {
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

/// Returns the line with each inline code span replaced by a space.
///
/// As in `CommonMark`, a span opens with a run of backticks and closes at the next run
/// of the same length. A run that nothing closes stays text, and so does a
/// backtick escaped with a backslash.
#[must_use]
pub fn without_code(line: &str) -> String {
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
    fn a_fence_ends_with_its_list_item_and_indented_code_opens_no_fence() {
        assert!(lines("- Item\n\n  ~~~\n  code\n# After\n").contains(&(5, "# After")));
        assert!(outside_code("Text\n\n    ~~~\n\n# Real\n").contains(&(5, "# Real")));
    }

    #[test]
    fn a_fenced_block_is_read_without_its_containers_markers() {
        let text = "Text.\n\n> - ```sh\n>   one\n>   two\n>   ```\n\n    indented\n\n~~~\nthree\n";

        assert_eq!(
            fenced(text),
            [(4, "one\ntwo\n".to_owned()), (11, "three\n".to_owned())]
        );
    }

    #[test]
    fn inline_code_becomes_a_space() {
        assert_eq!(without_code("Run `a` and ``b ` c``."), "Run   and  .");
    }
}
