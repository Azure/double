//! Resource Manager's gateway checks once a request's `api-version` is read: the caller's token,
//! the authorization point, a missing `api-version`, and the subscription, in that order. The
//! resource group routes run them in `admit`, after their own `api-version` check, and other
//! routes in this crate can run the same checks, so each check runs in one place. [`Gateway`] runs
//! them for a route of any service that declares [`Access`], for a request from a client and for a
//! dispatched one alike, so a provider whose route declares access makes no token check or
//! authorization call of its own.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_directory::Directory;
use azure_double_provider::http::Method;
use azure_double_provider::resources::{Resources, decode};
use azure_double_provider::{
    Access, Admission, Ask, Call, Decision, Host, Plane, Principal, Response, Verdict,
};

use crate::api_versions;
use crate::resource_groups::{
    Groups, in_state, not_emulated, not_found, subscription_state, verdict,
};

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
    /// The caller of a dispatched call, which takes the place of the token check, or `None` for a
    /// request from a client.
    pub(crate) dispatched: Option<Principal>,
    /// The answer for a request that sent no `api-version`, or `None` when it sent one the route
    /// serves.
    pub(crate) missing_version: Option<Response>,
}

impl Checks<'_> {
    /// In order, the first check that fails answers the request:
    ///
    /// 1. The caller's token passes the check the resource group routes make, which produces the
    ///    verdict the authorization point receives, or Azure Double's `501` for a token outcome
    ///    that no published answer covers. A dispatched call's caller is the verdict instead.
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
        let verdict = match asked.dispatched {
            Some(principal) => Verdict::Accepted(principal),
            None => verdict(call, self.directory, self.clock)?,
        };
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

/// Resource Manager's checks for a route that declares [`Access`], over the tenant store, the
/// service clock, the resource groups of the Resource Manager service that offers them and the
/// instance's resource index, which settles a group's delete when service time has reached its end.
#[derive(Debug)]
pub(crate) struct Gateway {
    pub(crate) directory: Arc<Directory>,
    pub(crate) clock: ServiceClock,
    pub(crate) groups: Arc<Groups>,
    pub(crate) resources: Resources,
}

impl Admission for Gateway {
    /// In order, the first check that fails answers the request:
    ///
    /// 1. The request sends at most one `api-version`, and a sent one is in
    ///    [`Access::api_versions`]. Otherwise the answer is the route's
    ///    [`Access::unsupported_version`], before the token check and the authorization point.
    /// 2. [`Checks::admit`], for the route's action on the resource ID that [`resource_id`]
    ///    builds from `template`, where `PUT`, `PATCH` and `DELETE` write and a missing
    ///    `api-version` gets the route's
    ///    [`Access::unsupported_version`]. The authorization point answers before any check of
    ///    the scope, so a caller it denies learns nothing about whether the scope exists. The gate
    ///    of the call refuses a `PUT` into a resource group whose delete is in progress with
    ///    `409 ResourceGroupBeingDeleted`, as it does for every provider.
    /// 3. For a route under a resource group, the group exists, or the answer is the gateway's
    ///    `404 ResourceGroupNotFound`, the body a group read gives. A group that a delete removed
    ///    no longer exists; one whose delete is in progress still does.
    fn admit(
        &self,
        call: &Call<'_>,
        access: &Access,
        template: &str,
        dispatched: Option<Principal>,
    ) -> Result<Principal, Response> {
        let sent = api_versions(call.request.uri().query().unwrap_or_default());
        let missing = match sent.as_slice() {
            [] => true,
            [version] if access.api_versions.iter().any(|served| served == version) => false,
            _ => return Err((access.unsupported_version)(&sent)),
        };
        let checks = Checks {
            directory: &self.directory,
            clock: &self.clock,
        };
        let principal = checks.admit(
            call,
            Asked {
                action: access.action,
                scope: &resource_id(template, call),
                writes: [Method::PUT, Method::PATCH, Method::DELETE]
                    .contains(call.request.method()),
                dispatched,
                missing_version: missing.then(|| (access.unsupported_version)(&[])),
            },
        )?;
        let subscription = call.param("subscriptionId").unwrap_or_default();
        if let Some(group) = call.param("resourceGroupName") {
            let group = decode(group);
            let at = self.clock.progress();
            if !self
                .groups
                .exists(subscription, &group, &at, &self.resources)
            {
                return Err(not_found(&group));
            }
        }
        Ok(principal)
    }
}

/// The resource ID Resource Manager builds for `call` from its route's path `template`: the
/// template's literal text in the template's own case, with each `{name}` replaced by the segment
/// `call` captured for it, percent-decoded. A request that spells the literals in another case, or
/// encodes a name, asks the authorization point about the same resource ID.
fn resource_id(template: &str, call: &Call<'_>) -> String {
    let mut id = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((literal, capture)) = rest.split_once('{') {
        let (name, after) = capture.split_once('}').unwrap_or((capture, ""));
        id.push_str(literal);
        id.push_str(&decode(call.param(name).unwrap_or_default()));
        rest = after;
    }
    id.push_str(rest);
    id
}
