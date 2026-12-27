//! Answers management requests on the portal listener: the listing at `GET /api/management`, and
//! each declared operation under it.
//!
//! The management API changes data on this machine, and any page open in the user's browser can
//! send requests to a loopback port. So the server checks three things before it runs an
//! operation:
//!
//! - Every request must be addressed to `127.0.0.1`, `localhost`, or `[::1]`. A page that points
//!   its own host name at this machine, which is called DNS rebinding, is refused.
//! - A change must come from the portal's own origin. Browsers name the page that sends a request
//!   in the `Origin` and `Sec-Fetch-Site` headers, and the server refuses a change from any other
//!   page. Scripts and the command line send neither header.
//! - A change must send its input as JSON. A page on another origin can send a form or plain text
//!   without asking, but for JSON the browser first asks the server for permission, which is
//!   called a CORS preflight, and the server never grants it.

use azure_double_provider::{
    Field, Host, Kind, MANAGEMENT_PREFIX, Manage, ManagementError, Operation, Origins, Output,
    Record, Reply,
};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{
    ALLOW, CACHE_CONTROL, CONTENT_TYPE, ETAG, HOST, HeaderMap, HeaderName, HeaderValue, IF_MATCH,
    ORIGIN, X_CONTENT_TYPE_OPTIONS,
};
use hyper::http::request::Parts;
use hyper::http::uri::Authority;
use hyper::{Method, Request, Response, StatusCode};
use serde_json::{Map, Value, json};

use super::query::add_query;
use super::respond::{answer_unread, body_limit, waits_to_send_too_much};
use crate::management::{Catalog, Lookup, usage};
use crate::router::Router;

/// The header in which a browser says whether the page that sent a request has the same origin.
const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// The host names the management API answers to.
const LOOPBACK_NAMES: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// Reports whether a portal request's path belongs to the management API.
pub(super) fn is_management(path: &str) -> bool {
    path.strip_prefix(MANAGEMENT_PREFIX)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Answers a management request. `router` is the catalog's own router. `origins` includes the
/// portal's origin, which the errors name as the place to make a change instead. The answer goes
/// out after the rest of the body is read, because most answers, such as a refusal, come before the
/// operation reads it.
pub(super) async fn respond(
    catalog: &Catalog,
    router: &Router,
    origins: &Origins,
    request: Request<Incoming>,
) -> Response<Full<Bytes>> {
    let (parts, mut body) = request.into_parts();
    let response = match answer(catalog, router, origins, &parts, &mut body).await {
        Ok(response) => response,
        Err(error) => error_response(&error),
    };
    answer_unread(Request::from_parts(parts, body), response).await
}

async fn answer(
    catalog: &Catalog,
    router: &Router,
    origins: &Origins,
    parts: &Parts,
    body: &mut Incoming,
) -> Result<Response<Full<Bytes>>, ManagementError> {
    let portal = origins.get(Host::Portal).unwrap_or_default();
    let host = addressed_host(parts, portal)?;
    if parts.method != Method::GET {
        check_origin(&parts.headers, host, portal)?;
    }
    let path = parts
        .uri
        .path()
        .strip_prefix(MANAGEMENT_PREFIX)
        .unwrap_or_default();
    if path.is_empty() || path == "/" {
        if parts.method != Method::GET {
            return Ok(method_not_allowed(&[&Method::GET]));
        }
        return Ok(json_response(StatusCode::OK, &catalog.listing()));
    }
    let (entry, captured) = match catalog.find(router, &parts.method, path) {
        Lookup::Operation { entry, captured } => (entry, captured),
        Lookup::OtherMethods(methods) => return Ok(method_not_allowed(&methods)),
        Lookup::Nothing => return Err(unknown_operation(catalog, &parts.method, parts.uri.path())),
    };
    let operation = &entry.operation;

    let mut input = Map::new();
    for (name, segment) in captured {
        let Some(value) = decode(segment) else {
            return Err(ManagementError::invalid_input(format!(
                "The path segment '{segment}' for the field '{name}' isn't valid percent-encoded UTF-8. Encode the {name} the way JavaScript's encodeURIComponent does."
            )));
        };
        input.insert(name.to_owned(), Value::String(value));
    }
    let mut if_match = None;
    if !operation.changes_state() {
        add_query(operation, parts.uri.query(), &mut input)?;
    }
    if operation.changes_state() {
        check_content_type(&parts.headers)?;
        refuse_unversioned_if_match(operation, entry.versioned, &parts.headers)?;
        let limit = body_limit(entry.provider.operation_body_limit(operation.id));
        let body = read(&parts.headers, body, limit).await?;
        add_body(operation, &body, &mut input)?;
        if_match = version(&parts.headers)?;
    }
    check_required(operation, &input)?;
    let reply = entry.provider.manage(&Manage {
        operation: operation.id,
        input: &input,
        if_match,
        origins,
    })?;
    render(operation, reply)
}

/// Returns the host the request is addressed to, if it's a loopback name.
fn addressed_host<'a>(parts: &'a Parts, portal: &str) -> Result<&'a str, ManagementError> {
    let host = parts.uri.authority().map(Authority::as_str).or_else(|| {
        parts
            .headers
            .get(HOST)
            .and_then(|value| value.to_str().ok())
    });
    match host {
        Some(host) if is_loopback(host) => Ok(host),
        host => Err(ManagementError::new(
            StatusCode::FORBIDDEN,
            "HostRefused",
            format!(
                "Azure Double answers management requests only when they're addressed to 127.0.0.1, localhost, or [::1], and this one is addressed to {}. A web page can point its own host name at this machine to reach the API, so other names are refused. Use {portal} instead.",
                host.map_or_else(|| "no host".to_owned(), |host| format!("'{host}'"))
            ),
        )),
    }
}

/// Reports whether `host`, a host name with an optional port, names the loopback interface.
fn is_loopback(host: &str) -> bool {
    let (name, port) = match host.rfind(':') {
        Some(colon) if !host[colon..].contains(']') => (&host[..colon], Some(&host[colon + 1..])),
        _ => (host, None),
    };
    let port_is_valid =
        port.is_none_or(|port| !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()));
    port_is_valid
        && LOOPBACK_NAMES
            .iter()
            .any(|loopback| name.eq_ignore_ascii_case(loopback))
}

/// Refuses a change from a page on another origin.
fn check_origin(headers: &HeaderMap, host: &str, portal: &str) -> Result<(), ManagementError> {
    let refused = |source: String| {
        ManagementError::new(
            StatusCode::FORBIDDEN,
            "OriginRefused",
            format!(
                "Azure Double refuses a change sent {source}, because any page open in your browser can send requests to this machine. Make the change in the portal at {portal}, with an 'azure-double' command, or from a script, which sends no Origin header."
            ),
        )
    };
    if let Some(origin) = headers.get(ORIGIN) {
        let origin = String::from_utf8_lossy(origin.as_bytes());
        if !origin.eq_ignore_ascii_case(&format!("http://{host}")) {
            return Err(refused(format!("from the page at '{origin}'")));
        }
    }
    if let Some(site) = headers.get(SEC_FETCH_SITE) {
        let site = String::from_utf8_lossy(site.as_bytes());
        if !site.eq_ignore_ascii_case("same-origin") && !site.eq_ignore_ascii_case("none") {
            return Err(refused(format!(
                "from a page the browser reports as {site}"
            )));
        }
    }
    Ok(())
}

/// Refuses a change whose body isn't declared as JSON.
fn check_content_type(headers: &HeaderMap) -> Result<(), ManagementError> {
    let sent = headers
        .get(CONTENT_TYPE)
        .map(|value| String::from_utf8_lossy(value.as_bytes()));
    let is_json = sent.as_deref().is_some_and(|sent| {
        sent.split(';')
            .next()
            .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
    });
    if is_json {
        return Ok(());
    }
    Err(ManagementError::new(
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "UnsupportedContentType",
        format!(
            "A management change must send its input as a JSON object with Content-Type: application/json, and this request sent {}. Requiring JSON stops a page on another site from making the change with a form, which a browser sends without asking.",
            sent.map_or_else(
                || "no Content-Type".to_owned(),
                |sent| format!("Content-Type: {sent}")
            )
        ),
    ))
}

/// Reads the whole body, up to `limit` bytes.
async fn read(
    headers: &HeaderMap,
    body: &mut Incoming,
    limit: usize,
) -> Result<Bytes, ManagementError> {
    let too_large = || {
        ManagementError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "TooLarge",
            format!(
                "The request body is larger than {}, the most this management request can send. Send less in one request.",
                size(limit)
            ),
        )
    };
    if waits_to_send_too_much(headers, limit) {
        return Err(too_large());
    }
    match Limited::new(body, limit).collect().await {
        Ok(collected) => Ok(collected.to_bytes()),
        Err(error) if error.is::<LengthLimitError>() => Err(too_large()),
        Err(_) => Err(ManagementError::invalid_input(
            "The request body couldn't be read, because the connection ended before it did. Send the request again.",
        )),
    }
}

/// `bytes` as whole MiB where that is exact, and as bytes otherwise.
fn size(bytes: usize) -> String {
    const MIB: usize = 1024 * 1024;
    if bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} bytes")
    }
}

/// Adds the body's fields to `input`, checking each against the declaration. An empty body sends
/// no fields.
fn add_body(
    operation: &Operation,
    body: &[u8],
    input: &mut Map<String, Value>,
) -> Result<(), ManagementError> {
    if body.is_empty() {
        return Ok(());
    }
    let example = example_body(operation);
    let fields = match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(fields)) => fields,
        Ok(other) => {
            return Err(ManagementError::invalid_input(format!(
                "The request body must be a JSON object, such as {example}, and this one is {}.",
                json_kind(&other)
            )));
        }
        Err(error) => {
            return Err(ManagementError::invalid_input(format!(
                "The request body isn't valid JSON ({error}). Send a JSON object, such as {example}."
            )));
        }
    };
    for (name, value) in fields {
        let Some(field) = operation.input.iter().find(|field| field.name == name) else {
            let declared: Vec<&str> = body_fields(operation).map(|field| field.name).collect();
            return Err(ManagementError::invalid_input(format!(
                "'{}' has no input field '{name}'. Its body fields are: {}. Run '{} --help' for its options.",
                operation.command(),
                if declared.is_empty() {
                    "none".to_owned()
                } else {
                    declared.join(", ")
                },
                operation.command()
            )));
        };
        if operation.in_path(field.name) {
            return Err(ManagementError::invalid_input(format!(
                "The field '{name}' comes from the path, {MANAGEMENT_PREFIX}{}, so leave it out of the body.",
                operation.path
            )));
        }
        if !field.kind.accepts(&value) {
            return Err(ManagementError::invalid_input(format!(
                "The field '{name}' must be {}, not {}. On the command line, pass it as {}.",
                expected(field.kind),
                json_kind(&value),
                usage(field)
            )));
        }
        input.insert(name, value);
    }
    Ok(())
}

/// Checks that every required field is present.
fn check_required(
    operation: &Operation,
    input: &Map<String, Value>,
) -> Result<(), ManagementError> {
    match operation
        .input
        .iter()
        .find(|field| field.required && !input.contains_key(field.name))
    {
        Some(field) => Err(ManagementError::invalid_input(format!(
            "'{}' needs the field '{}': {} Pass it as {}, or as \"{}\" in the JSON body.",
            operation.command(),
            field.name,
            field.summary,
            usage(field),
            field.name
        ))),
        None => Ok(()),
    }
}

/// Refuses a request that sends `If-Match`, whatever it holds, to an operation that keeps no
/// versions, so the sender never believes a check protects a change that it doesn't. The request
/// changes nothing, and the answer carries no `ETag`.
fn refuse_unversioned_if_match(
    operation: &Operation,
    versioned: bool,
    headers: &HeaderMap,
) -> Result<(), ManagementError> {
    if operation.takes_if_match(versioned) || !headers.contains_key(IF_MATCH) {
        return Ok(());
    }
    Err(ManagementError::invalid_input(format!(
        "'{}' keeps no versions, so it takes no If-Match. Send the request without it.",
        operation.command()
    )))
}

/// Reads the version in `If-Match`, sent as an entity tag such as `"3"`, or as a bare number.
fn version(headers: &HeaderMap) -> Result<Option<u64>, ManagementError> {
    let Some(value) = headers.get(IF_MATCH) else {
        return Ok(None);
    };
    let sent = String::from_utf8_lossy(value.as_bytes());
    let trimmed = sent.trim();
    let digits = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(trimmed);
    if !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && let Ok(version) = digits.parse()
    {
        return Ok(Some(version));
    }
    Err(ManagementError::invalid_input(format!(
        "If-Match: {sent} isn't a version Azure Double issued. Send the etag you read, such as If-Match: \"3\" (--if-match 3), or leave If-Match out to create an item."
    )))
}

/// Turns a provider's reply into the response, checking it matches the declared output.
fn render(operation: &Operation, reply: Reply) -> Result<Response<Full<Bytes>>, ManagementError> {
    match (operation.output, reply) {
        (Output::Item(_), Reply::Item(record)) => {
            let version = record.version;
            let mut response = json_response(StatusCode::OK, &item(record));
            if let Some(version) = version {
                let etag = HeaderValue::from_str(&format!("\"{version}\""))
                    .expect("a number in quotes is a valid header value");
                response.headers_mut().insert(ETAG, etag);
            }
            Ok(response)
        }
        (Output::List(_), Reply::List(records)) => {
            let items: Vec<Value> = records.into_iter().map(item).collect();
            Ok(json_response(StatusCode::OK, &Value::Array(items)))
        }
        (Output::Nothing, Reply::Nothing) => {
            let mut response = Response::new(Full::new(Bytes::new()));
            *response.status_mut() = StatusCode::NO_CONTENT;
            secure(response.headers_mut());
            Ok(response)
        }
        (_, reply) => Err(ManagementError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ProviderError",
            format!(
                "The provider answered '{}' with {}, which its declaration doesn't allow. This is a bug in the provider; report it with the command you ran.",
                operation.command(),
                match reply {
                    Reply::Item(_) => "one item",
                    Reply::List(_) => "a list",
                    Reply::Nothing => "nothing",
                }
            ),
        )),
    }
}

/// An item as JSON: its fields, then its version as `etag`, when it has one.
fn item(record: Record) -> Value {
    let mut fields = record.fields;
    if let Some(version) = record.version {
        fields.insert("etag".to_owned(), Value::String(format!("\"{version}\"")));
    }
    Value::Object(fields)
}

fn unknown_operation(catalog: &Catalog, method: &Method, path: &str) -> ManagementError {
    // The first segment after the prefix names the service a request is for.
    let root = path
        .strip_prefix(MANAGEMENT_PREFIX)
        .unwrap_or_default()
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    if let Some(service) = catalog.roster().not_started_managing(root) {
        return ManagementError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "ServiceNotStarted",
            service.message(),
        );
    }
    ManagementError::new(
        StatusCode::NOT_FOUND,
        "UnknownOperation",
        format!(
            "No management operation answers {method} {path}. Run 'azure-double management reference', or send GET {MANAGEMENT_PREFIX}, to list the operations."
        ),
    )
}

/// Answers 405 with an `Allow` header that lists `methods`.
fn method_not_allowed(methods: &[&Method]) -> Response<Full<Bytes>> {
    let allow = methods
        .iter()
        .map(|method| method.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut response = error_response(&ManagementError::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "MethodNotAllowed",
        format!(
            "This path answers {allow} only. Run 'azure-double management reference' to see each operation's method."
        ),
    ));
    response.headers_mut().insert(
        ALLOW,
        HeaderValue::from_str(&allow).expect("method names are valid header text"),
    );
    response
}

fn error_response(error: &ManagementError) -> Response<Full<Bytes>> {
    json_response(
        error.status,
        &json!({ "error": { "code": error.code, "message": error.message } }),
    )
}

fn json_response(status: StatusCode, body: &Value) -> Response<Full<Bytes>> {
    let mut response = azure_double_provider::response::json(status, body).map(Full::new);
    let headers = response.headers_mut();
    secure(headers);
    response
}

/// Adds the headers every management response carries. Management data changes, so no cache
/// keeps it, and a browser never reads the JSON as anything else. No response carries CORS
/// headers, so no page on another origin can read one.
fn secure(headers: &mut HeaderMap) {
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
}

/// Decodes a percent-encoded path segment, or returns `None` if it isn't valid UTF-8 once
/// decoded.
pub(super) fn decode(segment: &str) -> Option<String> {
    let mut bytes = segment.bytes();
    let mut decoded = Vec::with_capacity(segment.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            decoded.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).ok()
}

/// The operation's body fields.
fn body_fields(operation: &Operation) -> impl Iterator<Item = &Field> {
    operation
        .input
        .iter()
        .filter(|field| !operation.in_path(field.name))
}

/// A body with a sample value for each body field, such as `{"value":"text"}`.
fn example_body(operation: &Operation) -> String {
    let fields: Map<String, Value> = body_fields(operation)
        .map(|field| {
            let sample = match field.kind {
                Kind::Text => Value::from("text"),
                Kind::Integer => Value::from(1),
                Kind::Boolean => Value::from(true),
                Kind::Document | Kind::Pairs => Value::Object(Map::new()),
                Kind::List => Value::Array(Vec::new()),
            };
            (field.name.to_owned(), sample)
        })
        .collect();
    Value::Object(fields).to_string()
}

/// The JSON a field of `kind` takes, for an error message, such as `an integer`.
pub(super) fn expected(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => "a string",
        Kind::Integer => "an integer",
        Kind::Boolean => "a boolean",
        Kind::Document => "an object",
        Kind::Pairs => "an object whose values are strings",
        Kind::List => "an array",
    }
}

/// Names the JSON type of `value`, for an error message.
fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a Boolean",
        Value::Number(number) if number.is_f64() => "a number with a fraction",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, is_loopback, is_management, size};

    #[test]
    fn a_body_limit_is_named_exactly() {
        assert_eq!(size(32 * 1024 * 1024), "32 MiB");
        assert_eq!(size(16 * 1024 * 1024 + 512 * 1024), "17301504 bytes");
        assert_eq!(size(16 * 1024 * 1024 + 1), "16777217 bytes");
    }

    #[test]
    fn only_paths_under_the_prefix_are_management_paths() {
        assert!(is_management("/api/management"));
        assert!(is_management("/api/management/"));
        assert!(is_management("/api/management/example/items"));
        assert!(!is_management("/api/managementx"));
        assert!(!is_management("/api/status"));
    }

    #[test]
    fn loopback_names_with_any_port_are_loopback() {
        for host in [
            "127.0.0.1",
            "127.0.0.1:7400",
            "localhost:1",
            "LOCALHOST",
            "[::1]:7400",
            "[::1]",
        ] {
            assert!(is_loopback(host), "{host}");
        }
        for host in [
            "attacker.example:7400",
            "127.0.0.2:7400",
            "localhost.:1",
            "127.0.0.1:",
            "[::2]:1",
            "localhost:x",
            "",
        ] {
            assert!(!is_loopback(host), "{host}");
        }
    }

    #[test]
    fn path_segments_decode_to_text() {
        assert_eq!(decode("bad%20name!").as_deref(), Some("bad name!"));
        assert_eq!(decode("%E2%9C%93").as_deref(), Some("\u{2713}"));
        assert_eq!(decode("plain").as_deref(), Some("plain"));
        assert_eq!(decode("%2"), None);
        assert_eq!(decode("%+1"), None);
        assert_eq!(decode("%FF"), None);
    }
}
