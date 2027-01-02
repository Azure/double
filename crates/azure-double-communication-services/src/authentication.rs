//! Who may call a resource's email operations: a request signed with one of the resource's access
//! keys, or one that carries a Microsoft Entra access token for Azure Communication Services from
//! the instance's authority.
//!
//! The [authentication reference](https://learn.microsoft.com/en-us/rest/api/communication/authentication)
//! describes both. The released .NET client signs each request as `HMACAuthenticationPolicy` in
//! [Azure.Communication.Email 1.1.0](https://github.com/Azure/azure-sdk-for-net/blob/3620d1a5ac0c80d1bd7061c65e7a54583ca53f22/sdk/communication/Shared/src/HMACAuthenticationPolicy.cs#L64-L101)
//! does: `x-ms-content-sha256` holds the Base64 SHA-256 of the body, and the `Authorization`
//! header is `HMAC-SHA256 SignedHeaders=x-ms-date;host;x-ms-content-sha256&Signature=<signature>`,
//! the Base64 HMAC-SHA256, keyed with the decoded access key, of
//! `<method>\n<path and query>\n<x-ms-date>;<host>;<x-ms-content-sha256>`. With a token
//! credential, the client asks for the scope `https://communication.azure.com//.default`
//! ([ClientOptionsExtensions.cs](https://github.com/Azure/azure-sdk-for-net/blob/3620d1a5ac0c80d1bd7061c65e7a54583ca53f22/sdk/communication/Shared/src/ClientOptionsExtensions.cs#L23-L27)).
//! The authentication reference also has the caller's application granted the `acs.email.write`
//! permission, so a token's caller sends only when the resource holds a grant for its object ID.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_bearer as bearer;
use azure_double_directory::Directory;
use azure_double_provider::{
    Ask, Call, Decision, Host, Plane, Principal, Refusal, Request, Response, Stage, Verdict,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::{digest, hmac};

use crate::HOST;
use crate::resources::Resource;
use crate::routes::EmailRoute;
use crate::wire;

/// The audiences a token for Azure Communication Services can carry: the resource the
/// [authentication concepts](https://learn.microsoft.com/en-us/azure/communication-services/concepts/authentication)
/// page names for the `/.default` scope, with and without its final `/`, as the authority writes
/// the resource the client asked for.
const AUDIENCES: [&str; 2] = [
    "https://communication.azure.com",
    "https://communication.azure.com/",
];

/// The checks of a data-plane request.
pub(crate) struct Authentication {
    clock: ServiceClock,
    directory: Option<Arc<Directory>>,
}

impl Authentication {
    /// Checks tokens on `clock` against the tenants in `directory`, when the tenant store runs.
    pub(crate) fn new(clock: ServiceClock, directory: Option<Arc<Directory>>) -> Self {
        Self { clock, directory }
    }

    /// Hands the gate the result of checking `call`'s credential for `resource`, and returns the
    /// refusal when the gate denies the request.
    pub(crate) fn authorize(
        &self,
        call: &Call<'_>,
        route: EmailRoute<'_>,
        resource: &Resource,
    ) -> Option<Response> {
        let authorization = wire::header(call.request.headers(), "authorization");
        let verdict = if signed(call.request, resource) {
            Verdict::Accepted(Principal::verified(resource.name.clone(), None))
        } else if let Some(verified) = self.token(call, authorization) {
            let object = verified.claims["oid"].as_str().unwrap_or_default();
            // This instance's authority puts `oid` in every access token, so this is a safeguard.
            if object.is_empty() {
                Verdict::Refused(Refusal {
                    response: wire::not_implemented(
                        "The access token has no oid claim, so Azure Double can't tell which caller's grant to check. Send a token that this instance's authority issued to a user or service principal.",
                    ),
                    stage: Stage::Authorization,
                    accept_all: Some(Principal::accept_all(Some(verified.tenant.id().to_owned()))),
                })
            } else if resource.grants(object) {
                Verdict::Accepted(Principal::verified(
                    object.to_owned(),
                    Some(verified.tenant.id().to_owned()),
                ))
            } else {
                Verdict::Refused(Refusal {
                    response: wire::not_implemented(&format!(
                        "The access token's caller, object ID '{object}', has no permission to send email on the resource. Microsoft documents 403 for Communication Services in general, but not the email service's error code, so Azure Double refuses it with 501. Grant it with 'azure-double communication resource grant --name {} --principal {object}'.",
                        resource.name
                    )),
                    stage: Stage::Authorization,
                    accept_all: Some(Principal::accept_all(Some(verified.tenant.id().to_owned()))),
                })
            }
        } else {
            let message = if authorization.is_empty() {
                "The request has no Authorization header. Microsoft documents 401 for Communication Services in general, but not the email service's error code, so Azure Double refuses it with 501. Sign it with one of the resource's access keys, or send a Microsoft Entra access token from this instance's authority."
            } else {
                "The request's credential doesn't match the resource. Microsoft documents 401 for Communication Services in general, but not the email service's error code, so Azure Double refuses it with 501. Sign it with one of the access keys 'azure-double communication resource create' returned, or send a current Microsoft Entra access token for https://communication.azure.com from this instance's authority."
            };
            Verdict::Refused(Refusal {
                response: wire::not_implemented(message),
                stage: Stage::Authentication,
                accept_all: None,
            })
        };
        match call.gate.decide(Ask {
            plane: Plane::Data,
            host: HOST,
            request: call.request,
            action: route.operation(),
            scope: call.request.uri().path(),
            verdict,
        }) {
            Decision::Deny { response, .. } => Some(response),
            Decision::Allow { .. } => None,
        }
    }

    /// The bearer token in `authorization`, when it passes the shared check.
    fn token(&self, call: &Call<'_>, authorization: &str) -> Option<bearer::Verified> {
        let directory = self.directory.as_deref()?;
        let scheme = authorization.split_once(' ')?.0;
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return None;
        }
        bearer::verify(
            call,
            directory,
            &self.clock,
            || call.origins.get(Host::Authority).map(str::to_owned),
            &bearer::audiences(&AUDIENCES, call.origins, HOST),
            "Azure Communication Services",
        )
    }
}

/// Whether `request` carries an HMAC-SHA256 signature by one of `resource`'s keys over its method,
/// path and query, date, host and body hash, and the body hash matches the body.
fn signed(request: &Request, resource: &Resource) -> bool {
    let headers = request.headers();
    let Some(rest) = wire::header(headers, "authorization").strip_prefix("HMAC-SHA256 ") else {
        return false;
    };
    let Some(("SignedHeaders=x-ms-date;host;x-ms-content-sha256", signature)) =
        rest.split_once("&Signature=")
    else {
        return false;
    };
    let Ok(signature) = STANDARD.decode(signature) else {
        return false;
    };
    let hash = wire::header(headers, "x-ms-content-sha256");
    if hash != STANDARD.encode(digest::digest(&digest::SHA256, request.body())) {
        return false;
    }
    let date = wire::header(headers, "x-ms-date");
    let host = request.uri().authority().map_or_else(
        || wire::header(headers, "host"),
        |authority| authority.as_str(),
    );
    let target = request
        .uri()
        .path_and_query()
        .map_or("/", |target| target.as_str());
    if date.is_empty() || host.is_empty() {
        return false;
    }
    let signed = format!("{}\n{target}\n{date};{host};{hash}", request.method());
    resource.keys.iter().any(|key| {
        hmac::verify(
            &hmac::Key::new(hmac::HMAC_SHA256, key),
            signed.as_bytes(),
            &signature,
        )
        .is_ok()
    })
}
