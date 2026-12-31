//! The responses the authority writes: protocol errors, JSON and HTML bodies, the local sign-in
//! form, and the authorization responses that carry a code or a refusal.

use std::collections::HashMap;

use azure_double_ambient::Sequence;
use azure_double_provider::{
    Bytes, Response,
    http::{
        StatusCode,
        header::{CONTENT_TYPE, LOCATION},
    },
};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{
    protocol::{encode, html},
    value,
};

pub(super) fn timestamp(now: u64) -> Result<String, String> {
    OffsetDateTime::from_unix_timestamp(i64::try_from(now).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?
        .format(&Rfc3339)
        .map_err(|error| error.to_string())
}

/// A protocol error whose `error_codes` are the ones the error code alone implies.
pub(super) fn error(code: &str, message: &str, now: u64) -> Response {
    let codes: &[u32] = match code {
        "invalid_client" => &[7_000_215],
        "invalid_scope" => &[70_011],
        _ => &[],
    };
    coded_error(code, message, codes, now)
}

/// The error code reference's description of AADSTS700016
/// (<https://learn.microsoft.com/entra/identity-platform/reference-error-codes>).
const NOT_FOUND: &str = "The application wasn't found in the directory/tenant. This can happen if \
    the application has not been installed by the administrator of the tenant or consented to by \
    any user in the tenant. You might have misconfigured the identifier value for the application \
    or sent your authentication request to the wrong tenant.";

/// The token endpoint's refusal of a `client_id` the tenant doesn't hold: AADSTS900144 when the
/// request names no client, and AADSTS700016, `unauthorized_client`, when no application or
/// service principal there carries it. RFC 6749 section 5.2 answers both with HTTP 400.
pub(super) fn unknown_client(client: &str, now: u64) -> Response {
    if client.is_empty() {
        return coded_error(
            "invalid_request",
            "The request body must contain the following parameter: 'client_id'.",
            &[900_144],
            now,
        );
    }
    coded_error("unauthorized_client", NOT_FOUND, &[700_016], now)
}

/// A protocol error carrying the AADSTS numbers in `codes`, from the error code reference.
pub(super) fn coded_error(code: &str, message: &str, codes: &[u32], now: u64) -> Response {
    let status = if code == "invalid_client" {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::BAD_REQUEST
    };
    let body = json!({
        "error":code,"error_description":message,"error_codes":codes,
        "timestamp":timestamp(now).expect("the service clock is representable"),
    });
    let mut response = json_response(status, &body);
    response.extensions_mut().insert(Undiagnosed(status, body));
    response
}

/// A protocol error that [`diagnose`] has yet to give its `trace_id` and `correlation_id`.
#[derive(Clone)]
struct Undiagnosed(StatusCode, Value);

/// Gives a protocol error its `trace_id` and `correlation_id` from `ids`. Errors are written
/// without the authority in hand, so it adds them to each response it returns.
pub(super) fn diagnose(response: &mut Response, ids: &Sequence) {
    let Some(Undiagnosed(status, mut body)) = response.extensions_mut().remove() else {
        return;
    };
    body["trace_id"] = ids.next_guid().to_string().into();
    body["correlation_id"] = ids.next_guid().to_string().into();
    *response = json_response(status, &body);
}

pub(super) fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = azure_double_provider::response::json(status, body);
    response.headers_mut().insert(
        "cache-control",
        "no-store".parse().expect("static cache policy"),
    );
    response
}

pub(super) fn html_response(body: String) -> Response {
    let mut response = Response::new(Bytes::from(body));
    response
        .headers_mut()
        .insert("cache-control", "no-store".parse().expect("static policy"));
    response.headers_mut().insert(
        "referrer-policy",
        "no-referrer".parse().expect("static policy"),
    );
    response.headers_mut().insert(
        CONTENT_TYPE,
        "text/html; charset=utf-8".parse().expect("static type"),
    );
    response
}

pub(super) fn append(uri: &str, name: &str, value: &str) -> String {
    format!(
        "{uri}{}{name}={}",
        if uri.contains('?') { "&" } else { "?" },
        encode(value)
    )
}

pub(super) fn code_response(
    query: &HashMap<String, String>,
    callback: &str,
    code: &str,
    client_info: Option<&str>,
) -> Result<Response, String> {
    authorization_response(
        query,
        callback,
        &[
            ("code", Some(code)),
            ("state", query.get("state").map(String::as_str)),
            ("client_info", client_info),
        ],
    )
}

/// Refuses an authorization request through its registered redirect URI, so the application
/// reads `error`, `error_description` and the request's `state`.
///
/// RFC 6749 section 4.1.2.1 informs the client through the redirection URI once that URI and the
/// client are valid, and OAuth 2.0 Multiple Response Types sections 2.2, 3 and 5 return errors in
/// the response mode a success would use. The caller has already refused, on the authority's own
/// origin, a response mode the authority doesn't implement and a response type whose default
/// response mode is the fragment. The "Error response" section
/// of Microsoft Learn's authorization code flow
/// (<https://learn.microsoft.com/entra/identity-platform/v2-oauth2-auth-code-flow#error-response>)
/// says error responses may also be sent to the `redirect_uri`.
pub(super) fn error_response(
    query: &HashMap<String, String>,
    code: &str,
    message: &str,
) -> Result<Response, String> {
    authorization_response(
        query,
        value(query, "redirect_uri"),
        &[
            ("error", Some(code)),
            ("error_description", Some(message)),
            ("state", query.get("state").map(String::as_str)),
        ],
    )
}

/// The authorization response that returns `fields` to `callback`: an auto-submitting form that
/// posts them, as OAuth 2.0 Form Post Response Mode section 2 defines, for `form_post`, and
/// otherwise a redirect that adds them to the callback's query.
fn authorization_response(
    query: &HashMap<String, String>,
    callback: &str,
    fields: &[(&str, Option<&str>)],
) -> Result<Response, String> {
    let fields = fields
        .iter()
        .filter_map(|&(name, value)| Some((name, value?)));
    if value(query, "response_mode") == "form_post" {
        let inputs: Vec<String> = fields
            .map(|(name, value)| {
                format!(
                    "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
                    html(value)
                )
            })
            .collect();
        Ok(html_response(format!(
            "<!doctype html><html lang=\"en\"><title>Continue sign-in</title><form method=\"post\" action=\"{}\">{}<button id=\"continue\" type=\"submit\">Continue</button></form><script>document.forms[0].submit()</script></html>",
            html(callback),
            inputs.concat()
        )))
    } else {
        redirect(
            &fields.fold(callback.to_owned(), |location, (name, value)| {
                append(&location, name, value)
            }),
        )
    }
}

pub(super) fn redirect(location: &str) -> Result<Response, String> {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = StatusCode::FOUND;
    response.headers_mut().insert(
        LOCATION,
        location.parse().map_err(
            |error: azure_double_provider::http::header::InvalidHeaderValue| error.to_string(),
        )?,
    );
    Ok(response)
}
