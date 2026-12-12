//! The blocks of a markdown use case that can put something in scope: each paragraph, list item,
//! table row, and fenced code block, with the headings it sits under.

/// One block of the use case.
#[derive(Debug)]
pub(crate) struct Block {
    /// The block's text with its line breaks and runs of spaces as single spaces. A list item
    /// drops its marker; a table row keeps its pipes; a code block drops its fences.
    pub(crate) text: String,
    /// The headings the block sits under, outermost first.
    pub(crate) headings: Vec<String>,
}

/// A parsed use case: its blocks, and every heading it has.
pub(crate) struct Document {
    pub(crate) blocks: Vec<Block>,
    pub(crate) headings: Vec<String>,
}

/// `text` with every run of whitespace as one space, trimmed.
pub(crate) fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The heading level and text of an ATX heading line.
fn heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim_start();
    let level = trimmed.chars().take_while(|&c| c == '#').count();
    let rest = &trimmed[level..];
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    Some((level, collapse(rest.trim().trim_end_matches('#'))))
}

/// The text after a list item's marker: `-`, `*`, `+`, or a number with `.` or `)`.
fn list_item(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some(rest);
        }
    }
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    let rest = &trimmed[digits..];
    (digits > 0)
        .then(|| rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")))
        .flatten()
}

/// A table row: a line that starts with a pipe.
fn table_row(line: &str) -> bool {
    line.trim_start().starts_with('|')
}

/// A table's separator row, such as `|---|:---:|`.
fn separator(line: &str) -> bool {
    table_row(line)
        && line.contains('-')
        && line
            .trim()
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// A code fence: three or more backticks or tildes.
fn fence(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("```") || trimmed.starts_with("~~~")
}

/// What kind of block is open while lines accumulate.
#[derive(PartialEq)]
enum Open {
    None,
    Paragraph,
    Item,
    Code,
}

/// Ends the open block, if it has text, under the headings on `stack`.
fn close(current: &mut String, stack: &[(usize, String)], blocks: &mut Vec<Block>) {
    let text = collapse(current);
    if !text.is_empty() {
        blocks.push(Block {
            text,
            headings: stack.iter().map(|(_, text)| text.clone()).collect(),
        });
    }
    current.clear();
}

/// Splits a use case into its blocks. A table's header row names columns, so it isn't a block.
pub(crate) fn parse(text: &str) -> Document {
    let lines: Vec<&str> = text.lines().collect();
    let mut document = Document {
        blocks: Vec::new(),
        headings: Vec::new(),
    };
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut open = Open::None;
    let mut current = String::new();
    for (index, line) in lines.iter().enumerate() {
        if open == Open::Code {
            if fence(line) {
                close(&mut current, &stack, &mut document.blocks);
                open = Open::None;
            } else {
                current.push(' ');
                current.push_str(line);
            }
            continue;
        }
        if line.trim().is_empty() {
            close(&mut current, &stack, &mut document.blocks);
            open = Open::None;
        } else if fence(line) {
            close(&mut current, &stack, &mut document.blocks);
            open = Open::Code;
        } else if let Some((level, text)) = heading(line) {
            close(&mut current, &stack, &mut document.blocks);
            open = Open::None;
            stack.retain(|(above, _)| *above < level);
            stack.push((level, text.clone()));
            document.headings.push(text);
        } else if table_row(line) {
            close(&mut current, &stack, &mut document.blocks);
            open = Open::None;
            let header = lines.get(index + 1).is_some_and(|next| separator(next));
            if !separator(line) && !header {
                current.push_str(line);
                close(&mut current, &stack, &mut document.blocks);
            }
        } else if let Some(rest) = list_item(line) {
            close(&mut current, &stack, &mut document.blocks);
            open = Open::Item;
            current.push_str(rest);
        } else {
            let line = line.trim_start().strip_prefix('>').unwrap_or(line);
            if open == Open::None {
                open = Open::Paragraph;
            }
            current.push(' ');
            current.push_str(line);
        }
    }
    close(&mut current, &stack, &mut document.blocks);
    document
}

/// The code spans in `text`: each run of backticks up to the next run of the same length.
pub(crate) fn code_spans(text: &str) -> Vec<String> {
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = &rest[start..];
        let ticks = after.chars().take_while(|&c| c == '`').count();
        let body = &after[ticks..];
        let marker = "`".repeat(ticks);
        let Some(end) = find_run(body, &marker) else {
            break;
        };
        spans.push(body[..end].trim().to_owned());
        rest = &body[end + ticks..];
    }
    spans
}

/// Where a backtick run of exactly `marker`'s length starts in `text`.
fn find_run(text: &str, marker: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = text[from..].find(marker) {
        let at = from + found;
        let run = text[at..].chars().take_while(|&c| c == '`').count();
        if run == marker.len() {
            return Some(at);
        }
        from = at + run;
    }
    None
}
