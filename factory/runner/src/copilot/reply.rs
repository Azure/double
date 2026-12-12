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

/// The JSON object that ends the reply: the value that starts at its last top-level `{`, such
/// as the result after an agent's working notes, or inside a fenced block. When that value
/// doesn't parse, or the object found is followed by the rest of a larger value, the error says
/// where, rather than letting an object nested inside it stand in for the result.
fn result(reply: &str) -> Result<&str, String> {
    let start = outermost(reply).ok_or("the agent's reply has no JSON object")?;
    let text = &reply[start..];
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    match values.next() {
        Some(Ok(Value::Object(_))) => {
            let end = values.byte_offset();
            let after = text[end..].trim_start();
            if after.starts_with([',', ']', '}']) {
                let (line, column) = place(reply, reply.len() - after.len());
                return Err(format!(
                    "the JSON object that starts at line {} is followed by `{}` at line {line}, \
                     column {column}, so it is part of a larger value that doesn't parse",
                    place(reply, start).0,
                    &after[..1]
                ));
            }
            Ok(&text[..end])
        }
        Some(Err(error)) => {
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
            Err(format!(
                "the JSON at the end of the reply doesn't parse: {message} at line {line}, \
                 column {column}{quoted}"
            ))
        }
        _ => Err("the agent's reply has no JSON object".to_owned()),
    }
}

/// The byte where the reply's last top-level `{` starts: the last `{` met when every `{` and `}`
/// before it is matched. Braces are counted inside strings too, so a string that a malformed
/// value leaves open doesn't hide the result's own braces; the paired braces of a path such as
/// `/items/{id}` don't change the count.
fn outermost(reply: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut found = None;
    for (at, character) in reply.char_indices() {
        match character {
            '{' => {
                if depth == 0 {
                    found = Some(at);
                }
                depth += 1;
            }
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    found
}

/// The line and column, both counted from 1, of the byte at `at` in `text`.
fn place(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at];
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    (before.matches('\n').count() + 1, at - line_start + 1)
}
