//! The Azure Resource Manager provider: the public cloud metadata that `az cloud register`
//! reads before sign-in, and the subscription read, `Subscriptions_Get`.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_bearer::{self as bearer, Checked};
use azure_double_directory::{Collection, DIRECTORY, Directory};
use azure_double_provider::http::{self, Method, StatusCode, Uri};
use azure_double_provider::registry::{Built, CLOCK, Declaration};
use azure_double_provider::{Call, Host, Origins, Provider, Response, Route};
use serde_json::{Value, json};

/// Declares the Resource Manager provider. It needs the tenant store, where it reads
/// subscriptions, and the service clock, which checks token lifetimes.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "arm",
        "Azure Resource Manager cloud metadata and subscription reads.",
        |handles| {
            let directory = handles.require(&DIRECTORY)?;
            let clock = handles.require(&CLOCK)?;
            Ok(Built::new().provider(Box::new(ResourceManager::new(directory, clock))))
        },
    )
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .hosts(&[Host::ResourceManager])
}

/// Serves the cloud metadata document and the subscription read at the Resource Manager listener.
///
/// It reads subscriptions from the shared `directory` and checks token lifetimes on the
/// instance's service `clock`.
#[derive(Debug)]
pub struct ResourceManager {
    directory: Arc<Directory>,
    clock: ServiceClock,
}

impl ResourceManager {
    /// Serves the subscriptions in `directory`, checking token lifetimes on `clock`.
    #[must_use]
    pub fn new(directory: Arc<Directory>, clock: ServiceClock) -> Self {
        Self { directory, clock }
    }
}

impl Provider for ResourceManager {
    fn routes(&self) -> Vec<Route> {
        vec![
            Route {
                id: "metadata",
                host: Host::ResourceManager,
                method: Method::GET,
                path: "/metadata/endpoints",
            },
            Route {
                id: "subscription",
                host: Host::ResourceManager,
                method: Method::GET,
                path: "/subscriptions/{subscriptionId}",
            },
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if call.route == "subscription" {
            return get_subscription(call, &self.directory, &self.clock);
        }
        let query = call.request.uri().query().unwrap_or_default();
        let versions = query
            .split('&')
            .filter(|field| field.split('=').next() == Some("api-version"));
        let (status, body) = if !versions.eq(["api-version=2022-09-01"]) {
            (
                StatusCode::BAD_REQUEST,
                json!({"error": {
                    "code": "UnsupportedApiVersion",
                    "message": "Azure Double requires api-version=2022-09-01 exactly once for GET /metadata/endpoints."
                }}),
            )
        } else if let Some(document) = metadata(call.origins) {
            (StatusCode::OK, document)
        } else {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"error": {
                    "code": "ServiceUnavailable",
                    "message": "Azure Double needs complete local service addresses for GET /metadata/endpoints."
                }}),
            )
        };
        json_response(status, &body)
    }
}

fn metadata(origins: &Origins) -> Option<Value> {
    let resource_manager = origins.get(Host::ResourceManager)?;
    let vault = origins.get(Host::KeyVault)?.parse::<Uri>().ok()?;
    let default_port = match vault.scheme_str()? {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let port = vault.port_u16().unwrap_or(default_port);
    Some(json!({
        "name": "AzureDouble",
        "resourceManager": resource_manager,
        "microsoftGraphResourceId": origins.get(Host::Graph)?,
        "authentication": {
            "loginEndpoint": origins.get(Host::Authority)?,
            "audiences": [resource_manager]
        },
        "suffixes": {"keyVaultDns": format!("vault.localhost:{port}")}
    }))
}

/// The one api-version this operation accepts.
const SUBSCRIPTION_VERSION: &str = "2022-12-01";

/// The public audiences Resource Manager accepts in a token.
const AUDIENCES: [&str; 4] = [
    "https://management.core.windows.net/",
    "https://management.core.windows.net",
    "https://management.azure.com/",
    "https://management.azure.com",
];

/// `GET /subscriptions/{subscriptionId}` (`Subscriptions_Get`, api-version 2022-12-01).
///
/// The caller's bearer token passes the [shared check](azure_double_bearer) against the instance's
/// authority for one of Resource Manager's audiences. The read then looks only in the token's
/// verified tenant. A subscription that another tenant holds is
/// `InvalidAuthenticationTokenTenant`, with a challenge at that tenant's authority; one no tenant
/// holds is `SubscriptionNotFound`. Role-based access control isn't modeled. The bodies, headers
/// and codes of the missing-token, expired-token, missing-api-version and not-found answers
/// follow Azure's published answers. The other-tenant code is published, and its status, message
/// and challenge follow a response quoted on Microsoft Q&A. The `common` challenge for a
/// subscription no tenant holds and the answer to a repeated api-version are Azure Double's own
/// rules.
fn get_subscription(call: &Call<'_>, directory: &Directory, clock: &ServiceClock) -> Response {
    let id = call.param("subscriptionId").unwrap_or_default();
    // An unauthenticated challenge names the tenant that holds the subscription, so a client can
    // sign in to it; when no tenant holds it the challenge names `common`.
    let owner = || {
        directory
            .tenants()
            .into_iter()
            .find(|tenant| tenant.resource(Collection::Subscriptions, id).is_some())
            .map_or_else(|| "common".to_owned(), |tenant| tenant.id().to_owned())
    };
    if !call
        .request
        .headers()
        .contains_key(http::header::AUTHORIZATION)
    {
        return challenge(
            call,
            &owner(),
            "AuthenticationFailed",
            "Authentication failed. The 'Authorization' header is missing.",
            "The authentication failed because of missing 'Authorization' header.",
        );
    }
    let authority = || call.origins.get(Host::Authority).map(str::to_owned);
    let verified = match bearer::check(
        call,
        directory,
        clock,
        authority,
        &audiences(call.origins),
        "Resource Manager",
    ) {
        Some(Checked::Current(verified)) => verified,
        Some(Checked::Expired { exp, now }) => {
            return challenge(
                call,
                &owner(),
                "ExpiredAuthenticationToken",
                &format!(
                    "The access token expiry UTC time '{}' is earlier than current UTC time '{}'.",
                    invariant(exp),
                    invariant(now)
                ),
                "The access token has expired.",
            );
        }
        None => {
            return challenge(
                call,
                &owner(),
                "InvalidAuthenticationToken",
                "The access token is invalid.",
                "The access token is invalid.",
            );
        }
    };
    let query = call.request.uri().query().unwrap_or_default();
    // A field named `api-version` counts with or without a value: `api-version` alone sends
    // an empty one.
    let versions: Vec<&str> = query
        .split('&')
        .filter_map(|field| match field.split_once('=') {
            Some(("api-version", value)) => Some(value),
            None if field == "api-version" => Some(""),
            _ => None,
        })
        .collect();
    if versions.is_empty() {
        return gateway(
            StatusCode::BAD_REQUEST,
            "MissingApiVersionParameter",
            "The api-version query parameter (?api-version=) is required for all requests.",
        );
    }
    // A repeated api-version names every value the request sent, joined with a comma.
    let version = versions.join(",");
    if version != SUBSCRIPTION_VERSION {
        return gateway(
            StatusCode::BAD_REQUEST,
            "InvalidApiVersionParameter",
            &format!(
                "The api-version '{version}' is invalid. The supported versions are '{SUBSCRIPTION_VERSION}'."
            ),
        );
    }
    if let Some(subscription) = verified.tenant.resource(Collection::Subscriptions, id) {
        return json_response(StatusCode::OK, &Value::from(subscription.graph().clone()));
    }
    let owner = owner();
    if owner == "common" {
        return gateway(
            StatusCode::NOT_FOUND,
            "SubscriptionNotFound",
            &format!("The subscription '{id}' could not be found."),
        );
    }
    wrong_tenant(call, &verified, &owner)
}

/// Azure's answer to a token from one tenant for a subscription that `owner` holds. The
/// message names the token's issuer, the issuer of `owner`, and the authority to sign in to.
fn wrong_tenant(call: &Call<'_>, verified: &bearer::Verified, owner: &str) -> Response {
    let issuer = verified.claims["iss"].as_str().unwrap_or_default();
    let expected = issuer.replace(verified.tenant.id(), owner);
    let authority = call
        .origins
        .get(Host::Authority)
        .unwrap_or_default()
        .trim_end_matches('/');
    challenge(
        call,
        owner,
        "InvalidAuthenticationTokenTenant",
        &format!(
            "The access token is from the wrong issuer '{issuer}'. It must match the tenant \
             '{expected}' associated with this subscription. Please use the authority (URL) \
             '{authority}/{owner}' to get the token. Note, if the subscription is transferred to \
             another tenant there is no impact to the services, but information about new tenant \
             could take time to propagate (up to an hour). If you just transferred your \
             subscription and see this error message, please try back later."
        ),
        "The access token is from the wrong issuer. It must match the tenant associated with \
         this subscription. Please use correct authority to get the token.",
    )
}

/// The audiences a token may name: the public ones, and the local Resource Manager origin that
/// the cloud metadata publishes as its audience, with and without its final `/`. The authority
/// names the resource without the final `/` when a client asks for `<origin>/.default`.
fn audiences(origins: &Origins) -> Vec<&str> {
    let mut audiences = AUDIENCES.to_vec();
    if let Some(local) = origins.get(Host::ResourceManager) {
        audiences.extend([local, local.trim_end_matches('/')]);
    }
    audiences
}

/// A `401` with a `Bearer` challenge at the instance's authority for `tenant`.
fn challenge(
    call: &Call<'_>,
    tenant: &str,
    code: &str,
    message: &str,
    description: &str,
) -> Response {
    let mut response = gateway(StatusCode::UNAUTHORIZED, code, message);
    let authority = call
        .origins
        .get(Host::Authority)
        .unwrap_or_default()
        .trim_end_matches('/');
    let header = format!(
        "Bearer authorization_uri=\"{authority}/{tenant}\", error=\"invalid_token\", error_description=\"{description}\""
    );
    if let Ok(value) = header.parse() {
        response
            .headers_mut()
            .insert(http::header::WWW_AUTHENTICATE, value);
    }
    response
}

/// An error that Resource Manager's gateway answers, before any resource provider.
fn gateway(status: StatusCode, code: &str, message: &str) -> Response {
    let mut response = json_response(
        status,
        &json!({"error": {"code": code, "message": message}}),
    );
    response.headers_mut().insert(
        "x-ms-failure-cause",
        http::HeaderValue::from_static("gateway"),
    );
    response
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    http::Response::builder()
        .status(status)
        .header("content-type", "application/json; charset=utf-8")
        .body(body.to_string().into())
        .expect("static response headers are valid")
}

/// Unix seconds as the invariant culture's `M/d/yyyy h:mm:ss tt` in UTC.
fn invariant(seconds: u64) -> String {
    let Some(time) = i64::try_from(seconds)
        .ok()
        .and_then(|seconds| time::OffsetDateTime::from_unix_timestamp(seconds).ok())
    else {
        return seconds.to_string();
    };
    let hour = match time.hour() % 12 {
        0 => 12,
        hour => hour,
    };
    format!(
        "{}/{}/{} {hour}:{:02}:{:02} {}",
        u8::from(time.month()),
        time.day(),
        time.year(),
        time.minute(),
        time.second(),
        if time.hour() < 12 { "AM" } else { "PM" }
    )
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Host, Origins};

    /// The metadata route publishes the local origin as the audience, so a token for it is read.
    #[test]
    fn the_published_local_audience_is_accepted() {
        let origins = Origins::new(vec![(
            Host::ResourceManager,
            "http://localhost:7401/".to_owned(),
        )]);
        let accepted = super::audiences(&origins);
        assert!(accepted.contains(&"http://localhost:7401/"));
        assert!(accepted.contains(&"http://localhost:7401"));
        assert!(accepted.contains(&"https://management.azure.com"));
        assert_eq!(
            super::audiences(&Origins::new(Vec::new())),
            super::AUDIENCES
        );
    }

    #[test]
    fn times_use_the_invariant_twelve_hour_form() {
        // 2030-01-02T03:04:05Z and 2030-01-02T15:04:05Z.
        assert_eq!(super::invariant(1_893_553_445), "1/2/2030 3:04:05 AM");
        assert_eq!(super::invariant(1_893_596_645), "1/2/2030 3:04:05 PM");
        assert_eq!(super::invariant(0), "1/1/1970 12:00:00 AM");
    }
}
