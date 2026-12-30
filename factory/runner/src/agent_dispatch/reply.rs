//! The result at the end of an agent's reply: the JSON object the step's output keeps, a question
//! result when the reply ends by asking the operator a question and the step can route back,
//! the `reply-asks-question` reason when it can't, or the `reply-not-json` reason when the reply
//! ends in JSON that doesn't parse.
use super::brief;
use serde_json::{Map, Value, json};
use std::{fs, io, path::Path};

/// The reason this program gives when the agent's reply has no result it can keep.
const NOT_JSON: &str = "reply-not-json";

/// The reason this program gives when the file the agent wrote its result to doesn't hold a JSON
/// object. The file decides the step's output, so the reply is not used in its place.
const NOT_OBJECT: &str = "output-file-not-json";

/// The reason this program gives when the agent's reply ends with a question and its step has no
/// route back. A run is unattended, so no one answers, and a result the agent still asks about
/// isn't settled.
const QUESTION: &str = "reply-asks-question";

/// Phrases that make a question a scope question: what the use case requires, how far its
/// requirements bind, and what the build's scope holds. Each matches whole words, so a question
/// about an `Authorization` header, an OAuth token's scopes, or `$select` asks about behavior.
/// Every other question asks about service or client behavior.
const SCOPE_PHRASES: [&str; 8] = [
    "requirement",
    "requirements",
    "use case",
    "use cases",
    "in scope",
    "out of scope",
    "authoritative",
    "which operations",
];

/// One route back the step can take: the step that answers and the output pointer that asks it.
pub(super) struct RouteBack {
    pub(super) to: String,
    pub(super) when: String,
}

/// The JSON object the agent wrote to `file`, as text, or `None` when there is no file. A missing
/// file is no failure: the agent had no tool that writes one, or ended its reply with the result
/// instead. A file that isn't a JSON object fails, naming the file and the position of the parse
/// error. A leading byte order mark, which Windows PowerShell 5.1 writes, is skipped.
pub(super) fn from_file(file: &Path) -> Result<Option<String>, String> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "{NOT_OBJECT}: cannot read `{}`: {error}",
                file.display()
            ));
        }
    };
    let text = String::from_utf8(bytes).map_err(|error| {
        format!(
            "{NOT_OBJECT}: `{}` isn't UTF-8: invalid byte at byte offset {}",
            file.display(),
            error.utf8_error().valid_up_to()
        )
    })?;
    let (mark, json) = match text.strip_prefix('\u{feff}') {
        Some(json) => ('\u{feff}'.len_utf8(), json),
        None => (0, text.as_str()),
    };
    match serde_json::from_str::<Value>(json) {
        Ok(Value::Object(_)) => Ok(Some(json.trim().to_owned())),
        Ok(_) => Err(format!(
            "{NOT_OBJECT}: `{}` holds JSON that isn't an object, so the step has no output",
            file.display()
        )),
        Err(error) => Err(format!(
            "{NOT_OBJECT}: `{}` doesn't parse: {} at line {}, column {}, byte offset {}, so the \
             step has no output",
            file.display(),
            message(&error),
            error.line(),
            error.column(),
            mark + offset(json, &error)
        )),
    }
}

/// The byte offset in `text` where `error` says parsing failed.
fn offset(text: &str, error: &serde_json::Error) -> usize {
    let line_start: usize = text
        .split_inclusive('\n')
        .take(error.line().saturating_sub(1))
        .map(str::len)
        .sum();
    line_start + error.column().saturating_sub(1)
}

/// The parse error's message without its ` at line L column C` suffix.
fn message(error: &serde_json::Error) -> String {
    let message = error.to_string();
    message
        .rsplit_once(" at line ")
        .map_or(&*message, |(message, _)| message)
        .to_owned()
}

/// Writes the step's result to `output`: `written`, the object the agent wrote to its file, or
/// else the JSON object that ends the agent's reply, as the agent wrote it. A reply that ends with
/// a question writes a question result instead when the step has `routes`, even when a result
/// comes with it: the question routes back to the step that owns its answer, and the step runs
/// again once that step answers. Without `routes`, it fails as `reply-asks-question`.
pub(super) fn keep(
    reply: &str,
    written: Option<&str>,
    output: &Path,
    routes: &[RouteBack],
) -> Result<(), String> {
    let found = result(reply);
    if let Some(question) = asks(reply, found.as_ref().ok().map(|&(_, end)| end)) {
        let Some(route) = owner(&question, routes) else {
            return Err(format!(
                "{QUESTION}: the reply ends with a question, `{question}`, and no one answers \
                 during a run, so the step has no output; decide from the step's inputs and \
                 instructions, and end the reply with the step's result"
            ));
        };
        let asked = routed(&question, route)?;
        return fs::write(output, format!("{asked}\n"))
            .map_err(|error| format!("cannot write `{}`: {error}", output.display()));
    }
    let json = if let Some(json) = written {
        json
    } else {
        let (start, end) =
            found.map_err(|why| format!("{NOT_JSON}: {why}, so the step has no output"))?;
        &reply[start..end]
    };
    fs::write(output, format!("{json}\n"))
        .map_err(|error| format!("cannot write `{}`: {error}", output.display()))
}

/// The route back that owns `question`'s answer. A question with a scope phrase goes to the
/// first route back in workflow order, the earliest step, and any other question to the last
/// one; a step with one route back sends every question there.
fn owner<'r>(question: &str, routes: &'r [RouteBack]) -> Option<&'r RouteBack> {
    let lower = question.to_lowercase();
    let words: Vec<&str> = lower
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let scoped = SCOPE_PHRASES.iter().any(|phrase| {
        let phrase: Vec<&str> = phrase.split(' ').collect();
        words.windows(phrase.len()).any(|window| window == phrase)
    });
    if scoped {
        routes.first()
    } else {
        routes.last()
    }
}

/// The question result: the question in `reply_question`, and asked of `route`'s step at its
/// pointer, such as `{"needs_evidence": {"select-scope": [{"question": ...}]}}`.
fn routed(question: &str, route: &RouteBack) -> Result<Value, String> {
    let keys = factory_runner::pointer::tokens(&route.when).unwrap_or_default();
    let Some((last, parents)) = keys.split_last() else {
        return Err(format!(
            "{QUESTION}: the reply ends with a question, `{question}`, and the route back to \
             `{}` asks at `{}`, which isn't a JSON pointer",
            route.to, route.when
        ));
    };
    let mut value = json!([{ "question": question }]);
    value = Value::Object(Map::from_iter([(last.clone(), value)]));
    for key in parents.iter().rev() {
        value = Value::Object(Map::from_iter([(key.clone(), value)]));
    }
    value["reply_question"] = json!(question);
    Ok(value)
}

/// The reason in the first line of the reply that says the agent is blocked: a line that starts
/// with `Blocked:`, in any case and with any Markdown emphasis or quoting around the word, such
/// as `**Blocked:** the input is wrong` or `**Blocked**: the input is wrong`. `None` when no line
/// does.
pub(super) fn blocked(reply: &str) -> Option<String> {
    let emphasis = |c: char| c == '*' || c == '_';
    reply.lines().find_map(|line| {
        let line = line.trim_start_matches(|c: char| c.is_whitespace() || "*_>-".contains(c));
        let (word, rest) = line.split_at_checked("Blocked".len())?;
        if !word.eq_ignore_ascii_case("Blocked") {
            return None;
        }
        let rest = rest.trim_start_matches(emphasis).strip_prefix(':')?;
        let reason = rest.trim_matches(|c: char| c.is_whitespace() || emphasis(c));
        Some(brief(reason)).filter(|reason| !reason.is_empty())
    })
}

/// The last sentence of the reply's closing text when that text ends with `?`. The closing text
/// is what follows the result that ends at `end`, or the whole reply when it has no result.
fn asks(reply: &str, end: Option<usize>) -> Option<String> {
    let closing = reply[end.unwrap_or(0)..]
        .trim_end()
        .trim_end_matches('`')
        .trim_end();
    if !closing.ends_with('?') {
        return None;
    }
    let line = closing.lines().last().unwrap_or(closing);
    let asked = &line[..line.len() - 1];
    let start = [". ", "! ", "? "]
        .iter()
        .filter_map(|stop| asked.rfind(stop).map(|at| at + stop.len()))
        .max()
        .unwrap_or(0);
    Some(brief(line[start..].trim()))
}

/// Where the JSON object that ends the reply starts and ends, such as the result after an agent's working notes, or
/// inside a fenced block. The search tries each `{` in turn. An object that parses is kept as
/// the latest result found, and the search goes on after it, so an object nested in it never
/// stands in for it. A `{` whose value doesn't parse is skipped with everything [`skip`] counts
/// as part of it. When the last such `{` comes after the last object, or the object found is
/// followed by the rest of a larger value, the reply ends in JSON that doesn't parse, and the
/// error says where.
fn result(reply: &str) -> Result<(usize, usize), String> {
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
    Ok((start, end))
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
    let mut failed = offset(text, error).clamp(1, text.len());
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
    let message = message(error);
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

#[cfg(test)]
mod tests {
    use super::{RouteBack, routed};
    use serde_json::json;

    #[test]
    fn routed_question_sits_at_the_decoded_pointer() {
        let route = RouteBack {
            to: "discover-behavior".into(),
            when: "/questions/service~1behavior~01".into(),
        };
        let result = routed("Does List page?", &route).unwrap();
        assert_eq!(
            result["questions"]["service/behavior~1"],
            json!([{"question": "Does List page?"}]),
            "{result}"
        );
        assert_eq!(
            result.pointer(&route.when),
            Some(&json!([{"question": "Does List page?"}]))
        );
    }
}
