//! The two ways a request authenticates to the search service:
//! [API keys](https://learn.microsoft.com/azure/search/search-security-api-keys) in the `api-key`
//! header, and Microsoft Entra ID tokens with a [role](super::roles) that the service grants.
//!
//! A request with a key never falls back to its token. The status codes are the ones that
//! [HTTP status codes](https://learn.microsoft.com/rest/api/searchservice/http-status-codes) and
//! the pages above document: `401` without a valid credential, and `403` for a wrong key or a
//! credential that doesn't allow the operation. None of them has a body.

use azure_double_ambient::ServiceClock;
use azure_double_bearer as bearer;
use azure_double_directory::Directory;
use azure_double_provider::http::StatusCode;
use azure_double_provider::{
    Ask, Call, Decision, Host, Plane, Principal, Refusal, Response, Stage, Verdict,
};

use crate::HOST;
use crate::roles::{Action, is_caller};
use crate::routes::SearchRoute;
use crate::service::{Key, Service};
use crate::wire;

/// The audience of a Microsoft Entra ID token for Azure AI Search in the public cloud, which
/// `Azure.Search.Documents` 12.1.0 asks for unless an application sets
/// `SearchClientOptions.Audience`
/// (<https://github.com/Azure/azure-sdk-for-net/blob/e1f9d2366f338e7d2b297e7b5e9067400970d3f9/sdk/search/Azure.Search.Documents/src/SearchAudience.cs#L29>).
const AUDIENCE: &str = "https://search.azure.com";

/// Why a request may not go on.
enum Failure {
    /// It carries no valid credential.
    Unauthenticated,
    /// Its key isn't one of the service's.
    UnknownKey,
    /// Its caller, of this tenant when a token names one, may not take the action.
    Forbidden { tenant: Option<String> },
}

/// What requests to the service are checked against.
pub(crate) struct Checks<'a> {
    pub(crate) service: &'a Service,
    pub(crate) directory: &'a Directory,
    pub(crate) clock: &'a ServiceClock,
}

impl Checks<'_> {
    /// Hands the gate what the checks of `call` found, and returns the refusal when the gate
    /// denies it.
    pub(crate) fn authorize(&self, call: &Call<'_>, route: SearchRoute<'_>) -> Option<Response> {
        let action = match route {
            SearchRoute::CreateIndex => Action::WriteIndexes,
            SearchRoute::ListIndexes | SearchRoute::GetIndex { .. } => Action::ReadIndexes,
            SearchRoute::DeleteIndex { .. } => Action::DeleteIndexes,
            SearchRoute::IndexDocuments { .. } => Action::WriteDocuments,
            SearchRoute::GetDocument { .. }
            | SearchRoute::CountDocuments { .. }
            | SearchRoute::Search { .. } => Action::ReadDocuments,
        };
        let verdict = match self.check(call, action) {
            Ok(principal) => Verdict::Accepted(principal),
            Err(failure) => Verdict::Refused(refusal(failure)),
        };
        match call.gate.decide(Ask {
            plane: Plane::Data,
            host: HOST,
            request: call.request,
            action: action.name(),
            scope: call.request.uri().path(),
            verdict,
        }) {
            Decision::Deny { response, .. } => Some(response),
            Decision::Allow { .. } => None,
        }
    }

    /// Authenticates `call`. An admin key may take every action, a query key only reads
    /// documents, and the caller of a token needs a role that holds `action`.
    fn check(&self, call: &Call<'_>, action: Action) -> Result<Principal, Failure> {
        let Some(key) = call.request.headers().get("api-key") else {
            return self.check_token(call, action);
        };
        match self.service.key(key.as_bytes()) {
            Some(Key::Query) if action != Action::ReadDocuments => {
                Err(Failure::Forbidden { tenant: None })
            }
            Some(key) => Ok(Principal::verified(key.name().to_owned(), None)),
            None => Err(Failure::UnknownKey),
        }
    }

    /// Checks `call`'s bearer token, then that it comes from the service's tenant, then its
    /// caller's roles.
    fn check_token(&self, call: &Call<'_>, action: Action) -> Result<Principal, Failure> {
        let audiences = bearer::audiences(&[AUDIENCE], call.origins, HOST);
        let verified = bearer::verify(
            call,
            self.directory,
            self.clock,
            || call.origins.get(Host::Authority).map(str::to_owned),
            &audiences,
            "Azure AI Search",
        )
        .ok_or(Failure::Unauthenticated)?;
        let tenant = &verified.tenant;
        let object = verified.claims["oid"]
            .as_str()
            .filter(|object| is_caller(tenant, object))
            .ok_or(Failure::Unauthenticated)?;
        let access = self
            .service
            .access()
            .filter(|access| access.tenant == tenant.id())
            .ok_or(Failure::Unauthenticated)?;
        let tenant_id = Some(tenant.id().to_owned());
        if access.allows(tenant, object, action) {
            Ok(Principal::verified(object.to_owned(), tenant_id))
        } else {
            Err(Failure::Forbidden { tenant: tenant_id })
        }
    }
}

/// The refusal for `failure`.
fn refusal(failure: Failure) -> Refusal {
    match failure {
        Failure::Unauthenticated => Refusal {
            response: wire::empty(StatusCode::UNAUTHORIZED),
            stage: Stage::Authentication,
            accept_all: None,
        },
        Failure::UnknownKey => Refusal {
            response: wire::empty(StatusCode::FORBIDDEN),
            stage: Stage::Authentication,
            accept_all: None,
        },
        Failure::Forbidden { tenant } => Refusal {
            response: wire::empty(StatusCode::FORBIDDEN),
            stage: Stage::Authorization,
            accept_all: Some(Principal::accept_all(tenant)),
        },
    }
}
