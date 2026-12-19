//! Prints the management API's answer to a command: text for a person by default, or the API's
//! JSON with `--output json`.

use std::io::{self, Write};
use std::process::ExitCode;

use azure_double_provider::{Field, Kind, Operation, Output};
use serde_json::{Map, Value, json};

use super::client::{Answer, Failure, Portal};

/// Prints a successful answer on standard output and returns status 0, or prints the error on
/// standard error and returns status 1.
pub(super) fn answer(
    operation: &Operation,
    portal: &Portal,
    sent: Result<Answer, Failure>,
    json: bool,
) -> io::Result<ExitCode> {
    let answer = match sent {
        Ok(answer) => answer,
        Err(failure) => {
            let (code, message) = match failure {
                Failure::Unreachable(error) => (
                    "Unreachable",
                    format!(
                        "Azure Double isn't answering at {} ({error}). Start it with 'azure-double start', or pass --portal with the portal address it prints.",
                        portal.url
                    ),
                ),
                Failure::NoAnswer(error) => (
                    "NoAnswer",
                    format!(
                        "Something at {} accepted the connection but didn't answer as Azure Double does ({error}). Pass --portal with the portal address 'azure-double start' prints.",
                        portal.url
                    ),
                ),
            };
            return error(code, &message, json);
        }
    };
    if !(200..300).contains(&answer.status) {
        return refused(portal, &answer, json);
    }
    if answer.body.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let mut text = if json {
        answer.body.clone()
    } else {
        let value = serde_json::from_slice::<Value>(&answer.body).ok();
        match (operation.output, value) {
            (Output::Item(fields), Some(Value::Object(item))) => item_text(fields, &item),
            (Output::List(fields), Some(Value::Array(items))) => list_text(fields, &items),
            _ => answer.body.clone(),
        }
    };
    if !text.ends_with(b"\n") {
        text.push(b'\n');
    }
    io::stdout().lock().write_all(&text)?;
    Ok(ExitCode::SUCCESS)
}

/// Prints the error Azure Double answered with.
fn refused(portal: &Portal, answer: &Answer, json: bool) -> io::Result<ExitCode> {
    let body = serde_json::from_slice::<Value>(&answer.body).ok();
    let reported = body.as_ref().and_then(|body| {
        let error = body.get("error")?;
        Some((
            error.get("code")?.as_str()?,
            error.get("message")?.as_str()?,
        ))
    });
    let Some((code, message)) = reported else {
        let message = format!(
            "{} answered with status {} and no management error. Pass --portal with the portal address 'azure-double start' prints.",
            portal.url, answer.status
        );
        return error("UnexpectedAnswer", &message, json);
    };
    if json {
        let mut text = answer.body.clone();
        text.push(b'\n');
        io::stderr().lock().write_all(&text)?;
        return Ok(ExitCode::FAILURE);
    }
    error(code, message, false)
}

/// Prints an error as `Code: message`, or as the API's JSON error with `--output json`.
fn error(code: &str, message: &str, json: bool) -> io::Result<ExitCode> {
    let text = if json {
        format!(
            "{}\n",
            json!({ "error": { "code": code, "message": message } })
        )
    } else {
        format!("{code}: {}\n", printable(message))
    };
    io::stderr().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::FAILURE)
}

/// One line for each of an item's fields, in the order the operation declares them, and then its
/// `etag`. Then each JSON document field, under its name, as indented JSON.
fn item_text(fields: &[Field], item: &Map<String, Value>) -> Vec<u8> {
    let rows: Vec<(&str, String)> = columns(fields)
        .filter_map(|name| Some((name, cell(item.get(name)?))))
        .collect();
    let width = rows
        .iter()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or_default();
    let mut text = String::new();
    for (name, value) in rows {
        text.push_str(format!("{name:<width$}  {value}").trim_end());
        text.push('\n');
    }
    for field in fields.iter().filter(|field| is_document(field)) {
        let Some(value) = item.get(field.name) else {
            continue;
        };
        text.push('\n');
        text.push_str(&document_text(field.name, value));
    }
    text.into_bytes()
}

/// A JSON document field as text for a person: its name, then the document as indented JSON, two
/// spaces in.
pub(in crate::cli) fn document_text(name: &str, value: &Value) -> String {
    let mut text = format!("{name}:\n");
    for line in format!("{value:#}").lines() {
        text.push_str("  ");
        text.push_str(&printable(line));
        text.push('\n');
    }
    text
}

/// A table with a column for each of the operation's declared fields, except JSON documents, and
/// the `etag`, and a row for each item.
fn list_text(fields: &[Field], items: &[Value]) -> Vec<u8> {
    if items.is_empty() {
        return b"No results.\n".to_vec();
    }
    let names: Vec<&str> = columns(fields)
        .filter(|name| items.iter().any(|item| item.get(name).is_some()))
        .collect();
    let mut rows = vec![
        names
            .iter()
            .map(|name| heading(name))
            .collect::<Vec<String>>(),
    ];
    for item in items {
        rows.push(
            names
                .iter()
                .map(|name| item.get(name).map(cell).unwrap_or_default())
                .collect(),
        );
    }
    let widths: Vec<usize> = (0..names.len())
        .map(|column| {
            rows.iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or_default()
        })
        .collect();
    let mut text = String::new();
    for row in rows {
        let line: Vec<String> = row
            .iter()
            .zip(&widths)
            .map(|(value, width)| format!("{value:<width$}"))
            .collect();
        text.push_str(line.join("  ").trim_end());
        text.push('\n');
    }
    text.into_bytes()
}

/// The names of the fields to print on one line each: the declared fields, except JSON documents
/// and lists, then `etag`.
fn columns(fields: &[Field]) -> impl Iterator<Item = &str> {
    fields
        .iter()
        .filter(|field| !is_document(field))
        .map(|field| field.name)
        .chain(std::iter::once("etag"))
}

/// Whether a field holds a JSON document or list, which prints as indented JSON instead of on
/// one line.
fn is_document(field: &Field) -> bool {
    matches!(field.kind, Kind::Document | Kind::List)
}

/// A column heading: the field's name in capitals, with a hyphen between words, such as
/// `DISPLAY-NAME`.
fn heading(name: &str) -> String {
    let mut text = String::new();
    for character in name.chars() {
        if character.is_ascii_uppercase() {
            text.push('-');
        }
        text.push(character.to_ascii_uppercase());
    }
    text
}

/// A value as text: a string as it is, and any other value as JSON.
fn cell(value: &Value) -> String {
    match value {
        Value::String(text) => printable(text),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Text that is safe to print to a terminal: control characters, such as a newline or the escape
/// that starts a terminal command, are shown escaped instead of acting.
pub(in crate::cli) fn printable(text: &str) -> String {
    let mut shown = String::new();
    for character in text.chars() {
        if character.is_control() {
            shown.extend(character.escape_default());
        } else {
            shown.push(character);
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Field, Kind};
    use serde_json::json;

    use super::{item_text, list_text, printable};

    const FIELDS: [Field; 2] = [
        Field {
            name: "name",
            kind: Kind::Text,
            required: true,
            summary: "The name.",
        },
        Field {
            name: "displayName",
            kind: Kind::Text,
            required: false,
            summary: "The display name.",
        },
    ];

    #[test]
    fn items_print_in_declared_order_with_their_etag_last() {
        let item = json!({ "etag": "\"3\"", "displayName": "Alpha", "name": "alpha" });
        let text = item_text(&FIELDS, item.as_object().expect("an object"));
        assert_eq!(
            String::from_utf8(text).expect("UTF-8"),
            "name         alpha\ndisplayName  Alpha\netag         \"3\"\n"
        );
    }

    #[test]
    fn lists_print_as_aligned_tables() {
        let items = [
            json!({ "name": "alpha", "displayName": "", "etag": "\"1\"" }),
            json!({ "name": "b", "displayName": "Bee" }),
        ];
        let text = String::from_utf8(list_text(&FIELDS, &items)).expect("UTF-8");
        assert_eq!(
            text,
            "NAME   DISPLAY-NAME  ETAG\nalpha                \"1\"\nb      Bee\n"
        );
        assert_eq!(list_text(&FIELDS, &[]), b"No results.\n");
    }

    const WITH_DOCUMENT: [Field; 2] = [
        FIELDS[0],
        Field {
            name: "resource",
            kind: Kind::Document,
            required: true,
            summary: "The resource.",
        },
    ];

    #[test]
    fn documents_print_as_indented_json_after_the_other_fields() {
        let item = json!({
            "resource": { "a": 1, "b": "x\u{1b}y\u{7f}" },
            "etag": "\"2\"",
            "name": "alpha",
        });
        let text = item_text(&WITH_DOCUMENT, item.as_object().expect("an object"));
        assert_eq!(
            String::from_utf8(text).expect("UTF-8"),
            "name  alpha\netag  \"2\"\n\nresource:\n  {\n    \"a\": 1,\n    \"b\": \"x\\u001by\\u{7f}\"\n  }\n"
        );
    }

    #[test]
    fn tables_leave_documents_out() {
        let items = [json!({ "name": "alpha", "resource": { "a": 1 }, "etag": "\"1\"" })];
        let text = String::from_utf8(list_text(&WITH_DOCUMENT, &items)).expect("UTF-8");
        assert_eq!(text, "NAME   ETAG\nalpha  \"1\"\n");
    }

    const WITH_LIST: [Field; 2] = [
        FIELDS[0],
        Field {
            name: "to",
            kind: Kind::List,
            required: true,
            summary: "The recipients.",
        },
    ];

    #[test]
    fn a_list_prints_as_indented_json_after_the_other_fields() {
        let item = json!({ "to": ["a@contoso.example", "b@contoso.example"], "name": "alpha" });
        let text = item_text(&WITH_LIST, item.as_object().expect("an object"));
        assert_eq!(
            String::from_utf8(text).expect("UTF-8"),
            "name  alpha\n\nto:\n  [\n    \"a@contoso.example\",\n    \"b@contoso.example\"\n  ]\n"
        );
    }

    #[test]
    fn tables_leave_lists_out() {
        let items = [json!({ "name": "alpha", "to": ["a@contoso.example"] })];
        let text = String::from_utf8(list_text(&WITH_LIST, &items)).expect("UTF-8");
        assert_eq!(text, "NAME\nalpha\n");
    }

    #[test]
    fn control_characters_are_shown_not_sent_to_the_terminal() {
        assert_eq!(printable("a\u{1b}[31mb\nc"), "a\\u{1b}[31mb\\nc");
        assert_eq!(printable("light red é"), "light red é");
    }
}
