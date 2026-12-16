//! Reads the query string of a management `GET`. A `GET` sends no body, so each input field the
//! path doesn't capture arrives as `name=value` in the query, percent-encoded the way JavaScript's
//! `encodeURIComponent` encodes it.

use azure_double_provider::{Kind, ManagementError, Operation};
use serde_json::{Map, Value};

use super::manage::expected;
use crate::management::usage;

/// Adds the query's fields to `input`, typed by their declaration. A name the operation doesn't
/// declare, a name given twice, and a value of the wrong type are refused.
pub(super) fn add_query(
    operation: &Operation,
    query: Option<&str>,
    input: &mut Map<String, Value>,
) -> Result<(), ManagementError> {
    for pair in query.unwrap_or_default().split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_name, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = decode(raw_name).ok_or_else(|| not_encoded(raw_name))?;
        let value = decode(raw_value).ok_or_else(|| not_encoded(raw_value))?;
        let Some(field) = operation
            .input
            .iter()
            .find(|field| field.name == name && operation.in_query(field.name))
        else {
            return Err(ManagementError::invalid_input(format!(
                "'{}' takes no query parameter '{name}'. It takes {}.",
                operation.command(),
                parameters(operation)
            )));
        };
        if input.contains_key(field.name) {
            return Err(ManagementError::invalid_input(format!(
                "The query parameter '{name}' appears twice. Give it once."
            )));
        }
        let typed = match field.kind {
            Kind::Integer => value.parse::<i64>().ok().map(Value::from),
            Kind::Boolean => match value.as_str() {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ => None,
            },
            Kind::Text | Kind::Document | Kind::Pairs | Kind::List => {
                Some(Value::String(value.clone()))
            }
        };
        let Some(typed) = typed else {
            return Err(ManagementError::invalid_input(format!(
                "The query parameter '{name}' must be {}, not '{value}'. On the command line, pass {}.",
                expected(field.kind),
                usage(field)
            )));
        };
        input.insert(field.name.to_owned(), typed);
    }
    Ok(())
}

/// The query parameters an operation takes, for an error message, such as `'host' or 'limit'`, or
/// `none` when it takes none.
fn parameters(operation: &Operation) -> String {
    let names: Vec<String> = operation
        .input
        .iter()
        .filter(|field| operation.in_query(field.name))
        .map(|field| format!("'{}'", field.name))
        .collect();
    match names.as_slice() {
        [] => "none".to_owned(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
    }
}

fn not_encoded(text: &str) -> ManagementError {
    ManagementError::invalid_input(format!(
        "The query text '{text}' isn't valid percent-encoded UTF-8. Encode each name and value the way JavaScript's encodeURIComponent does."
    ))
}

/// Decodes one percent-encoded query name or value, where `+` also stands for a space, or returns
/// `None` if it isn't valid UTF-8 once decoded.
fn decode(text: &str) -> Option<String> {
    super::manage::decode(&text.replace('+', "%20"))
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Field, Output};
    use hyper::Method;

    use super::*;

    const HOST: Field = Field {
        name: "host",
        kind: Kind::Text,
        required: false,
        summary: "The host.",
    };

    const LIMIT: Field = Field {
        name: "limit",
        kind: Kind::Integer,
        required: false,
        summary: "The limit.",
    };

    const ALL: Field = Field {
        name: "all",
        kind: Kind::Boolean,
        required: false,
        summary: "Whether to show all.",
    };

    fn list() -> Operation {
        Operation {
            id: "thing-list",
            summary: "List things.",
            noun: "sample thing",
            verb: "list",
            method: Method::GET,
            path: "/sample/things",
            input: &[HOST, LIMIT, ALL],
            output: Output::List(&[HOST]),
        }
    }

    fn read(query: Option<&str>) -> Result<Map<String, Value>, String> {
        let mut input = Map::new();
        add_query(&list(), query, &mut input)
            .map(|()| input)
            .map_err(|error| error.message)
    }

    #[test]
    fn fields_are_decoded_and_typed() {
        let input = read(Some("host=a%20b+c&limit=-3&all=true&")).expect("valid");
        assert_eq!(input["host"], "a b c");
        assert_eq!(input["limit"], -3);
        assert_eq!(input["all"], true);
        assert!(read(None).expect("valid").is_empty());
        assert!(read(Some("")).expect("valid").is_empty());
        assert_eq!(read(Some("host")).expect("valid")["host"], "");
    }

    #[test]
    fn unknown_repeated_and_mistyped_parameters_are_refused() {
        let unknown = read(Some("color=blue")).expect_err("refused");
        assert!(unknown.contains("'color'"), "{unknown}");
        assert!(unknown.contains("'host', 'limit', or 'all'"), "{unknown}");
        let twice = read(Some("host=a&host=b")).expect_err("refused");
        assert!(twice.contains("twice"), "{twice}");
        let integer = read(Some("limit=ten")).expect_err("refused");
        assert!(integer.contains("--limit <integer>"), "{integer}");
        let boolean = read(Some("all=yes")).expect_err("refused");
        assert!(boolean.contains("--all <true|false>"), "{boolean}");
        let encoding = read(Some("host=%ZZ")).expect_err("refused");
        assert!(encoding.contains("percent-encoded"), "{encoding}");
    }
}
