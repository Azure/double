//! Microsoft Entra ID authority endpoints used by local authentication tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use azure_double_provider::http::header::{CONTENT_TYPE, HeaderValue, LOCATION};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{Bytes, Call, Provider, Response, Route};
use serde_json::{Value, json};

mod directory;
pub use directory::{DirectoryRead, KeyCredential, TenantRead};

const DISCOVERY: &str = "discovery";
const KEYS: &str = "keys";
const AUTHORIZE: &str = "authorize";
const TOKEN: &str = "token";
const LOGOUT: &str = "logout";

#[derive(Debug, Default)]
struct State {
    codes: HashMap<String, Code>,
    sequence: u64,
}

#[derive(Debug)]
struct Code {
    client_id: String,
    redirect_uri: String,
    challenge: Option<String>,
    scopes: Vec<String>,
}

/// A local Microsoft Entra ID v2.0 authority.
#[derive(Debug, Default)]
pub struct Entra {
    state: Arc<Mutex<State>>,
}

impl Entra {
    /// Creates an authority with isolated in-memory authorization state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl Provider for Entra {
    fn routes(&self) -> Vec<Route> {
        vec![
            route(
                Method::GET,
                DISCOVERY,
                "/{tenant}/v2.0/.well-known/openid-configuration",
            ),
            route(Method::GET, KEYS, "/{tenant}/discovery/v2.0/keys"),
            route(Method::GET, AUTHORIZE, "/{tenant}/oauth2/v2.0/authorize"),
            route(Method::POST, TOKEN, "/{tenant}/oauth2/v2.0/token"),
            route(Method::GET, LOGOUT, "/{tenant}/oauth2/v2.0/logout"),
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        match call.route {
            DISCOVERY => self.discovery(call),
            KEYS => json_response(StatusCode::OK, json!({"keys": [jwk()]})),
            AUTHORIZE => self.authorize(call),
            TOKEN => self.token(call),
            LOGOUT => self.logout(call),
            _ => error(
                StatusCode::NOT_FOUND,
                "UnsupportedRoute",
                "The route is not supported.",
            ),
        }
    }
}

fn route(method: Method, id: &'static str, path: &'static str) -> Route {
    Route {
        id,
        host: azure_double_provider::Host::Authority,
        method,
        path,
    }
}

impl Entra {
    fn discovery(&self, call: &Call<'_>) -> Response {
        let tenant = call.param("tenant").expect("the route captures tenant");
        let Some(origin) = call.origins.get(azure_double_provider::Host::Authority) else {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "MissingAuthority",
                "The authority origin is unavailable.",
            );
        };
        let root = format!("{origin}{tenant}/v2.0");
        json_response(
            StatusCode::OK,
            json!({
                "issuer": root,
                "authorization_endpoint": format!("{origin}{tenant}/oauth2/v2.0/authorize"),
                "token_endpoint": format!("{origin}{tenant}/oauth2/v2.0/token"),
                "jwks_uri": format!("{origin}{tenant}/discovery/v2.0/keys"),
                "end_session_endpoint": format!("{origin}{tenant}/oauth2/v2.0/logout")
            }),
        )
    }

    fn authorize(&self, call: &Call<'_>) -> Response {
        let query = form(call.request.uri().query().unwrap_or_default());
        let Some(client_id) = query.get("client_id").cloned() else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "client_id is required.",
            );
        };
        let Some(redirect_uri) = query.get("redirect_uri").cloned() else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "redirect_uri is required.",
            );
        };
        let mut state = self.state.lock().expect("authority state is not poisoned");
        state.sequence += 1;
        let code = format!("code-{}", state.sequence);
        state.codes.insert(
            code.clone(),
            Code {
                client_id,
                redirect_uri: redirect_uri.clone(),
                challenge: query.get("code_challenge").cloned(),
                scopes: query
                    .get("scope")
                    .map(|v| v.split_whitespace().map(str::to_owned).collect())
                    .unwrap_or_default(),
            },
        );
        let mut location = format!("{redirect_uri}?code={code}");
        if let Some(value) = query.get("state") {
            location.push_str("&state=");
            location.push_str(value);
        }
        redirect(location)
    }

    fn token(&self, call: &Call<'_>) -> Response {
        let values = form(std::str::from_utf8(call.request.body()).unwrap_or_default());
        if values.get("grant_type").map(String::as_str) == Some("client_credentials") {
            return if values.get("client_secret").map(String::as_str) == Some("secret") {
                token_response(&[])
            } else {
                let mut response = error(
                    StatusCode::UNAUTHORIZED,
                    "invalid_client",
                    "The client secret is invalid.",
                );
                if let Ok(value) = HeaderValue::from_str("7000215") {
                    response.headers_mut().insert("x-ms-error-code", value);
                }
                response
            };
        }
        if values.get("grant_type").map(String::as_str) == Some("refresh_token") {
            return token_response(&["openid", "offline_access"]);
        }

        if values.get("grant_type").map(String::as_str) != Some("authorization_code") {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_grant",
                "The grant_type is not supported.",
            );
        }
        let Some(code_value) = values.get("code") else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_grant",
                "The authorization code is required.",
            );
        };
        let Some(code) = self
            .state
            .lock()
            .expect("authority state is not poisoned")
            .codes
            .remove(code_value)
        else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_grant",
                "The authorization code is invalid.",
            );
        };
        if values.get("client_id") != Some(&code.client_id)
            || values.get("redirect_uri") != Some(&code.redirect_uri)
            || code.challenge.as_deref()
                != values
                    .get("code_verifier")
                    .map(|_| code.challenge.as_deref().unwrap_or_default())
        {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_grant",
                "The authorization code binding is invalid.",
            );
        }
        let scopes = code.scopes.iter().map(String::as_str).collect::<Vec<_>>();
        token_response(&scopes)
    }

    fn logout(&self, call: &Call<'_>) -> Response {
        let query = form(call.request.uri().query().unwrap_or_default());
        query
            .get("post_logout_redirect_uri")
            .cloned()
            .map_or_else(|| Response::new(Bytes::new()), redirect)
    }
}

fn token_response(scopes: &[&str]) -> Response {
    let mut body = json!({
        "token_type": "Bearer",
        "access_token": "access-token",
        "expires_in": 3600,
        "scope": scopes.join(" ")
    });
    if scopes.iter().any(|scope| *scope == "openid") {
        body["id_token"] = Value::String("eyJhbGciOiJub25lIn0.eyJpc3MiOiJsb2NhbCJ9.".to_owned());
    }
    if scopes.iter().any(|scope| *scope == "offline_access") {
        body["refresh_token"] = Value::String("refresh-token".to_owned());
    }
    json_response(StatusCode::OK, body)
}

fn jwk() -> Value {
    json!({"kty": "RSA", "use": "sig", "kid": "local-signing-key", "n": "AA", "e": "AQAB"})
}

fn form(input: &str) -> HashMap<String, String> {
    input
        .split('&')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            Some((key.to_owned(), value.to_owned()))
        })
        .collect()
}

fn redirect(location: String) -> Response {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = StatusCode::FOUND;
    response.headers_mut().insert(
        LOCATION,
        HeaderValue::from_str(&location).expect("redirect URI is header text"),
    );
    response
}

fn json_response(status: StatusCode, body: Value) -> Response {
    let mut response = Response::new(Bytes::from(body.to_string()));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    json_response(status, json!({"error": code, "error_description": message}))
}

#[cfg(test)]
mod tests {
    use super::{Entra, Provider};
    use azure_double_provider::http::{Method, Request as HttpRequest};
    use azure_double_provider::{Call, Host, Origins, Request};

    fn call(
        provider: &Entra,
        route: &'static str,
        uri: &'static str,
        body: &'static [u8],
    ) -> azure_double_provider::Response {
        let request: Request = HttpRequest::builder()
            .method(Method::GET)
            .uri(uri)
            .body(body.into())
            .expect("request builds");
        let origins = Origins::new(vec![(Host::Authority, "http://127.0.0.1:7402/".to_owned())]);
        provider.handle(&Call {
            route,
            params: &[("tenant", "tenant".to_owned())],
            request: &request,
            origins: &origins,
        })
    }

    #[test]
    fn discovery_advertises_local_endpoints() {
        let response = call(
            &Entra::new(),
            "discovery",
            "/tenant/v2.0/.well-known/openid-configuration",
            b"",
        );
        assert_eq!(response.status(), 200);
        let body: serde_json::Value = serde_json::from_slice(response.body()).expect("JSON");
        assert_eq!(body["issuer"], "http://127.0.0.1:7402/tenant/v2.0");
        assert!(
            body["jwks_uri"]
                .as_str()
                .expect("JWKS URI")
                .starts_with("http://127.0.0.1:7402/")
        );
    }

    #[test]
    fn invalid_client_secret_is_rejected() {
        let provider = Entra::new();
        let request: Request = HttpRequest::builder()
            .method(Method::POST)
            .uri("/tenant/oauth2/v2.0/token")
            .body("grant_type=client_credentials&client_secret=wrong".into())
            .expect("request builds");
        let origins = Origins::default();
        let response = provider.handle(&Call {
            route: "token",
            params: &[("tenant", "tenant".to_owned())],
            request: &request,
            origins: &origins,
        });
        assert_eq!(response.status(), 401);
        assert!(String::from_utf8_lossy(response.body()).contains("invalid_client"));
    }
}
