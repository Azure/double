//! Instance discovery, `GET /common/discovery/instance`.
//!
//! MSAL asks this endpoint two questions. Before it uses an authority whose host isn't a Microsoft
//! cloud's, it asks whether the instance is known and where its metadata document is; MSAL
//! for Python 1.39.0 sends api-version 1.0 and a v2.0 authorization endpoint built from the
//! authority's host name without its port (`Authority._initialize_entra_authority` and
//! `_instance_discovery` in `msal/authority.py`), and MSAL.NET sends api-version 1.1 with the
//! port. After a token request fails, MSAL for Python asks for the authority's host aliases with
//! api-version 1.1 and a v1.0 authorization endpoint on its discovery host
//! (`ClientApplication._get_instance_metadata` in `msal/application.py`), raises on any status but
//! success, and reads only `metadata`.

use azure_double_provider::{Call, Host, Response, http::StatusCode};
use serde_json::json;

use super::{
    form,
    respond::{coded_error, error, json_response},
    value,
};

/// The host MSAL for Python 1.39.0 sends instance discovery to, and names in the alias lookup's
/// authorization endpoint, for an authority whose host isn't a Microsoft cloud's
/// (`_get_instance_discovery_host` in `msal/authority.py`).
const WORLD_WIDE: &str = "login.microsoftonline.com";

/// An authority's scheme, host, and port, as an authorization endpoint or an origin names them.
struct Instance<'a> {
    scheme: &'a str,
    host: &'a str,
    port: Option<u16>,
}

impl<'a> Instance<'a> {
    /// Splits `url` into its instance and its path, which starts with `/`.
    fn split(url: &'a str) -> Option<(Self, &'a str)> {
        let (scheme, rest) = url.split_once("://")?;
        let (authority, path) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
        if scheme.is_empty() || authority.contains('@') {
            return None;
        }
        let (host, port) = match authority.rfind(':') {
            Some(at) if !authority[at..].contains(']') => {
                (&authority[..at], Some(authority[at + 1..].parse().ok()?))
            }
            _ => (authority, None),
        };
        (!host.is_empty()).then_some((Self { scheme, host, port }, path))
    }

    /// The port, or the scheme's default when the instance names none.
    fn effective_port(&self) -> Option<u16> {
        self.port.or(match self.scheme {
            scheme if scheme.eq_ignore_ascii_case("https") => Some(443),
            scheme if scheme.eq_ignore_ascii_case("http") => Some(80),
            _ => None,
        })
    }

    /// Whether `requested` names this instance. A requested instance without a port matches,
    /// because MSAL for Python names the authority by its host name alone.
    fn serves(&self, requested: &Instance<'_>) -> bool {
        self.scheme.eq_ignore_ascii_case(requested.scheme)
            && self.host.eq_ignore_ascii_case(requested.host)
            && (requested.port.is_none() || requested.effective_port() == self.effective_port())
    }

    fn is_world_wide(&self) -> bool {
        self.scheme.eq_ignore_ascii_case("https")
            && self.host.eq_ignore_ascii_case(WORLD_WIDE)
            && self.effective_port() == Some(443)
    }
}

/// The tenant an authorization endpoint's path names, and the metadata version its path implies:
/// `/{tenant}/oauth2/v2.0/authorize` for v2.0 and `/{tenant}/oauth2/authorize` for v1.0.
fn tenant(path: &str) -> Option<(&str, &'static str)> {
    let (tenant, version) = match path.strip_suffix("/oauth2/v2.0/authorize") {
        Some(tenant) => (tenant, "/v2.0"),
        None => (path.strip_suffix("/oauth2/authorize")?, ""),
    };
    let tenant = tenant.strip_prefix('/')?;
    let segment = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_');
    (!tenant.is_empty() && tenant.bytes().all(segment)).then_some((tenant, version))
}

/// The error code reference lists AADSTS50050 for a malformed discovery request.
fn malformed(now: u64) -> Response {
    coded_error(
        "invalid_request",
        "The request is malformed.",
        &[50_050],
        now,
    )
}

pub(super) fn discovery(call: &Call<'_>, now: u64) -> Response {
    let fields = form(call.request.uri().query().unwrap_or_default());
    let Some((origin, served)) = call.origins.get(Host::Authority).and_then(|origin| {
        Instance::split(origin)
            .filter(|(_, path)| *path == "/")
            .map(|(served, _)| (origin, served))
    }) else {
        return error("server_error", "The authority origin is unavailable.", now);
    };
    if !matches!(value(&fields, "api-version"), "1.0" | "1.1") {
        return malformed(now);
    }
    let Some((requested, path)) = Instance::split(value(&fields, "authorization_endpoint")) else {
        return malformed(now);
    };
    // The error code reference lists AADSTS50049 for an unknown or invalid instance.
    if !(requested.is_world_wide() || served.serves(&requested)) {
        return coded_error(
            "invalid_instance",
            "Unknown or invalid instance.",
            &[50_049],
            now,
        );
    }
    let Some((tenant, version)) = tenant(path) else {
        return malformed(now);
    };
    let host = served.host;
    // Every address in the response comes from the configured origin, never from the request.
    json_response(
        StatusCode::OK,
        &json!({
            "tenant_discovery_endpoint":
                format!("{origin}{tenant}{version}/.well-known/openid-configuration"),
            "metadata":[{"preferred_network":host,"preferred_cache":host,"aliases":[host]}]
        }),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use azure_double_directory::Directory;
    use azure_double_provider::{Bytes, Call, Gate, Host, Origins, Provider as _, Request, http};
    use serde_json::{Value, json};

    use crate::Entra;

    const TENANT: &str = "8b0d3f1e-2c4a-4e6b-9d7f-1a3c5e7b9d0f";

    /// Asks the authority listening at `origin` for instance discovery with `fields`, in order.
    fn discover(origin: &str, fields: &[(&str, &str)]) -> (u16, Value) {
        let query = fields
            .iter()
            .map(|(name, value)| format!("{name}={}", crate::protocol::encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        let request: Request = http::Request::builder()
            .uri(format!("/common/discovery/instance?{query}"))
            .body(Bytes::new())
            .expect("request builds");
        let origins = Origins::new(vec![(Host::Authority, origin.to_owned())]);
        let response = Entra::new(Arc::new(Directory::new())).handle(&Call::new(
            "instance",
            &[],
            &request,
            &origins,
            &Gate::standard(),
        ));
        let body = serde_json::from_slice(response.body()).expect("JSON body");
        (response.status().as_u16(), body)
    }

    /// MSAL for Python 1.39.0 looks up an authority's aliases after a token request fails
    /// (`ClientApplication._get_instance_metadata` in `msal/application.py`). It names its
    /// discovery host in a v1.0 authorization endpoint, and for any host outside its well-known
    /// list that host is `login.microsoftonline.com` (`_get_instance_discovery_host` in
    /// `msal/authority.py`). It raises on any status but success and reads only `metadata`.
    #[test]
    fn answers_the_alias_lookup_that_msal_for_python_sends() {
        for (origin, host) in [
            ("https://localhost:18443/", "localhost"),
            (
                "https://login.microsoftonline.com/",
                "login.microsoftonline.com",
            ),
            (
                "https://login.microsoftonline.com:18443/",
                "login.microsoftonline.com",
            ),
        ] {
            let (status, body) = discover(
                origin,
                &[
                    ("api-version", "1.1"),
                    (
                        "authorization_endpoint",
                        "https://login.microsoftonline.com/common/oauth2/authorize",
                    ),
                ],
            );
            assert_eq!(status, 200, "{origin}: {body}");
            assert_eq!(
                body["metadata"],
                json!([{"preferred_network":host,"preferred_cache":host,"aliases":[host]}]),
                "{origin}"
            );
            assert_eq!(
                body["tenant_discovery_endpoint"],
                format!("{origin}common/.well-known/openid-configuration"),
                "the v1.0 endpoint names the configured origin's v1.0 metadata"
            );
        }
    }

    /// MSAL for Python 1.39.0 validates an authority outside its well-known hosts with
    /// api-version 1.0 and a v2.0 authorization endpoint built from the authority's host name,
    /// which drops the port (`Authority._initialize_entra_authority` and `_instance_discovery` in
    /// `msal/authority.py`). It then fetches the returned `tenant_discovery_endpoint`, so that
    /// address keeps the listener's port. MSAL.NET 4.90.0 names the port and api-version 1.1.
    #[test]
    fn validates_an_authority_named_with_or_without_its_port() {
        let origin = "https://localhost:18443/";
        let expected = format!("{origin}{TENANT}/v2.0/.well-known/openid-configuration");
        for (version, endpoint) in [
            (
                "1.0",
                format!("https://localhost/{TENANT}/oauth2/v2.0/authorize"),
            ),
            (
                "1.1",
                format!("https://localhost:18443/{TENANT}/oauth2/v2.0/authorize"),
            ),
        ] {
            let (status, body) = discover(
                origin,
                &[
                    ("authorization_endpoint", &endpoint),
                    ("api-version", version),
                ],
            );
            assert_eq!(status, 200, "{endpoint}: {body}");
            assert_eq!(body["tenant_discovery_endpoint"], expected, "{endpoint}");
        }
    }

    /// MSAL for Python 1.39.0 reports `invalid_instance` as an unknown authority
    /// (`msal/authority.py`). The error code reference lists AADSTS50049, "Unknown or invalid
    /// instance". No response address comes from the request.
    #[test]
    fn refuses_an_instance_that_this_authority_does_not_serve() {
        let origin = "https://localhost:18443/";
        for endpoint in [
            format!("https://login.example.org/{TENANT}/oauth2/v2.0/authorize"),
            format!("https://localhost:9443/{TENANT}/oauth2/v2.0/authorize"),
            format!("http://localhost:18443/{TENANT}/oauth2/v2.0/authorize"),
            "http://login.microsoftonline.com/common/oauth2/authorize".to_owned(),
        ] {
            let (status, body) = discover(
                origin,
                &[
                    ("authorization_endpoint", &endpoint),
                    ("api-version", "1.0"),
                ],
            );
            assert_eq!(status, 400, "{endpoint}: {body}");
            assert_eq!(body["error"], "invalid_instance", "{endpoint}");
            assert_eq!(body["error_codes"], json!([50_049]), "{endpoint}");
            assert_eq!(body.get("tenant_discovery_endpoint"), None);
            assert_eq!(body.get("metadata"), None);
        }
    }

    /// The error code reference lists AADSTS50050, "The request is malformed", for discovery.
    #[test]
    fn refuses_a_malformed_discovery_request() {
        let origin = "https://localhost:18443/";
        let valid = format!("https://localhost:18443/{TENANT}/oauth2/v2.0/authorize");
        for fields in [
            vec![
                ("authorization_endpoint", valid.as_str()),
                ("api-version", "2.0"),
            ],
            vec![("authorization_endpoint", valid.as_str())],
            vec![("api-version", "1.1")],
            vec![
                (
                    "authorization_endpoint",
                    "https://localhost:18443/oauth2/v2.0/authorize",
                ),
                ("api-version", "1.1"),
            ],
            vec![
                (
                    "authorization_endpoint",
                    "https://localhost:18443/a/b/oauth2/v2.0/authorize",
                ),
                ("api-version", "1.1"),
            ],
            vec![
                (
                    "authorization_endpoint",
                    "https://localhost:18443/a?b/oauth2/v2.0/authorize",
                ),
                ("api-version", "1.1"),
            ],
            vec![
                (
                    "authorization_endpoint",
                    "https://localhost:18443/common/oauth2/v2.0/token",
                ),
                ("api-version", "1.1"),
            ],
        ] {
            let (status, body) = discover(origin, &fields);
            assert_eq!(status, 400, "{fields:?}: {body}");
            assert_eq!(body["error"], "invalid_request", "{fields:?}");
            assert_eq!(body["error_codes"], json!([50_050]), "{fields:?}");
            assert_eq!(body.get("tenant_discovery_endpoint"), None);
        }
    }
}
