//! Every provider's management operations, read and checked once, when the command line starts.
//!
//! The server answers each operation under [`MANAGEMENT_PREFIX`] on the portal listener, the
//! command line turns each into an `azure-double <noun> <verb>` command, and the portal builds a
//! form for each from the listing at `GET /api/management`. A declaration that any of the three
//! couldn't serve unambiguously stops Azure Double before it starts, with a message that names the
//! operation and the problem.

use std::sync::Arc;

use azure_double_provider::http::Method;
use azure_double_provider::registry::{Endpoint, Handle, Protocol, Roster};
use azure_double_provider::{Field, Host, Kind, MANAGEMENT_PREFIX, Operation, Output, Provider};
use serde_json::{Value, json};

use crate::router::{Match, Router, templates_overlap};

/// The first command words that belong to the command line itself. A management noun can't start
/// with one, so a provider can't take over a built-in command.
const BUILT_IN_WORDS: [&str; 4] = ["start", "directory", "portal", "management"];

/// The options every management command has. No input field can take one of their names.
const RESERVED_OPTIONS: [&str; 4] = ["--if-match", "--portal", "--output", "--help"];

/// The methods a management operation can use.
const METHODS: [Method; 5] = [
    Method::GET,
    Method::PUT,
    Method::POST,
    Method::PATCH,
    Method::DELETE,
];

/// One declared operation and the provider that runs it.
pub(crate) struct Entry {
    pub(crate) operation: Operation,
    pub(crate) provider: Arc<dyn Provider>,
    /// Whether the operation keeps versions: `false` when the provider names its id in
    /// [`Provider::unversioned_operations`].
    pub(crate) versioned: bool,
}

/// Every provider's management operations, in the order the providers are listed and then the
/// order each declares them.
pub(crate) struct Catalog {
    entries: Vec<Entry>,
    /// Which services run, so a request for one that doesn't can say so.
    roster: Roster,
    listeners: Listeners,
}

/// What a management request's method and path select.
pub(crate) enum Lookup<'a> {
    /// An operation answers the request. `captured` holds its path fields, still
    /// percent-encoded.
    Operation {
        entry: &'a Entry,
        captured: Vec<(&'static str, &'a str)>,
    },
    /// Operations answer this path, but only for these other methods.
    OtherMethods(Vec<&'a Method>),
    /// No operation answers this path.
    Nothing,
}

impl Catalog {
    /// Reads each provider's operations and checks them.
    ///
    /// # Errors
    ///
    /// Returns a message that names the first operation the server, the command line, or the
    /// portal couldn't serve unambiguously, and why.
    pub(crate) fn new(providers: &[Arc<dyn Provider>]) -> Result<Self, String> {
        let mut entries: Vec<Entry> = Vec::new();
        for provider in providers {
            let start = entries.len();
            let unversioned = provider.unversioned_operations();
            for operation in provider.management() {
                check(&operation).map_err(|problem| refusal(&operation, &problem))?;
                for (index, earlier) in entries.iter().enumerate() {
                    let same_provider = index >= start;
                    if let Some(problem) = conflict(&earlier.operation, &operation, same_provider) {
                        return Err(refusal(&operation, &problem));
                    }
                }
                let versioned = !unversioned.contains(&operation.id);
                entries.push(Entry {
                    operation,
                    provider: Arc::clone(provider),
                    versioned,
                });
            }
            for id in unversioned {
                if !entries[start..]
                    .iter()
                    .any(|entry| entry.operation.id == *id)
                {
                    return Err(format!(
                        "Azure Double can't serve this provider's management operations: its unversioned_operations names '{id}', which isn't one of the operations it declares."
                    ));
                }
            }
            for route in provider.routes() {
                if route.host == Host::Portal && overlaps_prefix(route.path) {
                    return Err(format!(
                        "Azure Double can't serve the portal route '{} {}': paths under {MANAGEMENT_PREFIX} belong to the management API. Move the route to another path.",
                        route.method, route.path
                    ));
                }
            }
        }
        Ok(Self {
            entries,
            roster: Roster::default(),
            listeners: Listeners::default(),
        })
    }

    /// The same catalog, with the roster of the services that run.
    pub(crate) fn with_roster(self, roster: Roster) -> Self {
        Self { roster, ..self }
    }

    /// The same catalog, with the listeners the executable declares.
    pub(crate) fn with_listeners(self, listeners: Listeners) -> Self {
        Self { listeners, ..self }
    }

    /// The listeners an operation's `host` input can name.
    pub(crate) fn listeners(&self) -> &Listeners {
        &self.listeners
    }

    /// Which services run.
    pub(crate) fn roster(&self) -> &Roster {
        &self.roster
    }

    /// The operations, in order, with whether each keeps versions.
    pub(crate) fn operations(&self) -> impl Iterator<Item = (&Operation, bool)> {
        self.entries
            .iter()
            .map(|entry| (&entry.operation, entry.versioned))
    }

    /// The router for [`find`](Self::find). Only the server needs it, so a command doesn't build
    /// it.
    ///
    /// # Errors
    ///
    /// Returns a message that names an operation's path that the router can't match.
    pub(crate) fn router(&self) -> Result<Router, String> {
        let templates = self
            .operations()
            .map(|(operation, _)| (operation.method.clone(), operation.path));
        Router::new(templates, false).map_err(|problem| {
            format!("Azure Double can't serve the management operations: {problem}")
        })
    }

    /// Finds the operation for `method` and `path`, the part of the request path after
    /// [`MANAGEMENT_PREFIX`], with this catalog's [`router`](Self::router).
    pub(crate) fn find<'a>(
        &'a self,
        router: &Router,
        method: &Method,
        path: &'a str,
    ) -> Lookup<'a> {
        match router.find(method, path) {
            Match::Template { index, captured } => Lookup::Operation {
                entry: &self.entries[index],
                captured,
            },
            Match::OtherMethods(others) => Lookup::OtherMethods(
                others
                    .into_iter()
                    .map(|index| &self.entries[index].operation.method)
                    .collect(),
            ),
            Match::Nothing => Lookup::Nothing,
        }
    }

    /// The listing at `GET /api/management`: every operation, with its command, its HTTP request,
    /// and its input and output fields, in order.
    pub(crate) fn listing(&self) -> Value {
        let operations: Vec<Value> = self
            .operations()
            .map(|(operation, versioned)| describe(operation, versioned, &self.listeners))
            .collect();
        json!({ "operations": operations })
    }

    /// The management reference in Markdown: every operation, with its HTTP request, its command,
    /// and its fields. `azure-double management reference` prints it.
    pub(crate) fn reference(&self) -> String {
        let mut page = vec![REFERENCE_HEAD.to_owned()];
        if self.entries.is_empty() {
            page.push(
                "\nThis build of Azure Double declares no management operations. `docs/management.md`\nexplains how a provider declares them.\n"
                    .to_owned(),
            );
            return page.concat();
        }
        page.push(REFERENCE_INTRO.to_owned());
        page.push("\n| Command | Request | Changes state |\n| --- | --- | --- |\n".to_owned());
        for (operation, _) in self.operations() {
            page.push(format!(
                "| `{}` | `{}` | {} |\n",
                operation.command(),
                request(operation),
                yes_or_no(operation.changes_state())
            ));
        }
        page.extend(
            self.operations()
                .map(|(operation, versioned)| section(operation, versioned)),
        );
        page.concat()
    }
}

/// Opens the management reference.
const REFERENCE_HEAD: &str = "\
# Management reference

<!-- Generated by `azure-double management reference`. Don't edit it by hand. -->
";

/// Explains the operations the management reference lists.
const REFERENCE_INTRO: &str = "
Each operation below is one HTTP request to a running Azure Double's portal listener, at
`http://127.0.0.1:7400` unless `azure-double start` printed another address, and one command that
sends the same request. A request that reads sends its fields in the path and the query string. A
request that changes state sends them as a JSON body with `Content-Type: application/json`. To
change something that already exists, it sends the `etag` it last read in the `If-Match` header,
except an operation that says it keeps no versions: that one refuses the header. A
command takes each field as an option, prints text by default, and prints the API's JSON with
`--output json`. `docs/management.md` explains how to use them.
";
/// Describes one operation in the management reference.
fn section(operation: &Operation, versioned: bool) -> String {
    let mut section = vec![format!(
        "\n## `{}`\n\n{}\n\n- Request: `{}`\n- Changes state: {}\n",
        operation.command(),
        markdown(operation.summary),
        request(operation),
        yes_or_no(operation.changes_state())
    )];
    if operation.changes_state() && !operation.takes_if_match(versioned) {
        section.push(
            "- Version check: none. A request that sends `If-Match` gets `400 InvalidInput`.\n"
                .to_owned(),
        );
    }
    if operation.input.is_empty() {
        section.push("- Input: none\n".to_owned());
    } else {
        section.push(
            "\n| Option | Field | Sent in | Type | Required | Description |\n| --- | --- | --- | --- | --- | --- |\n"
                .to_owned(),
        );
        for field in operation.input {
            let place = place(operation, field);
            section.push(format!(
                "| `{}` | `{}` | {place} | {} | {} | {} |\n",
                markdown(&usage(field)),
                field.name,
                field.kind.name(),
                yes_or_no(field.required),
                markdown(field.summary)
            ));
        }
    }
    let (returns, fields) = match operation.output {
        Output::Item(fields) => (
            "one JSON object with these fields, and its `etag` if it has a version",
            fields,
        ),
        Output::List(fields) => (
            "a JSON array of objects with these fields, each with its `etag` if it has a version",
            fields,
        ),
        Output::Nothing => ("nothing (`204 No Content`)", &[][..]),
    };
    if fields.is_empty() {
        section.push(format!("\nReturns {returns}.\n"));
        return section.concat();
    }
    section.push(format!(
        "\nReturns {returns}:\n\n| Field | Type | Description |\n| --- | --- | --- |\n"
    ));
    for field in fields {
        section.push(format!(
            "| `{}` | {} | {} |\n",
            field.name,
            field.kind.name(),
            markdown(field.summary)
        ));
    }
    section.concat()
}
/// Where a request sends an input field: `path`, `query`, or `body`.
fn place(operation: &Operation, field: &Field) -> &'static str {
    if operation.in_path(field.name) {
        "path"
    } else if operation.in_query(field.name) {
        "query"
    } else {
        "body"
    }
}

/// An operation's HTTP request, such as `PUT /api/management/example/items/{name}`.
fn request(operation: &Operation) -> String {
    format!("{} {MANAGEMENT_PREFIX}{}", operation.method, operation.path)
}

fn yes_or_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

/// Keeps a provider's sentence from breaking a Markdown table row.
fn markdown(text: &str) -> String {
    text.replace('|', "\\|")
}

/// How a field's option is written in help and errors, such as `--value <text>`.
pub(crate) fn usage(field: &Field) -> String {
    let placeholder = match field.kind {
        Kind::Text => "<text>",
        Kind::Integer => "<integer>",
        Kind::Boolean => "<true|false>",
        Kind::Document => "<file>",
        Kind::Pairs => "<name=value>",
        Kind::List => "<array>",
    };
    format!("{} {placeholder}", field.option())
}

/// Whether this input uses the host's listener inventory. Other providers may use `host` for
/// unrelated inputs.
pub(crate) fn is_listener_input(operation: &Operation, field: &Field) -> bool {
    field.name == "host"
        && matches!(
            (operation.noun, operation.verb),
            ("fault", "set") | ("request", "list")
        )
}

/// The HTTP listeners the executable declares, whether or not each one runs. Fault rules and the
/// request log read HTTP requests, so a stream listener isn't among them.
#[derive(Debug, Clone)]
pub(crate) struct Listeners(Arc<[(Host, &'static str)]>);

/// The listeners an instance can start, for the operations that take a listener's name.
pub(crate) const LISTENERS: Handle<Listeners> = Handle::new("platform.listeners");

impl Default for Listeners {
    fn default() -> Self {
        Self(
            Host::ALL
                .iter()
                .map(|&host| (host, listener_label(host)))
                .collect(),
        )
    }
}

impl Listeners {
    /// The platform's listeners and the HTTP ones that `endpoints` declare.
    pub(crate) fn declared(endpoints: &[Endpoint]) -> Self {
        let http = endpoints
            .iter()
            .filter(|endpoint| endpoint.protocol == Protocol::Http);
        Self(
            Host::including(http.map(|endpoint| endpoint.host))
                .map(|host| {
                    let label = endpoints
                        .iter()
                        .find(|endpoint| endpoint.host == host && matches!(host, Host::Named(_)))
                        .map_or_else(|| listener_label(host), |endpoint| endpoint.label);
                    (host, label)
                })
                .collect(),
        )
    }

    /// The listener that `name` names, ignoring ASCII letter case.
    pub(crate) fn find(&self, name: &str) -> Option<Host> {
        self.0
            .iter()
            .map(|(host, _)| *host)
            .find(|host| host.name().eq_ignore_ascii_case(name))
    }

    /// The names as an option description or an error lists them.
    pub(crate) fn names(&self) -> String {
        let names: Vec<_> = self.0.iter().map(|(host, _)| host.name()).collect();
        match names.split_last() {
            Some((last, [])) => (*last).to_owned(),
            Some((last, rest)) => format!("{}, or {last}", rest.join(", ")),
            None => String::new(),
        }
    }

    /// The values and labels the management listing offers for a listener input.
    fn choices(&self) -> Value {
        self.0
            .iter()
            .map(|(host, label)| json!({ "value": host.name(), "label": label }))
            .collect()
    }
}

/// The label the portal displays for each listener name.
fn listener_label(host: Host) -> &'static str {
    match host {
        Host::Portal => "Azure Double portal",
        Host::ResourceManager => "Azure Resource Manager",
        Host::Authority => "Microsoft Entra sign-in",
        Host::Graph => "Microsoft Graph",
        Host::KeyVault => "Azure Key Vault",
        Host::DevOps => "Azure DevOps",
        Host::Blob => "Azure Blob Storage",
        Host::Queue => "Azure Queue Storage",
        Host::AppConfiguration => "Azure App Configuration",
        Host::ManagedIdentity => "Managed identity",
        _ => host.name(),
    }
}

/// Describes one operation for the listing.
fn describe(operation: &Operation, versioned: bool, listeners: &Listeners) -> Value {
    let input: Vec<Value> = operation
        .input
        .iter()
        .map(|field| {
            let mut input = json!({
                "name": field.name,
                "option": field.option(),
                "in": place(operation, field),
                "kind": field.kind.name(),
                "repeats": field.kind.repeats(),
                "required": field.required,
                "summary": field.summary,
            });
            if is_listener_input(operation, field) {
                input["choices"] = listeners.choices();
            }
            input
        })
        .collect();
    let (kind, fields) = match operation.output {
        Output::Item(fields) => ("item", fields),
        Output::List(fields) => ("list", fields),
        Output::Nothing => ("nothing", &[][..]),
    };
    let fields: Vec<Value> = fields
        .iter()
        .map(|field| json!({ "name": field.name, "kind": field.kind.name(), "summary": field.summary }))
        .collect();
    json!({
        "command": operation.command(),
        "noun": operation.noun,
        "verb": operation.verb,
        "summary": operation.summary,
        "method": operation.method.as_str(),
        "path": format!("{MANAGEMENT_PREFIX}{}", operation.path),
        "changesState": operation.changes_state(),
        "versioned": operation.takes_if_match(versioned),
        "input": input,
        "output": { "kind": kind, "fields": fields },
    })
}

/// The message that stops Azure Double for an operation it can't serve.
fn refusal(operation: &Operation, problem: &str) -> String {
    format!(
        "Azure Double can't serve the management operation '{}' ({} {}): {problem}",
        operation.id, operation.noun, operation.verb
    )
}

/// Checks one declaration on its own.
fn check(operation: &Operation) -> Result<(), String> {
    let words: Vec<&str> = operation.noun.split(' ').collect();
    if !words.iter().all(|word| is_word(word)) {
        return Err(format!(
            "its noun '{}' must be lowercase words of letters, digits, and hyphens, separated by single spaces, such as 'example item'.",
            operation.noun
        ));
    }
    if BUILT_IN_WORDS.contains(&words[0]) {
        return Err(format!(
            "its noun starts with '{}', which is a built-in command. Choose a noun that starts with the service's name.",
            words[0]
        ));
    }
    if !is_word(operation.verb) {
        return Err(format!(
            "its verb '{}' must be one lowercase word of letters, digits, and hyphens, such as 'list'.",
            operation.verb
        ));
    }
    if !METHODS.contains(&operation.method) {
        return Err(format!(
            "its method {} isn't one of GET, PUT, POST, PATCH, and DELETE.",
            operation.method
        ));
    }
    if operation.summary.is_empty() {
        return Err("its summary is empty. Say in one sentence what it does.".to_owned());
    }
    check_path(operation)?;
    check_fields(operation)
}

/// Checks the path template and the fields it captures.
fn check_path(operation: &Operation) -> Result<(), String> {
    let path = operation.path;
    if path
        .split('/')
        .any(|segment| segment.contains(['{', '}']) && capture_name(segment).is_none())
    {
        return Err(format!(
            "its path '{path}' has a capture inside a segment. A management operation's capture must be a whole segment, such as '/example/items/{{name}}'."
        ));
    }
    let well_formed = path.starts_with('/')
        && path[1..]
            .split('/')
            .all(|segment| capture_name(segment).map_or_else(|| is_word(segment), is_field_name));
    if !well_formed {
        return Err(format!(
            "its path '{path}' must start with '/' and have segments of lowercase letters, digits, and hyphens, or a field name in braces, such as '/example/items/{{name}}'."
        ));
    }
    let mut captured: Vec<&str> = Vec::new();
    for name in path[1..].split('/').filter_map(capture_name) {
        if captured.contains(&name) {
            return Err(format!("its path captures '{name}' twice."));
        }
        captured.push(name);
        let Some(field) = operation.input.iter().find(|field| field.name == name) else {
            return Err(format!(
                "its path captures '{name}', which isn't one of its input fields. Declare it."
            ));
        };
        if !field.required || field.kind != Kind::Text {
            return Err(format!(
                "its path field '{name}' must be a required text field, because every request names it."
            ));
        }
    }
    Ok(())
}

/// Checks the input and output fields.
fn check_fields(operation: &Operation) -> Result<(), String> {
    let output: &[Field] = match operation.output {
        Output::Item(fields) | Output::List(fields) => fields,
        Output::Nothing => &[],
    };
    for (index, field) in operation.input.iter().enumerate() {
        check_field(field, "input")?;
        if operation.input[..index]
            .iter()
            .any(|other| other.name == field.name)
        {
            return Err(format!(
                "it declares the input field '{}' twice.",
                field.name
            ));
        }
        if RESERVED_OPTIONS.contains(&field.option().as_str()) {
            return Err(format!(
                "its input field '{}' would take the option {}, which every management command already has. Rename the field.",
                field.name,
                field.option()
            ));
        }
        if field.kind == Kind::List {
            return Err(format!(
                "its input field '{}' is an array, which only an output field can be, because the command line and the Portal can't write one.",
                field.name
            ));
        }
        if operation.in_query(field.name) && matches!(field.kind, Kind::Document | Kind::Pairs) {
            return Err(format!(
                "it reads with GET, which sends no body, so its input field '{}' must be in its path or be text, an integer, or a Boolean in its query.",
                field.name
            ));
        }
    }
    for (index, field) in output.iter().enumerate() {
        check_field(field, "output")?;
        if output[..index].iter().any(|other| other.name == field.name) {
            return Err(format!(
                "it declares the output field '{}' twice.",
                field.name
            ));
        }
        if field.name == "etag" {
            return Err(
                "it declares the output field 'etag', which Azure Double adds to every item that has a version. Rename the field."
                    .to_owned(),
            );
        }
    }
    Ok(())
}

fn check_field(field: &Field, role: &str) -> Result<(), String> {
    if !is_field_name(field.name) {
        return Err(format!(
            "its {role} field '{}' must be named in camel case, such as 'displayName'.",
            field.name
        ));
    }
    if field.summary.is_empty() {
        return Err(format!(
            "its {role} field '{}' has an empty summary. Say in one sentence what it holds.",
            field.name
        ));
    }
    Ok(())
}

/// Finds a conflict between an operation declared earlier and a new one: the same command, the
/// same request, a command that is also the start of another, or, within one provider, the same
/// id.
fn conflict(earlier: &Operation, new: &Operation, same_provider: bool) -> Option<String> {
    if same_provider && earlier.id == new.id {
        return Some(format!(
            "the operation '{}' declared before it has the same id.",
            earlier.id
        ));
    }
    if earlier.noun == new.noun && earlier.verb == new.verb {
        return Some(format!(
            "the operation '{}' declared before it is also '{}'.",
            earlier.id,
            new.command()
        ));
    }
    if earlier.method == new.method && templates_overlap(earlier.path, new.path) {
        return Some(format!(
            "the operation '{}' declared before it also answers {} {MANAGEMENT_PREFIX}{}, so one request would match both.",
            earlier.id, earlier.method, earlier.path
        ));
    }
    let starts = |command: &Operation, noun: &Operation| {
        let command = format!("{} {} ", command.noun, command.verb);
        format!("{} ", noun.noun).starts_with(&command)
    };
    if starts(earlier, new) || starts(new, earlier) {
        return Some(format!(
            "its command and '{}' from the operation '{}' would be ambiguous, because one starts with the other.",
            earlier.command(),
            earlier.id
        ));
    }
    None
}

/// Reports whether a provider's portal route could match a path under [`MANAGEMENT_PREFIX`].
fn overlaps_prefix(template: &str) -> bool {
    let segments: Vec<&str> = template.split('/').collect();
    let prefix: Vec<&str> = MANAGEMENT_PREFIX.split('/').collect();
    segments.len() >= prefix.len()
        && segments
            .iter()
            .zip(&prefix)
            .all(|(segment, literal)| segment == literal || capture_name(segment).is_some())
}

fn capture_name(segment: &str) -> Option<&str> {
    segment.strip_prefix('{')?.strip_suffix('}')
}

/// A command or path word: a lowercase letter, then lowercase letters, digits, and hyphens.
fn is_word(word: &str) -> bool {
    let mut bytes = word.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A field name in camel case: a lowercase letter, then letters and digits.
fn is_field_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Call, Response, Route};

    use super::*;

    const NAME: Field = Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The name.",
    };

    const COLOR: Field = Field {
        name: "color",
        kind: Kind::Text,
        required: false,
        summary: "The color.",
    };

    /// A provider that declares the given operations and portal routes, and names `unversioned`
    /// as the ids of the operations among them that keep no version.
    struct Declares(Vec<Operation>, Vec<Route>, &'static [&'static str]);

    impl Provider for Declares {
        fn routes(&self) -> Vec<Route> {
            self.1.clone()
        }

        fn handle(&self, _: &Call<'_>) -> Response {
            Response::default()
        }

        fn management(&self) -> Vec<Operation> {
            self.0.clone()
        }

        fn unversioned_operations(&self) -> &'static [&'static str] {
            self.2
        }
    }

    fn set() -> Operation {
        Operation {
            id: "thing-set",
            summary: "Set a thing.",
            noun: "sample thing",
            verb: "set",
            method: Method::PUT,
            path: "/sample/things/{name}",
            input: &[NAME, COLOR],
            output: Output::Item(&[NAME, COLOR]),
        }
    }

    fn catalog(providers: Vec<Vec<Operation>>) -> Result<Catalog, String> {
        let providers: Vec<Arc<dyn Provider>> = providers
            .into_iter()
            .map(|operations| Arc::new(Declares(operations, Vec::new(), &[])) as Arc<dyn Provider>)
            .collect();
        Catalog::new(&providers)
    }

    /// Like [`catalog`], but for one provider that also names `unversioned` as the ids of the
    /// operations among them that keep no version.
    fn catalog_unversioned(
        operations: Vec<Operation>,
        unversioned: &'static [&'static str],
    ) -> Result<Catalog, String> {
        let provider: Arc<dyn Provider> = Arc::new(Declares(operations, Vec::new(), unversioned));
        Catalog::new(&[provider])
    }

    /// Checks that the catalog refuses `operation`, after `set()`, with a message that names it
    /// and contains `problem`.
    fn refuses(operation: Operation, problem: &str) {
        let id = operation.id;
        let Err(message) = catalog(vec![vec![set(), operation]]) else {
            panic!("the catalog accepts '{id}'");
        };
        assert!(message.contains(&format!("'{id}'")), "{message}");
        assert!(message.contains(problem), "{problem}: {message}");
    }

    #[test]
    fn a_valid_catalog_lists_every_operation() {
        let list = Operation {
            id: "thing-list",
            verb: "list",
            method: Method::GET,
            path: "/sample/things",
            input: &[COLOR],
            output: Output::List(&[NAME]),
            ..set()
        };
        let catalog =
            catalog_unversioned(vec![list, set()], &["thing-list"]).expect("the catalog is valid");
        let listing = catalog.listing();
        assert_eq!(
            listing["operations"][0]["command"],
            "azure-double sample thing list"
        );
        assert_eq!(
            listing["operations"][1]["path"],
            "/api/management/sample/things/{name}"
        );
        assert_eq!(listing["operations"][0]["input"][0]["in"], "query");
        assert_eq!(listing["operations"][1]["changesState"], true);
        assert_eq!(listing["operations"][1]["input"][0]["in"], "path");
        assert_eq!(listing["operations"][1]["input"][1]["in"], "body");
        assert_eq!(listing["operations"][1]["input"][1]["option"], "--color");
        assert_eq!(listing["operations"][1]["input"][1]["repeats"], false);
        let router = catalog.router().expect("the router takes every path");
        assert!(matches!(
            catalog.find(&router, &Method::PUT, "/sample/things/a"),
            Lookup::Operation { captured, .. } if captured == [("name", "a")]
        ));
        assert!(matches!(
            catalog.find(&router, &Method::DELETE, "/sample/things/a"),
            Lookup::OtherMethods(methods) if methods == [&Method::PUT]
        ));
        assert!(matches!(
            catalog.find(&router, &Method::GET, "/sample"),
            Lookup::Nothing
        ));
    }

    /// A list is a JSON array. A declaration may return one, and the listing and the reference
    /// call its type `array`.
    #[test]
    fn an_output_field_can_be_a_list_and_every_description_calls_it_an_array() {
        const TO: Field = Field {
            name: "to",
            kind: Kind::List,
            required: true,
            summary: "The recipients.",
        };
        let list = Operation {
            id: "thing-list",
            verb: "list",
            method: Method::GET,
            path: "/sample/things",
            input: &[COLOR],
            output: Output::List(&[NAME, TO]),
            ..set()
        };

        let catalog =
            catalog_unversioned(vec![list], &["thing-list"]).expect("an output list is valid");

        assert_eq!(
            catalog.listing()["operations"][0]["output"]["fields"][1],
            json!({ "name": "to", "kind": "array", "summary": "The recipients." })
        );
        let reference = catalog.reference();
        assert!(
            reference.contains("| `to` | array | The recipients. |"),
            "{reference}"
        );
    }

    /// The command line and the portal read an input as text, a number, a Boolean, or a JSON
    /// object, so the catalog refuses an input that is a list.
    #[test]
    fn an_input_field_cannot_be_a_list() {
        refuses(
            Operation {
                id: "a",
                verb: "a",
                path: "/a/{name}",
                input: &[
                    NAME,
                    Field {
                        kind: Kind::List,
                        ..COLOR
                    },
                ],
                ..set()
            },
            "array",
        );
    }

    /// A provider can name only its own operations as unversioned, so a misspelled `id`, or one
    /// that belongs to another provider, stops startup instead of leaving a check in place that
    /// the provider meant to remove.
    #[test]
    fn a_provider_cannot_name_an_operation_it_does_not_declare_as_unversioned() {
        let Err(message) = catalog_unversioned(vec![set()], &["thing-sett"]) else {
            panic!("the catalog accepts an unknown id");
        };
        assert!(message.contains("'thing-sett'"), "{message}");
        assert!(message.contains("isn't one of the operations"), "{message}");

        let owner: Arc<dyn Provider> = Arc::new(Declares(vec![set()], Vec::new(), &[]));
        let other: Arc<dyn Provider> = Arc::new(Declares(Vec::new(), Vec::new(), &["thing-set"]));
        let Err(message) = Catalog::new(&[owner, other]) else {
            panic!("the catalog accepts another provider's id");
        };
        assert!(message.contains("'thing-set'"), "{message}");
    }

    /// A read's request never carries `If-Match`, whatever the catalog looked up for it, so a
    /// read needs no declaration: the listing and the reference report whether an operation
    /// takes `If-Match` with `takes_if_match()`, which is always false for a read.
    #[test]
    fn a_read_never_offers_if_match_even_when_its_provider_keeps_its_version() {
        let read = Operation {
            id: "a",
            verb: "a",
            method: Method::GET,
            path: "/a/{name}",
            input: &[NAME],
            ..set()
        };
        assert!(!read.takes_if_match(true));
        let listing = catalog(vec![vec![set(), read]])
            .expect("a catalog that doesn't name a read as unversioned still accepts it")
            .listing();
        assert_eq!(listing["operations"][1]["versioned"], false);
    }

    /// The listing says, for each operation, whether it takes `If-Match`, so a client that
    /// writes commands from it offers `--if-match` only where the command has it.
    #[test]
    fn the_listing_says_which_operations_keep_versions() {
        let add = Operation {
            id: "thing-add",
            verb: "add",
            method: Method::POST,
            path: "/sample/things",
            input: &[NAME],
            ..set()
        };
        let show = Operation {
            id: "thing-show",
            verb: "show",
            method: Method::GET,
            path: "/sample/things/{name}",
            input: &[NAME],
            ..set()
        };
        let listing = catalog_unversioned(vec![set(), add, show], &["thing-add", "thing-show"])
            .expect("the catalog is valid")
            .listing();
        let versioned: Vec<(&str, &Value)> = listing["operations"]
            .as_array()
            .expect("an array")
            .iter()
            .map(|operation| {
                (
                    operation["verb"].as_str().expect("a verb"),
                    &operation["versioned"],
                )
            })
            .collect();
        assert_eq!(
            versioned,
            [
                ("set", &json!(true)),
                ("add", &json!(false)),
                ("show", &json!(false))
            ]
        );
    }

    /// The reference tells a reader which writes take no version check, and leaves a write that
    /// does take one as it was.
    #[test]
    fn the_reference_says_when_a_write_keeps_no_versions() {
        let add = Operation {
            id: "thing-add",
            verb: "add",
            method: Method::POST,
            path: "/sample/things",
            input: &[NAME],
            ..set()
        };
        let reference = catalog_unversioned(vec![set(), add], &["thing-add"])
            .expect("the catalog is valid")
            .reference();
        let (set_section, add_section) = reference
            .split_once("## `azure-double sample thing add`")
            .expect("the reference has both sections");
        let notice =
            "- Version check: none. A request that sends `If-Match` gets `400 InvalidInput`.\n";
        assert!(add_section.contains(notice), "{add_section}");
        assert!(!set_section.contains("Version check"), "{set_section}");
    }

    #[test]
    fn unclear_names_are_refused() {
        refuses(
            Operation {
                id: "a",
                noun: "Sample thing",
                ..set()
            },
            "noun",
        );
        refuses(
            Operation {
                id: "b",
                noun: "sample  thing",
                ..set()
            },
            "noun",
        );
        refuses(
            Operation {
                id: "c",
                noun: "portal thing",
                ..set()
            },
            "built-in command",
        );
        refuses(
            Operation {
                id: "d",
                verb: "set it",
                ..set()
            },
            "verb",
        );
        refuses(
            Operation {
                id: "e",
                verb: "show",
                summary: "",
                ..set()
            },
            "summary",
        );
    }

    #[test]
    fn paths_must_be_clear_and_capture_declared_text_fields() {
        refuses(
            Operation {
                id: "a",
                verb: "a",
                path: "sample/{name}",
                ..set()
            },
            "path",
        );
        refuses(
            Operation {
                id: "b",
                verb: "b",
                path: "/sample//{name}",
                ..set()
            },
            "path",
        );
        refuses(
            Operation {
                id: "c",
                verb: "c",
                path: "/s/{name}/{name}",
                ..set()
            },
            "twice",
        );
        refuses(
            Operation {
                id: "d",
                verb: "d",
                path: "/s/{size}",
                ..set()
            },
            "'size'",
        );
        refuses(
            Operation {
                id: "e",
                verb: "e",
                path: "/s/{color}",
                ..set()
            },
            "required text",
        );
        refuses(
            Operation {
                id: "f",
                verb: "f",
                method: Method::GET,
                path: "/s/{name}",
                input: &[
                    NAME,
                    Field {
                        kind: Kind::Document,
                        ..COLOR
                    },
                ],
                ..set()
            },
            "GET",
        );
        refuses(
            Operation {
                id: "g",
                verb: "g",
                method: Method::HEAD,
                ..set()
            },
            "HEAD",
        );
        refuses(
            Operation {
                id: "h",
                verb: "h",
                path: "/s/items({name})",
                ..set()
            },
            "whole segment",
        );
    }

    #[test]
    fn fields_must_not_take_the_common_options() {
        const IF_MATCH: Field = Field {
            name: "ifMatch",
            ..COLOR
        };
        const SNAKE: Field = Field {
            name: "display_name",
            ..COLOR
        };
        const ETAG: Field = Field {
            name: "etag",
            ..COLOR
        };
        refuses(
            Operation {
                id: "a",
                verb: "a",
                path: "/a/{name}",
                input: &[NAME, IF_MATCH],
                ..set()
            },
            "--if-match",
        );
        refuses(
            Operation {
                id: "b",
                verb: "b",
                path: "/b/{name}",
                input: &[NAME, SNAKE],
                ..set()
            },
            "camel case",
        );
        refuses(
            Operation {
                id: "c",
                verb: "c",
                path: "/c/{name}",
                input: &[NAME, NAME],
                ..set()
            },
            "twice",
        );
        refuses(
            Operation {
                id: "d",
                verb: "d",
                path: "/d/{name}",
                output: Output::Item(&[ETAG]),
                ..set()
            },
            "'etag'",
        );
    }

    #[test]
    fn two_operations_never_answer_the_same_command_or_request() {
        refuses(
            Operation {
                id: "thing-set",
                verb: "put",
                path: "/other/{name}",
                ..set()
            },
            "same id",
        );
        refuses(
            Operation {
                id: "again",
                path: "/other/{name}",
                ..set()
            },
            "sample thing set",
        );
        refuses(
            Operation {
                id: "clash",
                verb: "put",
                path: "/sample/{name}/things",
                ..set()
            },
            "PUT",
        );
        refuses(
            Operation {
                id: "longer",
                noun: "sample thing set",
                verb: "x",
                path: "/x/{name}",
                ..set()
            },
            "ambiguous",
        );
        // The same id in another provider is fine; ids only tell a provider's own operations apart.
        let other = Operation {
            verb: "put",
            path: "/other/{name}",
            ..set()
        };
        catalog(vec![vec![set()], vec![other]]).expect("another provider can use the id");
        // The same path with another method is fine.
        let delete = Operation {
            id: "delete",
            verb: "delete",
            method: Method::DELETE,
            ..set()
        };
        catalog(vec![vec![set(), delete]]).expect("another method can use the path");
    }

    #[test]
    fn portal_routes_stay_out_of_the_management_paths() {
        for path in ["/api/management", "/api/{part}/things", "/{a}/{b}"] {
            let route = Route {
                host: Host::Portal,
                method: Method::GET,
                path,
                id: "r",
                operation: None,
            };
            let provider: Arc<dyn Provider> = Arc::new(Declares(Vec::new(), vec![route], &[]));
            let Err(message) = Catalog::new(&[provider]) else {
                panic!("the catalog accepts {path}");
            };
            assert!(message.contains(path), "{message}");
        }
        for (host, path) in [
            (Host::Portal, "/api/status2"),
            (Host::Graph, "/api/management"),
        ] {
            let route = Route {
                host,
                method: Method::GET,
                path,
                id: "r",
                operation: None,
            };
            let provider: Arc<dyn Provider> = Arc::new(Declares(Vec::new(), vec![route], &[]));
            if let Err(message) = Catalog::new(&[provider]) {
                panic!("{path}: {message}");
            }
        }
    }
}
