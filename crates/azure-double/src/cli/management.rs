//! The commands that management declarations generate, and the built-in `management` group.
//!
//! Each declared operation becomes `azure-double <noun> <verb>`, with one option for each input
//! field. The command sends the operation's HTTP request to a running instance's portal listener
//! and prints the answer: text for a person by default, or the API's JSON with `--output json`.
//! Nothing here is written for one operation; the declaration is the whole command.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Write};
use std::process::ExitCode;

use azure_double_provider::{CommandGroup, Field, Kind, MANAGEMENT_PREFIX, Operation, usage_error};
use serde_json::{Map, Value, json};

use crate::management::{Catalog, Listeners, is_listener_input, usage};

pub(super) mod client;
mod show;

use client::{Portal, Request};
pub(super) use show::{document_text, printable};

/// The portal address a command calls without `--portal`: the address `azure-double start` uses
/// by default.
pub(super) const DEFAULT_PORTAL: &str = "http://127.0.0.1:7400/";

/// Runs the management command that `args` name, or shows help for the commands under the noun
/// they name. Returns `None` when they name neither, so the caller tries the providers' command
/// groups.
pub(super) fn dispatch(
    catalog: &Catalog,
    groups: &[CommandGroup],
    args: &[OsString],
) -> Option<io::Result<ExitCode>> {
    let words: Vec<&str> = args
        .iter()
        .map_while(|arg| arg.to_str().filter(|word| !word.starts_with('-')))
        .collect();
    for (operation, versioned) in catalog.operations() {
        if let Some(length) = noun_length(operation, &words)
            && words.get(length) == Some(&operation.verb)
        {
            return Some(run(
                operation,
                versioned,
                catalog.listeners(),
                &args[length + 1..],
            ));
        }
    }
    if let Some((operation, _)) = catalog
        .operations()
        .find(|(operation, _)| noun_length(operation, &words).is_some())
    {
        let length = noun_length(operation, &words)?;
        let help = format!("azure-double {} --help", operation.noun);
        if let Some(verb) = words.get(length) {
            return Some(usage_error("Unknown command", OsStr::new(verb), &help));
        }
        return Some(noun_help(catalog, operation.noun, &args[length..], &help));
    }
    let first = words.first()?;
    if groups.iter().any(|group| group.name == *first) {
        return None;
    }
    let prefix = words.join(" ");
    catalog
        .operations()
        .any(|(operation, _)| starts_with_words(operation.noun, &words))
        .then(|| {
            let help = format!("azure-double {prefix} --help");
            noun_help(catalog, &prefix, &args[words.len()..], &help)
        })
}

/// The number of words in the operation's noun, when `words` start with it.
fn noun_length(operation: &Operation, words: &[&str]) -> Option<usize> {
    let noun: Vec<&str> = operation.noun.split(' ').collect();
    words.starts_with(&noun).then_some(noun.len())
}

/// Reports whether the noun starts with `words`.
fn starts_with_words(noun: &str, words: &[&str]) -> bool {
    let noun: Vec<&str> = noun.split(' ').collect();
    noun.starts_with(words)
}

/// Shows the commands under a noun, or the start of one, such as `azure-double example item`.
fn noun_help(catalog: &Catalog, noun: &str, rest: &[OsString], help: &str) -> io::Result<ExitCode> {
    if let Some(extra) = rest.iter().find(|arg| *arg != "--help") {
        return usage_error("Unexpected argument", extra, help);
    }
    let words: Vec<&str> = noun.split(' ').collect();
    let commands: Vec<(String, &str)> = catalog
        .operations()
        .filter(|(operation, _)| starts_with_words(operation.noun, &words))
        .map(|(operation, _)| (operation.command(), operation.summary))
        .collect();
    let text = format!(
        "Usage: azure-double {noun} <command> [options]\n\nCommands:\n{}\nRun 'azure-double {noun} <command> --help' for a command's options.\n",
        aligned(&commands)
    );
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

/// The "Management commands:" section of `azure-double --help`, or nothing without operations.
pub(super) fn help_section(catalog: &Catalog) -> String {
    let commands: Vec<(String, &str)> = catalog
        .operations()
        .map(|(operation, _)| {
            (
                format!("{} {}", operation.noun, operation.verb),
                operation.summary,
            )
        })
        .collect();
    if commands.is_empty() {
        return String::new();
    }
    format!(
        "\nManagement commands:\n{}  These read or change a running Azure Double.\n  Run 'azure-double <command> --help' for a command's options.\n",
        aligned(&commands)
    )
}

/// Indented lines of names and summaries, with the summaries aligned.
fn aligned(entries: &[(String, &str)]) -> String {
    let width = entries
        .iter()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or_default();
    entries
        .iter()
        .map(|(name, summary)| format!("  {name:<width$}  {summary}\n"))
        .collect::<Vec<String>>()
        .concat()
}

/// What a command line asks an operation's command to do.
enum Parsed {
    Help,
    Call(Invocation),
    /// A usage error, already reported.
    Refused(ExitCode),
}

/// One run of an operation's command.
struct Invocation {
    /// The input fields given, with their values as typed.
    values: Vec<(Field, String)>,
    if_match: Option<String>,
    portal: Portal,
    json: bool,
}

/// Runs one operation's command with the arguments after its verb.
fn run(
    operation: &Operation,
    versioned: bool,
    listeners: &Listeners,
    args: &[OsString],
) -> io::Result<ExitCode> {
    let help = format!("{} --help", operation.command());
    let invocation = match parse(operation, versioned, args, &help)? {
        Parsed::Help => {
            io::stdout()
                .lock()
                .write_all(command_help(operation, versioned, listeners).as_bytes())?;
            return Ok(ExitCode::SUCCESS);
        }
        Parsed::Refused(code) => return Ok(code),
        Parsed::Call(invocation) => invocation,
    };
    let mut path = String::from(MANAGEMENT_PREFIX);
    for segment in operation.path.split('/').skip(1) {
        path.push('/');
        match segment
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
        {
            Some(name) => {
                let value = invocation
                    .values
                    .iter()
                    .find(|(field, _)| field.name == name)
                    .map(|(_, value)| value.as_str())
                    .filter(|value| !value.is_empty());
                let Some(value) = value else {
                    let option = OsString::from(format!("--{}", kebab(name)));
                    return usage_error("Missing a value for", &option, &help);
                };
                path.push_str(&encode(value));
            }
            None => path.push_str(segment),
        }
    }
    let query: Vec<String> = operation
        .input
        .iter()
        .filter(|field| operation.in_query(field.name))
        .filter_map(|field| {
            invocation
                .values
                .iter()
                .find(|(given, _)| given.name == field.name)
                .map(|(_, value)| format!("{}={}", encode(field.name), encode(value)))
        })
        .collect();
    if !query.is_empty() {
        path.push('?');
        path.push_str(&query.join("&"));
    }
    let body = operation.changes_state().then(|| {
        let fields: Map<String, Value> = invocation
            .values
            .iter()
            .filter(|(field, _)| !operation.in_path(field.name))
            .map(|(field, value)| (field.name.to_owned(), typed(field.kind, value)))
            .collect();
        Value::Object(fields).to_string()
    });
    let request = Request {
        method: operation.method.as_str(),
        path: &path,
        if_match: invocation.if_match.as_deref(),
        body: body.as_deref(),
    };
    show::answer(
        operation,
        &invocation.portal,
        client::send(&invocation.portal, &request),
        invocation.json,
    )
}

/// Reads the options after an operation's verb.
fn parse(
    operation: &Operation,
    versioned: bool,
    args: &[OsString],
    help: &str,
) -> io::Result<Parsed> {
    let mut values: Vec<(Field, String)> = Vec::new();
    let mut if_match = None;
    let mut portal = None;
    let mut json = false;
    let mut seen: Vec<&OsString> = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--help" {
            return Ok(Parsed::Help);
        }
        let field = operation.input.iter().find(|field| *arg == *field.option());
        let known = field.is_some()
            || arg == "--portal"
            || arg == "--output"
            || (arg == "--if-match" && operation.takes_if_match(versioned));
        if !known {
            return refuse("Unexpected argument", arg, help);
        }
        let repeats = field.is_some_and(|field| field.kind.repeats());
        if seen.contains(&arg) && !repeats {
            return refuse("Repeated option", arg, help);
        }
        seen.push(arg);
        let Some(value) = args.next() else {
            return refuse("Missing a value for", arg, help);
        };
        let Some(value) = value.to_str() else {
            return refuse("The value isn't UTF-8 text for", arg, help);
        };
        if let Some(field) = field {
            match field.kind {
                Kind::Document => match document(value) {
                    Ok(text) => values.push((*field, text)),
                    Err(problem) => {
                        let problem = format!("{} {problem}, not", field.option());
                        return refuse(&problem, OsStr::new(value), help);
                    }
                },
                Kind::Pairs => {
                    if let Err(problem) = add_pair(&mut values, field, value) {
                        let problem = format!("{} {problem}", field.option());
                        return refuse(&problem, OsStr::new(value), help);
                    }
                }
                Kind::Text | Kind::Integer | Kind::Boolean | Kind::List => {
                    values.push((*field, value.to_owned()));
                }
            }
        } else if arg == "--if-match" {
            if_match = Some(version(value));
        } else if arg == "--portal" {
            let Some(parsed) = Portal::parse(value) else {
                return refuse(
                    "--portal must be a loopback http:// address, such as http://127.0.0.1:7400/, not",
                    OsStr::new(value),
                    help,
                );
            };
            portal = Some(parsed);
        } else if value == "json" {
            json = true;
        } else {
            return refuse("Unsupported output format", OsStr::new(value), help);
        }
    }
    let portal = portal.or_else(|| Portal::parse(DEFAULT_PORTAL));
    let portal = portal.expect("the default portal address is a loopback address");
    Ok(Parsed::Call(Invocation {
        values,
        if_match,
        portal,
        json,
    }))
}

/// Reports a usage error and stops the command.
fn refuse(problem: &str, argument: &OsStr, help: &str) -> io::Result<Parsed> {
    usage_error(problem, argument, help).map(Parsed::Refused)
}

/// The `If-Match` value for `--if-match`: a bare version, as `list` and `show` print it without
/// quotes, becomes the quoted entity tag `"2"`. Anything else goes as typed, for the server to
/// accept or explain.
fn version(value: &str) -> String {
    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        format!("\"{value}\"")
    } else {
        value.to_owned()
    }
}

/// Reads a document field's JSON from the value itself when it starts with `{`, from standard
/// input for `-`, and otherwise from the file the value names. Returns the text without a leading
/// byte order mark, which some Windows editors and shells write, or what is wrong with it.
fn document(value: &str) -> Result<String, String> {
    let inline = value.trim_start();
    if inline.starts_with('{') {
        return match serde_json::from_str::<Value>(inline) {
            Ok(_) => Ok(inline.to_owned()),
            Err(error) => Err(format!("needs valid JSON ({error})")),
        };
    }
    let read = if value == "-" {
        let mut text = String::new();
        io::stdin().lock().read_to_string(&mut text).map(|_| text)
    } else {
        fs::read_to_string(value)
    };
    let text = read.map_err(|error| format!("needs a readable JSON file ({error})"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match serde_json::from_str::<Value>(text) {
        Ok(_) => Ok(text.to_owned()),
        Err(error) => Err(format!("needs a JSON file ({error})")),
    }
}

/// Adds one `name=value` pair to a pairs field's JSON object, which the field's first pair starts.
/// Returns what is wrong with the pair, worded to follow the option's name.
fn add_pair(values: &mut Vec<(Field, String)>, field: &Field, pair: &str) -> Result<(), String> {
    let Some((name, value)) = pair.split_once('=').filter(|(name, _)| !name.is_empty()) else {
        return Err("needs name=value, not".to_owned());
    };
    let index = values
        .iter()
        .position(|(given, _)| given.name == field.name);
    let mut pairs: Map<String, Value> = index
        .and_then(|index| serde_json::from_str(&values[index].1).ok())
        .unwrap_or_default();
    if pairs.contains_key(name) {
        return Err(format!("names {name} twice, in"));
    }
    pairs.insert(name.to_owned(), Value::from(value));
    let text = Value::Object(pairs).to_string();
    match index {
        Some(index) => values[index].1 = text,
        None => values.push((*field, text)),
    }
    Ok(())
}

/// The JSON value for a field's option: a number or a boolean when the text is one and the field
/// takes one, a document's or pairs field's JSON, and otherwise the text, for the server to
/// accept or explain.
fn typed(kind: Kind, value: &str) -> Value {
    match kind {
        Kind::Document | Kind::Pairs | Kind::List => {
            serde_json::from_str(value).unwrap_or_else(|_| json!(value))
        }
        Kind::Integer => value
            .parse::<i64>()
            .map_or_else(|_| json!(value), Value::from),
        Kind::Boolean => value
            .parse::<bool>()
            .map_or_else(|_| json!(value), Value::from),
        Kind::Text => json!(value),
    }
}

/// Percent-encodes a path segment the way a browser's `encodeURIComponent` does, so the command
/// and the portal send the same request.
fn encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.extend([
                '%',
                char::from(HEX[usize::from(byte >> 4)]),
                char::from(HEX[usize::from(byte & 0x0F)]),
            ]);
        }
    }
    encoded
}

/// A camel-case field name in kebab case, such as `display-name`.
fn kebab(name: &str) -> String {
    let mut text = String::new();
    for character in name.chars() {
        if character.is_ascii_uppercase() {
            text.push('-');
        }
        text.push(character.to_ascii_lowercase());
    }
    text
}

/// The help for one operation's command.
fn command_help(operation: &Operation, versioned: bool, listeners: &Listeners) -> String {
    let mut usage_line = vec![format!("Usage: {}", operation.command())];
    let mut options: Vec<(String, String)> = Vec::new();
    for field in operation.input {
        let option = usage(field);
        let (shown, prefix) = if field.required {
            (option.clone(), "Required. ")
        } else {
            (format!("[{option}]"), "")
        };
        let suffix = match field.kind {
            Kind::Document => {
                " Give a JSON file, inline JSON that starts with {, or - for standard input."
            }
            Kind::Pairs => " Give each as name=value, and repeat the option for more than one.",
            Kind::Text | Kind::Integer | Kind::Boolean | Kind::List => "",
        };
        usage_line.push(shown);
        let mut description = format!("{prefix}{}{suffix}", field.summary);
        if is_listener_input(operation, field) {
            description.push_str(" Choose ");
            description.push_str(&listeners.names());
            description.push('.');
        }
        options.push((option, description));
    }
    if operation.takes_if_match(versioned) {
        usage_line.push("[--if-match <etag>]".to_owned());
        options.push((
            "--if-match <etag>".to_owned(),
            "Change it only if it still has this etag, from your last read, such as 2.".to_owned(),
        ));
    }
    usage_line.push("[--portal <url>] [--output json]".to_owned());
    options.extend([
        (
            "--portal <url>".to_owned(),
            format!("The running Azure Double's portal address. Default: {DEFAULT_PORTAL}"),
        ),
        (
            "--output json".to_owned(),
            "Print the API's JSON response instead of text.".to_owned(),
        ),
        ("--help".to_owned(), "Show this help.".to_owned()),
    ]);
    let entries: Vec<(String, &str)> = options
        .iter()
        .map(|(option, summary)| (option.clone(), summary.as_str()))
        .collect();
    format!(
        "{}\n\n{}\n\nSends {} {MANAGEMENT_PREFIX}{} to the running Azure Double{}.\n\nOptions:\n{}\nExit status: 0 when it succeeds, 1 when Azure Double refuses the request or isn't answering,\nand 2 when the command line is wrong.\n",
        usage_line.join(" "),
        operation.summary,
        operation.method,
        operation.path,
        if operation.changes_state() {
            ", which changes its state"
        } else {
            ", which only reads"
        },
        aligned(&entries)
    )
}

/// The built-in `management` group: `azure-double management reference`.
pub(super) fn group(catalog: &Catalog, args: &[OsString]) -> io::Result<ExitCode> {
    const HELP: &str = "azure-double management --help";
    let mut args = args.iter();
    let Some(command) = args.next() else {
        return show_group_help();
    };
    if command == "--help" {
        return show_group_help();
    }
    if command != "reference" {
        return usage_error("Unknown management command or option", command, HELP);
    }
    let mut json = false;
    while let Some(arg) = args.next() {
        if arg == "--help" {
            return show_group_help();
        }
        if arg != "--output" || json {
            return usage_error("Unexpected argument", arg, HELP);
        }
        match args.next() {
            Some(value) if value == "json" => json = true,
            Some(value) => return usage_error("Unsupported output format", value, HELP),
            None => return usage_error("Missing a value for", arg, HELP),
        }
    }
    let text = if json {
        format!("{}\n", catalog.listing())
    } else {
        catalog.reference()
    };
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn show_group_help() -> io::Result<ExitCode> {
    io::stdout().lock().write_all(
        b"Usage: azure-double management reference [--output json]

Commands:
  reference  Print the management reference: every management operation this build declares,
             with its HTTP request, its command, and its fields, in Markdown.

Options:
  --output json  Print the listing that GET /api/management returns instead.
  --help         Show this help.
",
    )?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Kind, encode, kebab, typed, version};

    #[test]
    fn path_segments_are_encoded_as_a_browser_encodes_them() {
        assert_eq!(encode("alpha"), "alpha");
        assert_eq!(encode("bad name!"), "bad%20name!");
        assert_eq!(encode("a/b?c#d%e"), "a%2Fb%3Fc%23d%25e");
        assert_eq!(encode("~*'()_.-"), "~*'()_.-");
        assert_eq!(encode("é"), "%C3%A9");
    }

    #[test]
    fn options_become_typed_values_and_versions() {
        assert_eq!(typed(Kind::Integer, "42"), json!(42));
        assert_eq!(typed(Kind::Integer, "forty"), json!("forty"));
        assert_eq!(typed(Kind::Boolean, "true"), json!(true));
        assert_eq!(typed(Kind::Boolean, "yes"), json!("yes"));
        assert_eq!(typed(Kind::Text, "42"), json!("42"));
        assert_eq!(typed(Kind::Document, r#"{"a":1}"#), json!({ "a": 1 }));
        assert_eq!(version("2"), "\"2\"");
        assert_eq!(version("\"2\""), "\"2\"");
        assert_eq!(version("abc"), "abc");
        assert_eq!(version(""), "");
        assert_eq!(kebab("displayName"), "display-name");
    }
}
