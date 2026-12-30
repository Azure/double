//! The two ways a request authenticates to a store, the `401` answers that
//! [HMAC authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-hmac)
//! and [Microsoft Entra ID authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-azure-ad)
//! document, and the `403` of a caller without a role, which
//! [Microsoft Entra authorization](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authorization-azure-ad)
//! documents.
//!
//! HMAC-SHA256 signs `METHOD\npath?query\n<values of SignedHeaders joined by ;>` with the store's
//! secret. The signed headers must include `host`, `x-ms-content-sha256`, and `date` or
//! `x-ms-date`, and `x-ms-content-sha256` must be the base64 SHA-256 of the body.
//! `Azure.Data.AppConfiguration` 1.11.2 signs `date;host;x-ms-content-sha256`
//! (`AuthenticationPolicy.cs`). Azure refuses a request dated more than 15 minutes from its own
//! time; clients sign with the host's time while tests move the service clock, so only the date's
//! form is checked, as the Storage provider does.
//!
//! A bearer token passes the [shared check](azure_double_bearer) against the instance's authority
//! for the App Configuration audience, which `ConfigurationClient` 1.11.2 asks for on a host
//! outside `azconfig.io` and `appconfig.io` (`ConfigurationClientOptions.cs`), or for the
//! listener's own origin. Its tenant must be the store's, and its caller must hold a
//! [role](super::roles) that the store grants for the request's action.

use azure_double_ambient::ServiceClock;
use azure_double_bearer as bearer;
use azure_double_directory::Directory;
use azure_double_provider::http::StatusCode;
use azure_double_provider::{
    Ask, Call, Decision, Host, Plane, Principal, Refusal, Request, Response, Stage, Verdict,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::{digest, hmac};

use super::roles::is_caller;
use super::routes::SettingsRoute;
use super::stores::Stores;
use super::wire;

/// The audience of Azure App Configuration in the public cloud, documented by
/// [Authorize access with Microsoft Entra ID](https://learn.microsoft.com/en-us/azure/azure-app-configuration/concept-enable-rbac).
const AUDIENCE: &str = "https://appconfig.azure.com";

/// The documented description of a bearer token that fails validation.
const FAILED_VALIDATION: &str = "Authorization token failed validation";
/// The documented description of a token from a tenant the store doesn't belong to.
const WRONG_TENANT: &str = "The access token is from the wrong issuer. It must match the AD tenant associated with the subscription to which the configuration store belongs. If you just transferred your subscription and see this error message, please try back later.";
/// The challenge for a request that sends neither scheme: the two schemes the store accepts.
const NO_CREDENTIAL: &str = "HMAC-SHA256, Bearer";

/// The challenge for a request whose HMAC credential fails for the reason `description`, one of
/// those that HMAC authentication documents.
fn invalid_hmac(description: &str) -> String {
    format!("HMAC-SHA256 error=\"invalid_token\" error_description=\"{description}\", Bearer")
}

/// The challenge for a request whose bearer token fails for the reason `description`, one of those
/// that Microsoft Entra ID authentication documents.
fn invalid_token(description: &str) -> String {
    format!("HMAC-SHA256, Bearer error=\"invalid_token\", error_description=\"{description}\"")
}

/// What a store's requests are checked against.
pub(crate) struct Checks<'a> {
    pub(crate) stores: &'a Stores,
    pub(crate) directory: &'a Directory,
    pub(crate) clock: &'a ServiceClock,
}

impl Checks<'_> {
    /// Hands the gate what the checks of `call` to the store `store` found, and returns the refusal
    /// when the gate denies it.
    pub(crate) fn authorize(
        &self,
        call: &Call<'_>,
        route: SettingsRoute<'_>,
        store: &str,
    ) -> Option<Response> {
        let action = match route {
            SettingsRoute::List { .. }
            | SettingsRoute::Get { .. }
            | SettingsRoute::Revisions { .. } => {
                "Microsoft.AppConfiguration/configurationStores/keyValues/read"
            }
            SettingsRoute::Delete { .. } => {
                "Microsoft.AppConfiguration/configurationStores/keyValues/delete"
            }
            SettingsRoute::Put { .. }
            | SettingsRoute::Lock { .. }
            | SettingsRoute::Unlock { .. } => {
                "Microsoft.AppConfiguration/configurationStores/keyValues/write"
            }
        };
        let verdict = match self.check(call, store, action) {
            Ok(principal) => Verdict::Accepted(principal),
            Err(Failure::Unauthenticated(challenge)) => {
                let mut response = wire::empty(StatusCode::UNAUTHORIZED);
                wire::set_header(&mut response, "www-authenticate", &challenge);
                Verdict::Refused(Refusal {
                    response,
                    stage: Stage::Authentication,
                    accept_all: None,
                })
            }
            Err(Failure::Forbidden { tenant }) => Verdict::Refused(Refusal {
                response: wire::empty(StatusCode::FORBIDDEN),
                stage: Stage::Authorization,
                accept_all: Some(Principal::accept_all(Some(tenant))),
            }),
        };
        match call.gate.decide(Ask {
            plane: Plane::Data,
            host: Host::AppConfiguration,
            request: call.request,
            action,
            scope: call.request.uri().path(),
            verdict,
        }) {
            Decision::Deny { response, .. } => Some(response),
            Decision::Allow { .. } => None,
        }
    }

    /// Authenticates `call` to the store `store`. An access key may take every action; the caller
    /// of a Microsoft Entra token needs a role that holds `action`.
    fn check(&self, call: &Call<'_>, store: &str, action: &str) -> Result<Principal, Failure> {
        let authorization = call
            .request
            .headers()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        let (scheme, parameters) = authorization.split_once(' ').unwrap_or((authorization, ""));
        if scheme.eq_ignore_ascii_case("HMAC-SHA256") {
            return verify(call.request, parameters, |id| self.stores.secret(store, id))
                .map(|id| Principal::verified(id, None))
                .map_err(|description| Failure::Unauthenticated(invalid_hmac(&description)));
        }
        if scheme.eq_ignore_ascii_case("Bearer") {
            return self.check_token(call, store, action);
        }
        Err(Failure::Unauthenticated(NO_CREDENTIAL.to_owned()))
    }

    /// Checks `call`'s bearer token, then that it comes from the store's tenant, then its caller's
    /// roles. A valid token for a store that doesn't exist passes, so the request gets the `404` of
    /// a missing store.
    fn check_token(
        &self,
        call: &Call<'_>,
        store: &str,
        action: &str,
    ) -> Result<Principal, Failure> {
        let audiences = bearer::audiences(&[AUDIENCE], call.origins, Host::AppConfiguration);
        let verified = bearer::verify(
            call,
            self.directory,
            self.clock,
            || call.origins.get(Host::Authority).map(str::to_owned),
            &audiences,
            "Azure App Configuration",
        );
        let caller = verified.as_ref().and_then(|verified| {
            let object = verified.claims["oid"].as_str()?;
            is_caller(&verified.tenant, object).then_some((&*verified.tenant, object))
        });
        let Some((tenant, object)) = caller else {
            return Err(Failure::Unauthenticated(invalid_token(FAILED_VALIDATION)));
        };
        self.stores
            .access(store, |access| match access {
                Some(access) if access.tenant == tenant.id() => {
                    if access.allows(tenant, object, action) {
                        Ok(())
                    } else {
                        Err(Failure::Forbidden {
                            tenant: tenant.id().to_owned(),
                        })
                    }
                }
                Some(_) | None => Err(Failure::Unauthenticated(invalid_token(WRONG_TENANT))),
            })
            .unwrap_or(Ok(()))?;
        Ok(Principal::verified(
            object.to_owned(),
            Some(tenant.id().to_owned()),
        ))
    }
}

/// Why a request may not go on.
enum Failure {
    /// It carries no valid credential for the store, and gets a `401` with this challenge.
    Unauthenticated(String),
    /// Its caller, of the store's tenant `tenant`, holds no role with the action, and gets a `403`.
    Forbidden { tenant: String },
}

/// Checks the signature that the HMAC `parameters` of `request` carry against the secret that
/// `secret` finds for their credential. Returns the credential, or the documented description of
/// what's wrong with the request.
fn verify(
    request: &Request,
    parameters: &str,
    secret: impl FnOnce(&str) -> Option<Vec<u8>>,
) -> Result<String, String> {
    let given = |name| parameter(parameters, name).filter(|value| !value.is_empty());
    let (Some(credential), Some(signed), Some(signature)) = (
        given("Credential"),
        given("SignedHeaders"),
        given("Signature"),
    ) else {
        return Err("[Credential][SignedHeaders][Signature] is required".to_owned());
    };
    let secret = secret(credential).ok_or("Invalid Credential")?;

    let names: Vec<String> = signed.split(';').map(str::to_ascii_lowercase).collect();
    let signs = |name: &str| names.iter().any(|signed| signed == name);
    let missing = if !signs("x-ms-date") && !signs("date") {
        Some("x-ms-date")
    } else {
        ["host", "x-ms-content-sha256"]
            .into_iter()
            .find(|name| !signs(name))
    };
    if let Some(name) = missing {
        return Err(format!("{name} is required as a signed header"));
    }

    let header = |name: &str| {
        let value = request.headers().get(name)?;
        value.to_str().ok().map(str::to_owned)
    };
    let date = header("x-ms-date").or_else(|| header("date"));
    if date.is_none_or(|date| httpdate::parse_http_date(&date).is_err()) {
        return Err("Invalid access token date".to_owned());
    }
    let mut values = Vec::new();
    for name in &names {
        let value = header(name).or_else(|| {
            let authority = request.uri().authority().filter(|_| name == "host")?;
            Some(authority.as_str().to_owned())
        });
        values
            .push(value.ok_or_else(|| format!("Signed request header '{name}' is not provided"))?);
    }

    let hash = STANDARD.encode(digest::digest(&digest::SHA256, request.body()));
    let target = request
        .uri()
        .path_and_query()
        .map_or("/", |target| target.as_str());
    let text = format!("{}\n{target}\n{}", request.method(), values.join(";"));
    let key = hmac::Key::new(hmac::HMAC_SHA256, &secret);
    let verified = header("x-ms-content-sha256").is_some_and(|sent| sent == hash)
        && STANDARD
            .decode(signature)
            .is_ok_and(|signature| hmac::verify(&key, text.as_bytes(), &signature).is_ok());
    if verified {
        Ok(credential.to_owned())
    } else {
        Err("Invalid Signature".to_owned())
    }
}

/// The value of the `name=value` parameter `name` in `&`-separated `parameters`.
fn parameter<'a>(parameters: &'a str, name: &str) -> Option<&'a str> {
    parameters.split('&').find_map(|pair| {
        let (key, value) = pair.trim().split_once('=')?;
        key.eq_ignore_ascii_case(name).then_some(value)
    })
}

#[cfg(test)]
mod tests {
    use super::parameter;

    #[test]
    fn reads_parameters_whose_values_hold_equals_signs() {
        let parameters =
            "Credential=abc&SignedHeaders=date;host;x-ms-content-sha256&Signature=c2lnbg==";
        assert_eq!(parameter(parameters, "Credential"), Some("abc"));
        assert_eq!(parameter(parameters, "signature"), Some("c2lnbg=="));
        assert_eq!(parameter(parameters, "Missing"), None);
    }
}
