//! Storage wire helpers and Shared Key request verification.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::time::SystemTime;

use azure_double_provider::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use azure_double_provider::{Bytes, Call, Host, Request, Response, resources};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;

use super::sas;

pub(super) type Query = BTreeMap<String, String>;
pub(super) type Metadata = BTreeMap<String, HeaderValue>;

pub(super) struct Account {
    name: String,
    signing_keys: [hmac::Key; 2],
}

impl Account {
    pub(super) fn new(name: &str, keys: [&[u8]; 2]) -> Self {
        Self {
            name: name.to_owned(),
            signing_keys: keys.map(|key| hmac::Key::new(hmac::HMAC_SHA256, key)),
        }
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    /// Whether `signature` is the HMAC-SHA256 of `text` with either key.
    pub(super) fn signed(&self, text: &str, signature: &[u8]) -> bool {
        self.signing_keys
            .iter()
            .any(|key| hmac::verify(key, text.as_bytes(), signature).is_ok())
    }

    pub(super) fn verifies(
        &self,
        request: &Request,
        host: Host,
        path_account: &str,
        query: &Query,
    ) -> bool {
        if path_account != self.name {
            return false;
        }
        let Some(signature) = signature(request, host, &self.name) else {
            return false;
        };
        let canonical = if host == super::table::HOST {
            // https://learn.microsoft.com/rest/api/storageservices/authorize-with-shared-key#shared-key-lite-and-table-service-format-for-2009-09-19-and-later
            format!(
                "{}\n/{}{}",
                header(request.headers(), "x-ms-date"),
                self.name,
                request.uri().path()
            )
        } else {
            canonical(request, &self.name, query, |_| true)
        };
        STANDARD
            .decode(signature)
            .is_ok_and(|signature| self.signed(&canonical, &signature))
    }
}

/// The signature that a request carries for `account`. `None` when there is no signature to
/// compare: the `Authorization` header has another form or names another account, or the request
/// has no valid `x-ms-date`.
fn signature<'a>(request: &'a Request, host: Host, account: &str) -> Option<&'a str> {
    let scheme = if host == super::table::HOST {
        "SharedKeyLite "
    } else {
        "SharedKey "
    };
    let (name, signature) = header(request.headers(), "authorization")
        .strip_prefix(scheme)?
        .split_once(':')?;
    if name != account {
        return None;
    }
    // Azure refuses a request dated more than 15 minutes from its own time. Clients sign with
    // the host's time while tests move the service clock, so only the date's form is checked.
    httpdate::parse_http_date(header(request.headers(), "x-ms-date")).ok()?;
    Some(signature)
}

/// The `x-ms-*` headers and query parameters whose values are secrets: encryption keys, a copy
/// source's token, a shared access signature, and the URLs of other files, which can carry one. A
/// refusal shows every other value, as Azure does. A request's names are compared in lowercase.
const SECRETS: [&str; 8] = [
    "sig",
    "x-ms-copy-source",
    "x-ms-copy-source-authorization",
    "x-ms-encryption-key",
    "x-ms-file-rename-source",
    "x-ms-previous-snapshot-url",
    "x-ms-rename-source",
    "x-ms-source-encryption-key",
];

/// What stands in a refusal for the value of a header or parameter in [`SECRETS`].
const REDACTED: &str = "{redacted by Azure Double}";

/// What a refusal that redacted a value adds to Azure's text.
const REDACTION: &str = " Azure Double redacted the secrets in this string, so it isn't the \
                         string that was signed. To show them, start Azure Double with \
                         AZURE_DOUBLE_SHOW_SECRETS=1.";

/// What a refusal says of a signature that the listener compared, in Azure's words: the signature
/// that the request carries, and the string that the listener signed. Unless `show_secrets`, that
/// string has [`REDACTED`] for each value in [`SECRETS`], and the text then says so. `None` when
/// the listener compared no signature.
pub(super) fn compared(
    request: &Request,
    host: Host,
    account: &str,
    query: &Query,
    show_secrets: bool,
) -> Option<String> {
    let signature = signature(request, host, account)?;
    let mut redacted = false;
    let signed = canonical(request, account, query, |name| {
        let secret = !show_secrets && SECRETS.contains(&name);
        redacted |= secret;
        !secret
    });
    let notice = if redacted { REDACTION } else { "" };
    Some(format!(
        "The MAC signature found in the HTTP request '{signature}' is not the same as any computed signature. Server used following string to sign: '{signed}'.{notice}"
    ))
}

/// The string to sign, with [`REDACTED`] for the value of each `x-ms-*` header and query parameter
/// that `shows` rejects.
// https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key
fn canonical(
    request: &Request,
    account: &str,
    query: &Query,
    mut shows: impl FnMut(&str) -> bool,
) -> String {
    let headers = request.headers();
    let mut text = format!("{}\n", request.method());
    for name in [
        "content-encoding",
        "content-language",
        "content-length",
        "content-md5",
        "content-type",
        "date",
        "if-modified-since",
        "if-match",
        "if-none-match",
        "if-unmodified-since",
        "range",
    ] {
        let value = match name {
            "date" => "",
            "content-length" if header(headers, name) == "0" => "",
            _ => header(headers, name),
        };
        let _ = writeln!(text, "{value}");
    }
    let azure: BTreeMap<_, _> = headers
        .keys()
        .filter(|name| name.as_str().starts_with("x-ms-"))
        .map(|name| {
            let value = headers
                .get_all(name)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(",");
            (name.as_str(), value)
        })
        .collect();
    for (name, value) in azure {
        let _ = writeln!(
            text,
            "{name}:{}",
            if shows(name) { &value } else { REDACTED }
        );
    }
    let _ = write!(text, "/{account}{}", request.uri().path());
    for (name, value) in query {
        let _ = write!(
            text,
            "\n{name}:{}",
            if shows(name) { value } else { REDACTED }
        );
    }
    text
}

pub(super) fn query(request: &Request) -> Option<Query> {
    let mut fields = Query::new();
    for part in request
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .filter(|part| !part.is_empty())
    {
        let (name, value) = part.split_once('=')?;
        let name = resources::decode(name).to_ascii_lowercase();
        // The .NET and Go clients write a space in such a value as `+`, and sign the space.
        let value = if sas::overrides_header(&name) {
            resources::decode(&value.replace('+', " "))
        } else {
            resources::decode(value)
        };
        if fields.insert(name, value).is_some() {
            return None;
        }
    }
    Some(fields)
}

/// Whether `request` carries a shared access signature instead of an `Authorization` header. A
/// signature that Azure Double doesn't emulate is refused as not emulated rather than as failing to
/// authenticate.
pub(super) fn shared_access_signature(request: &Request, query: &Query) -> bool {
    query.contains_key("sig") && !request.headers().contains_key("authorization")
}

/// Whether `query` has no `timeout`, or a positive integer one. Azure Double answers at once, so
/// such a server timeout, for
/// [Blob Storage](https://learn.microsoft.com/en-us/rest/api/storageservices/setting-timeouts-for-blob-service-operations)
/// or [Queue Storage](https://learn.microsoft.com/en-us/rest/api/storageservices/setting-timeouts-for-queue-service-operations),
/// never elapses and changes nothing. Neither page says how another value is answered.
pub(super) fn modeled_timeout(query: &Query) -> bool {
    query
        .get("timeout")
        .is_none_or(|value| value.parse::<u64>().is_ok_and(|seconds| seconds > 0))
}

/// The XML declaration that starts each body.
pub(super) const DECLARATION: &str = r#"<?xml version="1.0" encoding="utf-8"?>"#;

/// The integer value of the query parameter `name`, or its refusal: one outside `range`, or one
/// that isn't an integer, as the
/// [common error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/common-rest-api-error-codes)
/// name them.
pub(super) fn integer(
    name: &str,
    value: &str,
    range: RangeInclusive<u64>,
) -> Result<u64, Response> {
    let named = || {
        vec![
            ("QueryParameterName", name.to_owned()),
            ("QueryParameterValue", value.to_owned()),
        ]
    };
    match value.parse::<i128>() {
        Ok(number) => match u64::try_from(number) {
            Ok(number) if range.contains(&number) => Ok(number),
            _ => Err(explained(
                error(
                    StatusCode::BAD_REQUEST,
                    "OutOfRangeQueryParameterValue",
                    "One of the query parameters specified in the request URI is outside the permissible range.",
                ),
                [
                    named(),
                    vec![
                        ("MinimumAllowed", range.start().to_string()),
                        ("MaximumAllowed", range.end().to_string()),
                    ],
                ]
                .concat(),
            )),
        },
        Err(_) => Err(explained(invalid_query_value(), named())),
    }
}

/// The refusal of a query parameter's value, before [`explained`] names the parameter.
pub(super) fn invalid_query_value() -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "InvalidQueryParameterValue",
        "Value for one of the query parameters specified in the request URI is invalid.",
    )
}

/// Adds the elements that follow the message in an error's body, such as the name and the value
/// of a refused query parameter.
pub(super) fn explained(mut response: Response, elements: Vec<(&'static str, String)>) -> Response {
    if let Some(failure) = response.extensions_mut().get_mut::<Failure>() {
        failure.elements = elements;
    }
    response
}

pub(super) fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

pub(super) fn metadata(headers: &HeaderMap) -> Option<Metadata> {
    headers
        .keys()
        .filter_map(|name| {
            let suffix = name.as_str().strip_prefix("x-ms-meta-")?;
            let mut bytes = suffix.bytes();
            let valid = bytes
                .next()
                .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
                && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
            Some(valid.then(|| (suffix.to_owned(), headers[name].clone())))
        })
        .collect()
}

pub(super) fn message_text(body: &[u8]) -> Option<String> {
    let xml = roxmltree::Document::parse(std::str::from_utf8(body).ok()?).ok()?;
    let root = xml.root_element();
    if !root.has_tag_name("QueueMessage") {
        return None;
    }
    let text = root
        .children()
        .find(|node| node.has_tag_name("MessageText"))?;
    if text.children().any(|node| node.is_element()) {
        return None;
    }
    Some(
        text.children()
            .filter(roxmltree::Node::is_text)
            .filter_map(|node| node.text())
            .collect(),
    )
}

pub(super) fn element(xml: &mut String, name: &str, value: &str) {
    let _ = write!(xml, "<{name}>");
    escape(xml, value);
    let _ = write!(xml, "</{name}>");
}

/// Writes an element whose text keeps its quotation marks and apostrophes, as Azure writes an
/// `ETag` and an error's message.
pub(super) fn text_element(xml: &mut String, name: &str, value: &str) {
    let _ = write!(xml, "<{name}>");
    for ch in value.chars() {
        match ch {
            '"' | '\'' => xml.push(ch),
            _ => escape(xml, ch.encode_utf8(&mut [0; 4])),
        }
    }
    let _ = write!(xml, "</{name}>");
}

/// Writes `value` to `xml` as element text or a quoted attribute value. A character that XML 1.0
/// can't hold, which a request can send in percent-encoding, becomes U+FFFD, so a client can read
/// the answer.
pub(super) fn escape(xml: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '&' => xml.push_str("&amp;"),
            '<' => xml.push_str("&lt;"),
            '>' => xml.push_str("&gt;"),
            '"' => xml.push_str("&quot;"),
            '\'' => xml.push_str("&apos;"),
            '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {
                xml.push(char::REPLACEMENT_CHARACTER);
            }
            _ => xml.push(ch),
        }
    }
}

pub(super) fn empty(status: StatusCode) -> Response {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = status;
    response
}

pub(super) fn xml(status: StatusCode, xml: String) -> Response {
    let mut response = empty(status);
    *response.body_mut() = Bytes::from(xml);
    response
        .headers_mut()
        .insert("content-type", HeaderValue::from_static("application/xml"));
    response
}

/// What an error response says, kept with the response for a listener that writes the body in
/// its service's own form.
#[derive(Clone)]
pub(super) struct Failure {
    pub(super) code: &'static str,
    pub(super) message: String,
    /// The elements that follow the message, each with its text.
    pub(super) elements: Vec<(&'static str, String)>,
    /// The text of `AuthenticationErrorDetail`, which a refused signature has.
    pub(super) detail: Option<String>,
}

/// The `Server` header of the front end, which answers a refused signature before the service
/// sees the request.
const FRONT_END: &str = "Microsoft-HTTPAPI/2.0";

/// Completes an answer as Azure sends it, after the response has its `x-ms-request-id`: the
/// `Server` header, which is `server` from the service, and an error body with the request's ID and
/// the service's time. A refused signature, the one failure with a detail, names no
/// service version and doesn't return the client's request ID. An error answer to HEAD has no body.
pub(super) fn finish(call: &Call<'_>, response: &mut Response, server: &str, now: SystemTime) {
    let head = call.request.method() == Method::HEAD;
    let Some(failure) = response.extensions().get::<Failure>().cloned() else {
        set_header(response, "server", server);
        return;
    };
    if failure.detail.is_some() {
        set_header(response, "server", FRONT_END);
        response.headers_mut().remove("x-ms-version");
        response.headers_mut().remove("x-ms-client-request-id");
    } else {
        set_header(response, "server", server);
    }
    // Azure answers HEAD with `Transfer-Encoding: chunked`, which the HTTP library doesn't
    // write for a response without a body.
    if head {
        return;
    }
    let id = header(response.headers(), "x-ms-request-id").to_owned();
    let mut body = format!("\u{feff}{DECLARATION}<Error>");
    element(&mut body, "Code", failure.code);
    let message = format!(
        "{}\nRequestId:{id}\nTime:{}",
        failure.message,
        timestamp(now)
    );
    text_element(&mut body, "Message", &message);
    for (name, text) in &failure.elements {
        text_element(&mut body, name, text);
    }
    if let Some(detail) = &failure.detail {
        text_element(&mut body, "AuthenticationErrorDetail", detail);
    }
    body.push_str("</Error>");
    *response.body_mut() = Bytes::from(body);
}

/// A list, which Azure starts with a byte order mark and sends in chunks, without a length.
pub(super) fn listing(status: StatusCode, body: &str) -> Response {
    let mut response = xml(status, format!("\u{feff}{body}"));
    set_header(&mut response, "transfer-encoding", "chunked");
    response
}

/// A list's items inside `name`, or an empty `name` element as Azure writes a list without items.
pub(super) fn group(name: &str, items: &str) -> String {
    if items.is_empty() {
        format!("<{name} />")
    } else {
        format!("<{name}>{items}</{name}>")
    }
}

/// The time as an error message gives it, such as `2026-01-02T03:04:05.0000000Z`.
pub(super) fn timestamp(time: SystemTime) -> String {
    let time = time::OffsetDateTime::from(time);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:07}Z",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second(),
        time.nanosecond() / 100
    )
}

/// The address of the account's service at `host` as the client called it, for the
/// `ServiceEndpoint` of a list: the listener's scheme, and the authority of an absolute-form
/// target, or else the request's `Host`. A request with neither gets the listener's own address.
pub(super) fn service_endpoint(call: &Call<'_>, host: Host, account: &str) -> String {
    let origin = call.origins.get(host).unwrap_or_default();
    let authority = match call.request.uri().authority() {
        Some(authority) => authority.as_str(),
        None => header(call.request.headers(), "host"),
    };
    let address = match origin.split_once("://") {
        Some((scheme, _)) if !authority.is_empty() => format!("{scheme}://{authority}/"),
        _ => origin.to_owned(),
    };
    let mut text = String::new();
    escape(&mut text, &format!("{address}{account}/"));
    text
}

pub(super) fn error(status: StatusCode, code: &'static str, message: &str) -> Response {
    let mut body = "<Error>".to_owned();
    element(&mut body, "Code", code);
    element(&mut body, "Message", message);
    body.push_str("</Error>");
    let mut response = xml(status, body);
    response
        .headers_mut()
        .insert("x-ms-error-code", HeaderValue::from_static(code));
    response.extensions_mut().insert(Failure {
        code,
        message: message.to_owned(),
        elements: Vec::new(),
        detail: None,
    });
    response
}

pub(super) fn set_header(response: &mut Response, name: &'static str, value: &str) {
    response.headers_mut().insert(
        HeaderName::from_static(name),
        HeaderValue::from_str(value).expect("a Storage response header"),
    );
}

/// Writes each metadata entry as an `x-ms-meta-<name>` response header.
pub(super) fn set_metadata(response: &mut Response, metadata: &Metadata) {
    for (name, value) in metadata {
        let name = HeaderName::from_bytes(format!("x-ms-meta-{name}").as_bytes())
            .expect("metadata names were validated");
        response.headers_mut().insert(name, value.clone());
    }
}

/// Whether `name` follows the naming rules that queues and
/// [containers](https://learn.microsoft.com/en-us/rest/api/storageservices/naming-and-referencing-containers--blobs--and-metadata#container-names)
/// share: 3 to 63 lowercase letters, digits, and hyphens, with each hyphen between two letters or
/// digits.
pub(super) fn valid_name(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Answers a request the listener doesn't emulate, naming it by its method and path only, because
/// query values such as a pop receipt are secrets.
pub(super) fn not_modeled(service: &str, request: &Request) -> Response {
    error(
        StatusCode::NOT_IMPLEMENTED,
        "NotImplemented",
        &format!(
            "Azure Double doesn't emulate the {service} request {} {}.",
            request.method(),
            request.uri().path()
        ),
    )
}
