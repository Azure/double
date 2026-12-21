//! Resource Manager's gateway checks once a request's `api-version` is read: the caller's token,
//! the authorization point, a missing `api-version`, and the subscription, in that order. The
//! resource group routes run them in `admit`, after their own `api-version` check, and other
//! routes in this crate can run the same checks, so each check runs in one place.

use azure_double_ambient::ServiceClock;
use azure_double_directory::Directory;
use azure_double_provider::{Ask, Call, Decision, Host, Plane, Principal, Response, Verdict};

use crate::resource_groups::{in_state, not_emulated, subscription_state, verdict};

/// The checks, over the tenant store, where the subscriptions live, and the service clock, which
/// checks token lifetimes.
pub(crate) struct Checks<'a> {
    pub(crate) directory: &'a Directory,
    pub(crate) clock: &'a ServiceClock,
}

/// What a request asks of the [`Checks`] once its `api-version` is read.
pub(crate) struct Asked<'a> {
    /// The Azure role-based access control action the authorization point decides.
    pub(crate) action: &'a str,
    /// The scope the authorization point decides the action on.
    pub(crate) scope: &'a str,
    /// Whether the operation changes a resource, which a subscription's state can refuse.
    pub(crate) writes: bool,
    /// The answer for a request that sent no `api-version`, or `None` when it sent one the route
    /// serves.
    pub(crate) missing_version: Option<Response>,
}

impl Checks<'_> {
    /// In order, the first check that fails answers the request:
    ///
    /// 1. The caller's token passes the check the resource group routes make, which produces the
    ///    verdict the authorization point receives, or Azure Double's `501` for a token outcome
    ///    that no published answer covers.
    /// 2. When the token is refused and the `api-version` is missing, no published response shows
    ///    which error comes first, so the answer is Azure Double's `501`.
    /// 3. The authorization point decides `asked.action` on `asked.scope`. A denial answers with
    ///    the point's response, before any check of the subscription.
    /// 4. A missing `api-version` gets `asked.missing_version`.
    /// 5. The principal's tenant holds the subscription, and its state allows the operation.
    ///
    /// # Errors
    ///
    /// Returns the answer of the first check that fails.
    pub(crate) fn admit(&self, call: &Call<'_>, asked: Asked<'_>) -> Result<Principal, Response> {
        let verdict = verdict(call, self.directory, self.clock)?;
        if matches!(verdict, Verdict::Refused(_)) && asked.missing_version.is_some() {
            return Err(not_emulated(
                call,
                "when both the token and the api-version fail",
            ));
        }
        let principal = match call.gate.decide(Ask {
            plane: Plane::Control,
            host: Host::ResourceManager,
            request: call.request,
            action: asked.action,
            scope: asked.scope,
            verdict,
        }) {
            Decision::Allow { principal, .. } => principal,
            Decision::Deny { response, .. } => return Err(response),
        };
        if let Some(missing) = asked.missing_version {
            return Err(missing);
        }
        let subscription = call.param("subscriptionId").unwrap_or_default();
        let state = subscription_state(self.directory, &principal, subscription)?;
        in_state(call, subscription, &state, asked.writes)?;
        Ok(principal)
    }
}
