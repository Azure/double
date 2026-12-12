//! Microsoft Entra ID authority endpoints used by local authentication tests.

use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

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
    sequence: AtomicU64,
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
    state: Arc<State>,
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
            DISCOVERY => Self::discovery(call),
            KEYS => json_response(StatusCode::OK, &json!({"keys": [jwk()]})),
            AUTHORIZE => self.authorize(call),
            TOKEN => Self::token(call),
            LOGOUT => Self::logout(call),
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
    fn discovery(call: &Call<'_>) -> Response {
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
            &json!({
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
        let sequence = self.state.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let scopes = query
            .get("scope")
            .map(|v| v.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
            .unwrap_or_default();
        let code = authorization_code(
            sequence,
            &client_id,
            &redirect_uri,
            query.get("code_challenge"),
            &scopes,
        );
        let mut location = format!("{redirect_uri}?code={}", percent_encode(&code));
        if let Some(value) = query.get("state") {
            location.push_str("&state=");
            location.push_str(value);
        }
        redirect(&location)
    }

    fn token(call: &Call<'_>) -> Response {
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
        let Some(code) = parse_authorization_code(code_value) else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_grant",
                "The authorization code is invalid.",
            );
        };
        let verifier_matches = code.challenge.as_deref().is_none_or(|challenge| {
            values
                .get("code_verifier")
                .is_some_and(|verifier| pkce_challenge(verifier) == challenge)
        });
        if values.get("client_id") != Some(&code.client_id)
            || values.get("redirect_uri") != Some(&code.redirect_uri)
            || !verifier_matches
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

    fn logout(call: &Call<'_>) -> Response {
        let query = form(call.request.uri().query().unwrap_or_default());
        query.get("post_logout_redirect_uri").cloned().map_or_else(
            || Response::new(Bytes::new()),
            |location| redirect(&location),
        )
    }
}

fn token_response(scopes: &[&str]) -> Response {
    let mut body = json!({
        "token_type": "Bearer",
        "access_token": "access-token",
        "expires_in": 3600,
        "scope": scopes.join(" ")
    });
    if scopes.contains(&"openid") {
        body["id_token"] = Value::String("eyJhbGciOiJub25lIn0.eyJpc3MiOiJsb2NhbCJ9.".to_owned());
    }
    if scopes.contains(&"offline_access") {
        body["refresh_token"] = Value::String("refresh-token".to_owned());
    }
    json_response(StatusCode::OK, &body)
}

fn jwk() -> Value {
    json!({"kty": "RSA", "use": "sig", "kid": "local-signing-key", "n": "AA", "e": "AQAB"})
}

fn form(input: &str) -> HashMap<String, String> {
    input
        .split('&')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            Some((percent_decode(key), percent_decode(value)))
        })
        .collect()
}

fn pkce_challenge(verifier: &str) -> String {
    base64_url(&sha256(verifier.as_bytes()))
}

fn base64_url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        output.push(ALPHABET[(first >> 2) as usize] as char);
        output.push(
            ALPHABET
                [((first & 0x03) << 4 | chunk.get(1).copied().unwrap_or_default() >> 4) as usize]
                as char,
        );
        if let Some(second) = chunk.get(1) {
            output.push(
                ALPHABET[((second & 0x0f) << 2 | chunk.get(2).copied().unwrap_or_default() >> 6)
                    as usize] as char,
            );
        }
        if let Some(third) = chunk.get(2) {
            output.push(ALPHABET[(third & 0x3f) as usize] as char);
        }
    }
    output
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' if index + 2 < bytes.len() => {
                let high = hex(bytes[index + 1]);
                let low = hex(bytes[index + 2]);
                if let (Some(high), Some(low)) = (high, low) {
                    decoded.push(high << 4 | low);
                    index += 2;
                } else {
                    decoded.push(bytes[index]);
                }
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn percent_encode(input: &str) -> String {
    input
        .bytes()
        .flat_map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                vec![byte as char]
            }
            byte => format!("%{byte:02X}").chars().collect(),
        })
        .collect()
}

fn authorization_code(
    sequence: u64,
    client_id: &str,
    redirect_uri: &str,
    challenge: Option<&String>,
    scopes: &[String],
) -> String {
    [
        sequence.to_string(),
        client_id.to_owned(),
        redirect_uri.to_owned(),
        challenge.cloned().unwrap_or_default(),
        scopes.join(" "),
    ]
    .iter()
    .map(|value| percent_encode(value))
    .collect::<Vec<_>>()
    .join("~")
}

fn parse_authorization_code(value: &str) -> Option<Code> {
    let fields = value.split('~').map(percent_decode).collect::<Vec<_>>();
    if fields.len() != 5 || fields[0].parse::<u64>().is_err() {
        return None;
    }
    Some(Code {
        client_id: fields[1].clone(),
        redirect_uri: fields[2].clone(),
        challenge: (!fields[3].is_empty()).then(|| fields[3].clone()),
        scopes: fields[4].split_whitespace().map(str::to_owned).collect(),
    })
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[expect(
    clippy::unreadable_literal,
    reason = "SHA-256 constants follow the published hexadecimal notation"
)]
fn sha256(input: &[u8]) -> [u8; 32] {
    const INITIAL: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const ROUND: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let bit_length = (input.len() as u64) * 8;
    let mut message = input.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    let mut state = INITIAL;
    for block in message.as_chunks::<64>().0 {
        let mut words = [0_u32; 64];
        for (index, word) in words[..16].iter_mut().enumerate() {
            *word = u32::from_be_bytes(block[index * 4..index * 4 + 4].try_into().expect("word"));
        }
        for index in 16..64 {
            let s0 = words[index - 15].rotate_right(7)
                ^ words[index - 15].rotate_right(18)
                ^ (words[index - 15] >> 3);
            let s1 = words[index - 2].rotate_right(17)
                ^ words[index - 2].rotate_right(19)
                ^ (words[index - 2] >> 10);
            words[index] = words[index - 16]
                .wrapping_add(s0)
                .wrapping_add(words[index - 7])
                .wrapping_add(s1);
        }
        let [
            mut hash_a,
            mut hash_b,
            mut hash_c,
            mut hash_d,
            mut hash_e,
            mut hash_f,
            mut hash_g,
            mut hash_h,
        ] = state;
        for index in 0..64 {
            let s1 = hash_e.rotate_right(6) ^ hash_e.rotate_right(11) ^ hash_e.rotate_right(25);
            let choice = (hash_e & hash_f) ^ (!hash_e & hash_g);
            let temp1 = hash_h
                .wrapping_add(s1)
                .wrapping_add(choice)
                .wrapping_add(ROUND[index])
                .wrapping_add(words[index]);
            let s0 = hash_a.rotate_right(2) ^ hash_a.rotate_right(13) ^ hash_a.rotate_right(22);
            let majority = (hash_a & hash_b) ^ (hash_a & hash_c) ^ (hash_b & hash_c);
            let temp2 = s0.wrapping_add(majority);
            hash_h = hash_g;
            hash_g = hash_f;
            hash_f = hash_e;
            hash_e = hash_d.wrapping_add(temp1);
            hash_d = hash_c;
            hash_c = hash_b;
            hash_b = hash_a;
            hash_a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(hash_a);
        state[1] = state[1].wrapping_add(hash_b);
        state[2] = state[2].wrapping_add(hash_c);
        state[3] = state[3].wrapping_add(hash_d);
        state[4] = state[4].wrapping_add(hash_e);
        state[5] = state[5].wrapping_add(hash_f);
        state[6] = state[6].wrapping_add(hash_g);
        state[7] = state[7].wrapping_add(hash_h);
    }
    let mut digest = [0_u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

fn redirect(location: &str) -> Response {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = StatusCode::FOUND;
    response.headers_mut().insert(
        LOCATION,
        HeaderValue::from_str(location).expect("redirect URI is header text"),
    );
    response
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = Response::new(Bytes::from(body.to_string()));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    json_response(
        status,
        &json!({"error": code, "error_description": message}),
    )
}

#[cfg(test)]
mod tests {
    use super::{Entra, Provider, pkce_challenge};
    use azure_double_provider::http::{Method, Request as HttpRequest};
    use azure_double_provider::{Bytes, Call, Host, Origins, Request};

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

    #[test]
    fn authorization_code_requires_the_original_pkce_verifier() {
        let provider = Entra::new();
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        let authorize: Request = HttpRequest::builder()
            .method(Method::GET)
            .uri(format!(
                "/tenant/oauth2/v2.0/authorize?client_id=client&redirect_uri=http%3A%2F%2F127.0.0.1%2Fcallback&response_type=code&code_challenge={challenge}&code_challenge_method=S256"
            ))
            .body(Bytes::default())
            .expect("request builds");
        let origins = Origins::default();
        let response = provider.handle(&Call {
            route: "authorize",
            params: &[("tenant", "tenant".to_owned())],
            request: &authorize,
            origins: &origins,
        });
        let location = response.headers().get("location").expect("redirect");
        let code = location
            .to_str()
            .expect("location text")
            .split("code=")
            .nth(1)
            .expect("code")
            .to_owned();
        let token: Request = HttpRequest::builder()
            .method(Method::POST)
            .uri("/tenant/oauth2/v2.0/token")
            .body(
                format!(
                    "grant_type=authorization_code&client_id=client&redirect_uri=http%3A%2F%2F127.0.0.1%2Fcallback&code={code}&code_verifier=wrong"
                )
                .into(),
            )
            .expect("request builds");
        let response = provider.handle(&Call {
            route: "token",
            params: &[("tenant", "tenant".to_owned())],
            request: &token,
            origins: &origins,
        });
        assert_eq!(response.status(), 400);
        assert!(String::from_utf8_lossy(response.body()).contains("invalid_grant"));
    }

    #[test]
    fn pkce_uses_the_rfc_7636_sha256_vector() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
