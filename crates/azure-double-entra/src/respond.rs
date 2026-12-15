//! The responses the authority writes: protocol errors, JSON and HTML bodies, the local sign-in
//! form, and the authorization response that carries a code.

use std::collections::HashMap;

use azure_double_provider::{
    Bytes, Response,
    http::{
        StatusCode,
        header::{CONTENT_TYPE, LOCATION},
    },
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::rand::{SecureRandom as _, SystemRandom};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{
    protocol::{encode, html},
    value,
};

/// A random, URL-safe value for codes, refresh tokens and session cookies.
pub(super) fn opaque() -> Result<String, String> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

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
    json_response(
        status,
        &json!({
            "error":code,"error_description":message,"error_codes":codes,
            "timestamp":timestamp(now).expect("the service clock is representable"),
            "trace_id":diagnostic_id(),"correlation_id":diagnostic_id()
        }),
    )
}

pub(super) fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = Response::new(Bytes::from(body.to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        "application/json".parse().expect("static type"),
    );
    response.headers_mut().insert(
        "cache-control",
        "no-store".parse().expect("static cache policy"),
    );
    response
}

fn html_response(body: String) -> Response {
    let mut response = Response::new(Bytes::from(body));
    response.headers_mut().insert(
        CONTENT_TYPE,
        "text/html; charset=utf-8".parse().expect("static type"),
    );
    response
}

fn diagnostic_id() -> String {
    let mut random = azure_double_ambient::Randomness::new();
    random.next_guid().to_string()
}

pub(super) fn sign_in_form(uri: &str) -> Response {
    let action = html(uri);
    html_response(format!(
        "<!doctype html><html lang=\"en\"><title>Local test sign-in</title><form method=\"post\" action=\"{action}\"><label for=\"username\">Test user name</label><input id=\"username\" name=\"username\" autocomplete=\"username\" required><label for=\"password\">Test password</label><input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required><button id=\"submit\" type=\"submit\">Sign in</button></form></html>"
    ))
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
    if value(query, "response_mode") == "form_post" {
        let hidden = |name: &str, value: &str| {
            format!(
                "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
                html(value)
            )
        };
        let mut fields = hidden("code", code);
        if let Some(state) = query.get("state") {
            fields.push_str(&hidden("state", state));
        }
        if let Some(info) = client_info {
            fields.push_str(&hidden("client_info", info));
        }
        Ok(html_response(format!(
            "<!doctype html><html lang=\"en\"><title>Continue sign-in</title><form method=\"post\" action=\"{}\">{fields}<button id=\"continue\" type=\"submit\">Continue</button></form><script>document.forms[0].submit()</script></html>",
            html(callback)
        )))
    } else {
        let mut location = append(callback, "code", code);
        if let Some(state) = query.get("state") {
            location = append(&location, "state", state);
        }
        if let Some(info) = client_info {
            location = append(&location, "client_info", info);
        }
        redirect(&location)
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
