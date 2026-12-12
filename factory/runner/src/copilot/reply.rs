//! The result at the end of an agent's reply: the JSON object the step's output keeps, or the
//! `reply-not-json` reason when the reply ends in JSON that doesn't parse.
use super::brief;
use serde_json::Value;
use std::{fs, path::Path};

/// The reason this program gives when the agent's reply has no result it can keep.
const NOT_JSON: &str = "reply-not-json";

/// Writes the JSON object that ends the agent's reply to `output`, as the agent wrote it.
pub(super) fn keep(reply: &str, output: &Path) -> Result<(), String> {
    let object =
        result(reply).map_err(|why| format!("{NOT_JSON}: {why}, so the step has no output"))?;
    fs::write(output, format!("{object}\n"))
        .map_err(|error| format!("cannot write `{}`: {error}", output.display()))
}

/// The JSON object that ends the reply, such as the result after an agent's working notes, or
/// inside a fenced block. The search tries each `{` in turn. An object that parses is kept as
/// the latest result found, and the search goes on after it, so an object nested in it never
/// stands in for it. A `{` whose value doesn't parse is skipped with everything [`skip`] counts
/// as part of it. When the last such `{` comes after the last object, or the object found is
/// followed by the rest of a larger value, the reply ends in JSON that doesn't parse, and the
/// error says where.
fn result(reply: &str) -> Result<&str, String> {
    let mut found = None;
    let mut broken = None;
    let mut at = 0;
    while let Some(offset) = reply[at..].find('{') {
        let start = at + offset;
        let text = &reply[start..];
        let mut values = serde_json::Deserializer::from_str(text).into_iter::<Value>();
        match values.next() {
            Some(Ok(_)) => {
                at = start + values.byte_offset();
                found = Some((start, at));
                broken = None;
            }
            Some(Err(error)) => {
                at = start + skip(text, &error);
                broken.get_or_insert((start, error));
            }
            None => break,
        }
    }
    if let Some((start, error)) = broken {
        return Err(unparsed(reply, start, &error));
    }
    let (start, end) = found.ok_or("the agent's reply has no JSON object")?;
    let after = reply[end..].trim_start();
    if after.starts_with([',', ']', '}']) {
        let (line, column) = place(reply, reply.len() - after.len());
        return Err(format!(
            "the JSON object that starts at line {} is followed by `{}` at line {line}, column \
             {column}, so it is part of a larger value that doesn't parse",
            place(reply, start).0,
            &after[..1]
        ));
    }
    Ok(&reply[start..end])
}

/// How many bytes of `text`, which starts with a `{` whose value doesn't parse, belong to that
/// value: up to the `}` that closes it, or, when no `}` closes it, up to where parsing failed.
/// Braces are counted inside strings too, so a string that a malformed value leaves open
/// doesn't hide the value's own closing brace. A `{` that no `}` closes, such as in a path
/// written as `/items/{id`, gives up at once, so the result after it is still found.
fn skip(text: &str, error: &serde_json::Error) -> usize {
    let mut depth = 0_usize;
    for (at, character) in text.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    let line_start: usize = text
        .split_inclusive('\n')
        .take(error.line().saturating_sub(1))
        .map(str::len)
        .sum();
    let mut failed = (line_start + error.column().saturating_sub(1)).clamp(1, text.len());
    while !text.is_char_boundary(failed) {
        failed += 1;
    }
    failed
}

/// The `reply-not-json` reason for the value at `start` that doesn't parse: the parse error, its
/// line and column in the reply, and the start of that line.
fn unparsed(reply: &str, start: usize, error: &serde_json::Error) -> String {
    let (line, column) = place(reply, start);
    let (line, column) = match error.line() {
        1 => (line, column + error.column() - 1),
        more => (line + more - 1, error.column()),
    };
    let error = error.to_string();
    let message = error
        .rsplit_once(" at line ")
        .map_or(&*error, |(message, _)| message);
    let quoted = reply.lines().nth(line - 1).map_or(String::new(), |text| {
        format!(
            ": `{}`",
            brief(text.trim()).chars().take(120).collect::<String>()
        )
    });
    format!(
        "the JSON at the end of the reply doesn't parse: {message} at line {line}, column \
         {column}{quoted}"
    )
}

/// The line and column, both counted from 1, of the byte at `at` in `text`.
fn place(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at];
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    (before.matches('\n').count() + 1, at - line_start + 1)
}
