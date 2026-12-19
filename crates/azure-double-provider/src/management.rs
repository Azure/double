//! Management operations: the configuration and data of a provider that a person changes in the
//! portal and an agent changes on the command line or over HTTP.
//!
//! A provider declares each operation once, as an [`Operation`]. Azure Double then serves the
//! operation's HTTP request under [`MANAGEMENT_PREFIX`] on the portal listener, adds an
//! `azure-double <noun> <verb>` command that sends that request to the running instance, and adds a
//! form to the portal's Management page that sends the same request. The three never disagree,
//! because each is generated from the one declaration.
//!
//! The management API is Azure Double's own interface, not an emulated Azure API, so its paths and
//! its error format are Azure Double's.
//!
//! Writes are conditional. A response carries each item's version as an `ETag`, such as `"3"`, and
//! a change to an existing item must send that version back in `If-Match`. A change made from a
//! stale version fails instead of overwriting someone else's change. A provider names an
//! operation that keeps no versions in [`Provider::unversioned_operations`](crate::Provider::unversioned_operations),
//! and that operation refuses `If-Match` instead.

use std::fmt;

use http::{Method, StatusCode};
use serde_json::{Map, Value};

use crate::Origins;

/// The path under which the portal listener serves every management operation. Emulated Azure
/// routes never start with it.
pub const MANAGEMENT_PREFIX: &str = "/api/management";

/// One management operation, declared once by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    /// Names the operation in [`Manage::operation`], so the provider knows which one to run.
    /// Unique among the provider's operations.
    pub id: &'static str,
    /// One sentence that says what the operation does, for help, the reference, and the portal.
    pub summary: &'static str,
    /// What the operation acts on, as one or more lowercase words separated by spaces, such as
    /// `example item`. The command line takes the words as typed after `azure-double`.
    pub noun: &'static str,
    /// What the operation does to the noun, as one lowercase word, such as `list`, `show`, `set`,
    /// or `delete`.
    pub verb: &'static str,
    /// The HTTP method. `GET` reads; every other method changes state.
    pub method: Method,
    /// The path template after [`MANAGEMENT_PREFIX`], such as `/example/items/{name}`. A segment
    /// written `{name}` captures the input field of that name. A capture is always a whole
    /// segment: registration refuses a capture inside a segment, such as `/items({name})`.
    pub path: &'static str,
    /// The input fields: those named in the path, then those sent in the JSON body, or for a
    /// `GET`, in the query string.
    pub input: &'static [Field],
    /// What a successful call returns.
    pub output: Output,
}

impl Operation {
    /// Reports whether the operation changes state, which every method except `GET` does.
    #[must_use]
    pub fn changes_state(&self) -> bool {
        self.method != Method::GET
    }

    /// Reports whether a request to the operation can send `If-Match`: it changes state and keeps
    /// versions. `versioned` is `false` when the provider names [`Operation::id`] in its
    /// [`Provider::unversioned_operations`](crate::Provider::unversioned_operations); a read's
    /// value here is never used (its request never carries `If-Match`, whatever it is), so a
    /// caller asking for a read passes `true` or `false`, either way. The server, the command
    /// line, and the portal all ask this one question, with the one `versioned` the catalog
    /// looked up for the operation, so the three never disagree about which operations keep no
    /// versions.
    #[must_use]
    pub fn takes_if_match(&self, versioned: bool) -> bool {
        self.changes_state() && versioned
    }

    /// Reports whether the input field `name` is captured by the path rather than sent in the
    /// body.
    #[must_use]
    pub fn in_path(&self, name: &str) -> bool {
        self.path.split('/').any(|segment| {
            segment
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
                == Some(name)
        })
    }

    /// Reports whether the input field `name` is sent in the query string. A `GET` sends no body,
    /// so each of its fields that the path doesn't capture goes in the query.
    #[must_use]
    pub fn in_query(&self, name: &str) -> bool {
        !self.changes_state() && !self.in_path(name)
    }

    /// Matches `path`, the part of a request path after [`MANAGEMENT_PREFIX`], against the
    /// template, and returns the captured segments, still percent-encoded, or `None`.
    #[must_use]
    pub fn capture<'p>(&self, path: &'p str) -> Option<Vec<(&'static str, &'p str)>> {
        // Management operations are Azure Double's own API, so their literals keep their case.
        crate::capture(self.path, path, false)
    }

    /// The command that runs the operation, such as `azure-double example item set`.
    #[must_use]
    pub fn command(&self) -> String {
        format!("azure-double {} {}", self.noun, self.verb)
    }
}

/// One input or output field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    /// The field's name in JSON, in camel case, such as `displayName`.
    pub name: &'static str,
    /// The JSON type of the field's value.
    pub kind: Kind,
    /// For an input field, whether a call must include it. Path fields are always required.
    pub required: bool,
    /// One sentence that says what the field holds.
    pub summary: &'static str,
}

impl Field {
    /// The command-line option for the field: its name in kebab case after `--`, such as
    /// `--display-name`.
    #[must_use]
    pub fn option(&self) -> String {
        let mut option = String::from("--");
        for character in self.name.chars() {
            if character.is_ascii_uppercase() {
                option.push('-');
                option.push(character.to_ascii_lowercase());
            } else {
                option.push(character);
            }
        }
        option
    }
}

/// The JSON type of a field's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A JSON string.
    Text,
    /// A JSON number without a fraction.
    Integer,
    /// `true` or `false`.
    Boolean,
    /// A JSON object, such as a file of records to import. The command line reads it from the
    /// file its option names, from standard input for `-`, or from the option's value itself
    /// when that starts with `{`. It can't be a path field.
    Document,
    /// A JSON object whose values are strings, such as response headers. On the command line, the
    /// option takes one `name=value` pair and repeats, once for each pair. It can't be a path
    /// field.
    Pairs,
    /// A JSON array, such as the recipients of a message. A list is for output fields only: the
    /// command line and the Portal have no way to write one, so the catalog refuses an input
    /// field of this kind. A table leaves a list out, and an item view prints it as indented
    /// JSON, as it does a [`Kind::Document`].
    List,
}

impl Kind {
    /// The type's name in the listing and the reference: `string`, `integer`, `boolean`,
    /// `object`, or `array`, as JSON Schema names them. [`Kind::Document`] and [`Kind::Pairs`]
    /// are both `object`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "string",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Document | Self::Pairs => "object",
            Self::List => "array",
        }
    }

    /// Reports whether `value` is of this type.
    #[must_use]
    pub fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Text => value.is_string(),
            Self::Integer => value.is_i64() || value.is_u64(),
            Self::Boolean => value.is_boolean(),
            Self::Document => value.is_object(),
            Self::Pairs => value
                .as_object()
                .is_some_and(|pairs| pairs.values().all(Value::is_string)),
            Self::List => value.is_array(),
        }
    }

    /// Reports whether a field's command-line option may repeat, once for each value. Only
    /// [`Kind::Pairs`] repeats, once for each `name=value` pair. The command line refuses any
    /// other option given twice, and the listing at `GET /api/management` shows this as each
    /// input's `repeats`, so a client that writes commands from the listing can write one that
    /// the command line accepts.
    #[must_use]
    pub fn repeats(self) -> bool {
        matches!(self, Self::Pairs)
    }
}

/// What a successful call returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// One JSON object with these fields, and its `etag` when it has a version.
    Item(&'static [Field]),
    /// A JSON array of objects with these fields, each with its `etag` when it has a version.
    List(&'static [Field]),
    /// Nothing: the response is `204 No Content`.
    Nothing,
}

/// A management call for a provider to run: the declared operation and its checked input.
#[derive(Debug)]
pub struct Manage<'a> {
    /// The [`Operation::id`] of the operation.
    pub operation: &'static str,
    /// The input fields, from the path and the body. The server has checked them: each is
    /// declared, each has its declared kind, each required field is present, and path fields are
    /// percent-decoded.
    pub input: &'a Map<String, Value>,
    /// The version in the request's `If-Match` header, or `None` when it sent none. A change to an
    /// existing item without it fails with [`ManagementError::stale`]. It is always `None` for an
    /// operation the provider names in
    /// [`Provider::unversioned_operations`](crate::Provider::unversioned_operations), because the
    /// server answers `400 InvalidInput` to a request that sends the header to one.
    pub if_match: Option<u64>,
    /// The advertised origin of each running host, from the listener plan.
    pub origins: &'a Origins,
}

impl Manage<'_> {
    /// Returns the text input field `name`, or `None` when the call left it out.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        self.input.get(name).and_then(Value::as_str)
    }

    /// Returns the integer input field `name`, or `None` when the call left it out.
    #[must_use]
    pub fn integer(&self, name: &str) -> Option<i64> {
        self.input.get(name).and_then(Value::as_i64)
    }

    /// Returns the Boolean input field `name`, or `None` when the call left it out.
    #[must_use]
    pub fn boolean(&self, name: &str) -> Option<bool> {
        self.input.get(name).and_then(Value::as_bool)
    }

    /// Returns the document input field `name`, or `None` when the call left it out.
    #[must_use]
    pub fn document(&self, name: &str) -> Option<&Map<String, Value>> {
        self.input.get(name).and_then(Value::as_object)
    }

    /// Returns the name and value of each pair in the [`Kind::Pairs`] input field `name`, in
    /// name order, or `None` when the call left it out.
    #[must_use]
    pub fn pairs(&self, name: &str) -> Option<Vec<(&str, &str)>> {
        let pairs = self.input.get(name)?.as_object()?;
        Some(
            pairs
                .iter()
                .filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
                .collect(),
        )
    }
}

/// One item in a reply: its fields and, when it has one, its version.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// The item's fields.
    pub fields: Map<String, Value>,
    /// The item's version, sent as its `ETag`, or `None` when the item has no version.
    pub version: Option<u64>,
}

/// What a management call returns when it succeeds, matching the operation's [`Output`].
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// One item, for [`Output::Item`].
    Item(Record),
    /// Items in a stable order, for [`Output::List`].
    List(Vec<Record>),
    /// Nothing, for [`Output::Nothing`].
    Nothing,
}

/// Why a management call failed. The server sends it as
/// `{"error":{"code":"...","message":"..."}}`, and the command line prints `code: message`.
///
/// The message says what failed, why, and what to do next, in terms a person at the portal and an
/// agent at the command line can both act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagementError {
    /// The HTTP status code.
    pub status: StatusCode,
    /// A stable code that a script can test, such as `NotFound`.
    pub code: &'static str,
    /// What failed, why, and what to do next.
    pub message: String,
}

impl ManagementError {
    /// An error with this status, code, and message.
    #[must_use]
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    /// `400 InvalidInput`: an input field has a value the operation doesn't accept.
    #[must_use]
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "InvalidInput", message)
    }

    /// `404 NotFound`: the item the call names doesn't exist.
    #[must_use]
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "NotFound", message)
    }

    /// The error for a conditional change whose version check failed. `target` names the item,
    /// such as `Item 'alpha'`; `sent` is the version in `If-Match`, if any; and `current` is the
    /// item's version now, or `None` if it doesn't exist.
    ///
    /// A change to an existing item without `If-Match` gets `428 VersionRequired`. A change whose
    /// `If-Match` names another version, or names an item that doesn't exist, gets
    /// `412 PreconditionFailed`. Each message names the version to send next.
    #[must_use]
    pub fn stale(target: &str, sent: Option<u64>, current: Option<u64>) -> Self {
        match (sent, current) {
            (None, Some(current)) => Self::new(
                StatusCode::PRECONDITION_REQUIRED,
                "VersionRequired",
                format!(
                    "{target} already exists, at version {current}. To change it, send the version you read: If-Match: \"{current}\" (--if-match {current}). The check stops you from overwriting a change someone else made."
                ),
            ),
            (Some(sent), Some(current)) => Self::new(
                StatusCode::PRECONDITION_FAILED,
                "PreconditionFailed",
                format!(
                    "{target} is at version {current}, not version {sent}, so it changed after you read it. Read it again, then retry with If-Match: \"{current}\" (--if-match {current})."
                ),
            ),
            (sent, None) => Self::new(
                StatusCode::PRECONDITION_FAILED,
                "PreconditionFailed",
                format!(
                    "{target} doesn't exist{}, so it may have been deleted. To create it, send the request without If-Match (leave out --if-match).",
                    sent.map_or_else(String::new, |sent| format!(" at version {sent}"))
                ),
            ),
        }
    }
}

impl fmt::Display for ManagementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ManagementError {}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: Field = Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The name.",
    };

    const DISPLAY_NAME: Field = Field {
        name: "displayName",
        kind: Kind::Text,
        required: false,
        summary: "The display name.",
    };

    fn operation(method: Method) -> Operation {
        Operation {
            id: "thing-set",
            summary: "Set a thing.",
            noun: "example thing",
            verb: "set",
            method,
            path: "/example/things/{name}",
            input: &[NAME, DISPLAY_NAME],
            output: Output::Item(&[NAME, DISPLAY_NAME]),
        }
    }

    /// Only a write that keeps versions takes `If-Match`: a read ignores the header, and a write
    /// that keeps no versions refuses it.
    #[test]
    fn only_a_write_that_keeps_versions_takes_if_match() {
        assert!(operation(Method::PUT).takes_if_match(true));
        assert!(operation(Method::DELETE).takes_if_match(true));
        assert!(!operation(Method::PUT).takes_if_match(false));
        assert!(!operation(Method::POST).takes_if_match(false));
        assert!(!operation(Method::GET).takes_if_match(false));
        assert!(!operation(Method::GET).takes_if_match(true));
    }

    /// A declaration names every field of `Operation`, in order, with no `..Default::default()`
    /// spread, because `Operation` has no field for versions. Such a declaration compiles as it
    /// is, and the catalog treats it as keeping versions until its provider names its `id` in
    /// `unversioned_operations`.
    #[test]
    fn a_pre_existing_operation_literal_still_compiles_and_still_keeps_versions() {
        let import = Operation {
            id: "thing-import",
            summary: "Import things.",
            noun: "example thing",
            verb: "import",
            method: Method::POST,
            path: "/example/things/import",
            input: &[NAME],
            output: Output::Nothing,
        };
        assert!(import.takes_if_match(true));
    }

    #[test]
    fn options_are_kebab_case_field_names() {
        assert_eq!(NAME.option(), "--name");
        assert_eq!(DISPLAY_NAME.option(), "--display-name");
    }

    #[test]
    fn an_operation_names_its_command_and_its_path_fields() {
        let set = operation(Method::PUT);
        assert_eq!(set.command(), "azure-double example thing set");
        assert!(set.in_path("name"));
        assert!(!set.in_path("displayName"));
        assert!(set.changes_state());
        assert!(!operation(Method::GET).changes_state());
        assert!(!set.in_query("displayName"));
        let get = operation(Method::GET);
        assert!(get.in_query("displayName"));
        assert!(!get.in_query("name"));
        assert_eq!(
            set.capture("/example/things/a%20b"),
            Some(vec![("name", "a%20b")])
        );
        assert_eq!(set.capture("/example/things/"), None);
        assert_eq!(set.capture("/example/things"), None);
    }

    #[test]
    fn kinds_accept_only_their_json_type() {
        assert!(Kind::Text.accepts(&Value::from("x")));
        assert!(!Kind::Text.accepts(&Value::from(1)));
        assert!(Kind::Integer.accepts(&Value::from(-1)));
        assert!(!Kind::Integer.accepts(&Value::from(1.5)));
        assert!(Kind::Boolean.accepts(&Value::from(true)));
        assert!(!Kind::Boolean.accepts(&Value::from("true")));
        assert!(Kind::Document.accepts(&serde_json::json!({ "beta": "red" })));
        assert!(!Kind::Document.accepts(&serde_json::json!(["beta"])));
        assert!(!Kind::Document.accepts(&Value::from("{}")));
        assert!(Kind::Pairs.accepts(&serde_json::json!({ "a": "1", "b": "" })));
        assert!(Kind::Pairs.accepts(&serde_json::json!({})));
        assert!(!Kind::Pairs.accepts(&serde_json::json!({ "a": 1 })));
        assert!(!Kind::Pairs.accepts(&serde_json::json!(["a=1"])));
    }

    #[test]
    fn a_list_accepts_an_array_of_any_values_and_nothing_else() {
        assert!(Kind::List.accepts(&serde_json::json!([
            "a@contoso.example",
            "b@contoso.example"
        ])));
        assert!(Kind::List.accepts(&serde_json::json!([])));
        assert!(Kind::List.accepts(&serde_json::json!([{ "address": "a@contoso.example" }])));
        assert!(!Kind::List.accepts(&serde_json::json!({ "0": "a" })));
        assert!(!Kind::List.accepts(&Value::from("[]")));
        assert!(!Kind::List.accepts(&Value::Null));
        assert!(
            !Kind::Document.accepts(&serde_json::json!([])),
            "a document is still only an object"
        );
    }

    #[test]
    fn each_kind_is_named_by_the_json_type_it_accepts() {
        let names = [
            (Kind::Text, "string"),
            (Kind::Integer, "integer"),
            (Kind::Boolean, "boolean"),
            (Kind::Document, "object"),
            (Kind::Pairs, "object"),
            (Kind::List, "array"),
        ];
        for (kind, name) in names {
            assert_eq!(kind.name(), name, "{kind:?}");
        }
    }

    #[test]
    fn only_pairs_repeat() {
        for kind in [
            Kind::Text,
            Kind::Integer,
            Kind::Boolean,
            Kind::Document,
            Kind::List,
        ] {
            assert!(!kind.repeats(), "{kind:?}");
        }
        assert!(Kind::Pairs.repeats());
    }

    #[test]
    fn hosts_go_by_the_names_start_prints() {
        use crate::Host;

        for host in Host::ALL {
            assert_eq!(Host::from_name(host.name()), Some(*host));
        }
        assert_eq!(
            Host::from_name("RESOURCEMANAGER"),
            Some(Host::ResourceManager)
        );
        assert_eq!(Host::from_name("imds"), None);
    }

    #[test]
    fn a_stale_change_names_the_version_to_send() {
        let required = ManagementError::stale("Item 'a'", None, Some(4));
        assert_eq!(
            (required.status.as_u16(), required.code),
            (428, "VersionRequired")
        );
        assert!(required.message.contains("If-Match: \"4\" (--if-match 4)"));
        let failed = ManagementError::stale("Item 'a'", Some(3), Some(4));
        assert_eq!(
            (failed.status.as_u16(), failed.code),
            (412, "PreconditionFailed")
        );
        assert!(failed.message.contains("version 4, not version 3"));
        assert!(failed.message.contains("--if-match 4"));
        let gone = ManagementError::stale("Item 'a'", Some(3), None);
        assert_eq!(gone.status.as_u16(), 412);
        assert!(gone.message.contains("without If-Match"));
    }
}
