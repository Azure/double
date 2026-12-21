//! The one authorization point that every provider that decides who may call it asks.
//!
//! A provider keeps its own checks, because each service has its own tokens, challenges, and
//! error bodies, and a released client depends on each. What the provider no longer does alone is
//! the final decision. It hands what its checks found to the core as a [`Verdict`] in an [`Ask`],
//! and answers as the core's [`Decision`] says. The core owns the policy of who may be let
//! through, and the provider owns the evidence.
//!
//! A provider reaches the point through [`Call::gate`](crate::Call::gate), which it already
//! receives, so it needs no registration. [`Standard`] is the authorizer an instance starts with.
//! It returns the provider's verdict unchanged, so a provider answers exactly as it did before it
//! asked.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::http::Method;
use crate::resources::Resources;
use crate::{Host, Request, Response};

/// The object ID of [`Principal::accept_all`]. It is fixed and obviously synthetic.
const ACCEPT_ALL_OBJECT_ID: &str = "00000000-0000-0000-0000-00000000a11a";

/// Which plane a request addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Plane {
    /// The control plane, which manages resources, as Azure Resource Manager does.
    Control,
    /// The data plane, which reads and writes a resource's data, as Key Vault and Microsoft
    /// Graph do.
    Data,
}

/// Which kind of check refused a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// The caller's token or credential was missing or not valid, which services answer with 401.
    Authentication,
    /// The caller is known and lacks permission for the operation, which services answer with
    /// 403.
    Authorization,
}

/// The caller a request runs as.
///
/// The fields are readable. The type is `#[non_exhaustive]`, so a caller builds one with
/// [`Principal::verified`], which keeps [`synthetic`](Self::synthetic) false, and only
/// [`Principal::accept_all`] sets it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Principal {
    /// The caller's object ID in its tenant.
    pub object_id: String,
    /// The tenant the caller belongs to, when the provider knows one.
    pub tenant_id: Option<String>,
    /// Whether Azure Double made this identity up, instead of a provider's checks finding it.
    /// Code decides whether an identity is synthetic with this field, never by comparing the
    /// object ID.
    pub synthetic: bool,
}

impl Principal {
    /// A principal that a provider's own checks found. It is never synthetic, whatever its
    /// object ID.
    #[must_use]
    pub fn verified(object_id: String, tenant_id: Option<String>) -> Self {
        Self {
            object_id,
            tenant_id,
            synthetic: false,
        }
    }

    /// The documented synthetic principal for a request that the core lets through although the
    /// provider's checks refused it. It is the only principal with [`synthetic`](Self::synthetic)
    /// set.
    ///
    /// Its object ID is `00000000-0000-0000-0000-00000000a11a`. It is an application, not a
    /// user, and it carries no roles, scopes, or group memberships: no claim is invented for it.
    /// `tenant_id` is the tenant the provider chooses for it, or `None`.
    #[must_use]
    pub fn accept_all(tenant_id: Option<String>) -> Self {
        Self {
            object_id: ACCEPT_ALL_OBJECT_ID.to_owned(),
            tenant_id,
            synthetic: true,
        }
    }
}

/// What a provider's own checks concluded about a request.
#[derive(Debug)]
pub enum Verdict {
    /// The checks accepted the request, and found this caller.
    Accepted(Principal),
    /// The checks refused the request.
    Refused(Refusal),
}

/// A refusal: the answer the provider sends, and what could let the request through instead.
#[derive(Debug)]
pub struct Refusal {
    /// The answer the provider sends when nothing overrides the refusal. It is the 401 or 403
    /// the service's released clients expect.
    pub response: Response,
    /// Which kind of check refused.
    pub stage: Stage,
    /// The identity the request runs as when an authorizer overrides this refusal, or `None`
    /// when the provider cannot serve a request without a caller it found, for example when it
    /// has no tenant to answer from.
    pub accept_all: Option<Principal>,
}

/// The question a provider asks the core: may this request go on, given what the provider's
/// checks found.
#[derive(Debug)]
pub struct Ask<'a> {
    /// The plane the request addresses.
    pub plane: Plane,
    /// The host the request addresses.
    pub host: Host,
    /// The request.
    pub request: &'a Request,
    /// The action or data action the request performs. Until a role-based authorizer defines the
    /// vocabulary, a provider passes its own name for the operation: the permission name for
    /// Key Vault, the route for Microsoft Graph.
    pub action: &'a str,
    /// The resource scope or data-plane resource path the action applies to.
    pub scope: &'a str,
    /// What the provider's checks concluded.
    pub verdict: Verdict,
}

/// Why a decision came out as it did.
#[derive(Debug)]
#[non_exhaustive]
pub enum Reason {
    /// The provider's verdict stands.
    Provider,
    /// The core let the request through although the provider's checks refused it at this stage.
    AcceptAll {
        /// The stage of the check that refused.
        overridden: Stage,
    },
    /// The authorizer let the request through, and the scope that holds the resource refuses the
    /// write, as a resource group whose delete is in progress does. See [`Gate::decide`].
    Scope,
}

/// The core's decision. A provider answers as it says.
///
/// A decision is never dropped: a provider that ignored one would serve or refuse without the
/// core's say.
#[derive(Debug)]
#[must_use = "a provider answers as the decision says; ignoring it serves or refuses without the core"]
pub enum Decision {
    /// The request goes on, running as `principal`.
    Allow {
        /// The caller the request runs as.
        principal: Principal,
        /// Why it goes on.
        reason: Reason,
    },
    /// The request is refused with `response`.
    Deny {
        /// The answer the provider sends.
        response: Response,
        /// Why it is refused.
        reason: Reason,
    },
}

/// The one authorization point.
pub trait Authorizer: fmt::Debug + Send + Sync {
    /// Decides whether the request in `ask` goes on.
    fn decide(&self, ask: Ask<'_>) -> Decision;
}

/// Returns the provider's verdict unchanged: an accepted request is allowed as the caller the
/// provider found, and a refusal is denied with the provider's own answer. It never reads
/// [`Refusal::accept_all`].
///
/// It is the authorizer an instance starts with, and the base that a wrapper, such as one that
/// accepts everything or one that checks role assignments, builds on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Standard;

impl Authorizer for Standard {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        match ask.verdict {
            Verdict::Accepted(principal) => Decision::Allow {
                principal,
                reason: Reason::Provider,
            },
            Verdict::Refused(refusal) => Decision::Deny {
                response: refusal.response,
                reason: Reason::Provider,
            },
        }
    }
}

/// What a provider calls to ask the one authorization point. A provider reaches it through
/// [`Call::gate`](crate::Call::gate).
///
/// A gate is owned and cheap to clone, so it moves with the request onto the thread that runs the
/// provider. It remembers, for its own request, whether the core let the request through against
/// the provider's refusal. Clones of a gate share that memory, so the server reads it after the
/// provider has answered.
#[derive(Clone, Debug)]
pub struct Gate {
    authorizer: Arc<dyn Authorizer>,
    overridden: Arc<AtomicBool>,
    resources: Resources,
}

impl Gate {
    /// A gate for one request, over the instance's authorizer.
    #[must_use]
    pub fn new(authorizer: Arc<dyn Authorizer>) -> Self {
        Self {
            authorizer,
            overridden: Arc::new(AtomicBool::new(false)),
            resources: Resources::default(),
        }
    }

    /// This gate, asking the [`Scopes`](crate::resources::Scopes) registered with `resources`
    /// about each Resource Manager `PUT` its authorizer lets through. The server builds each gate
    /// with the instance's index.
    #[must_use]
    pub fn with_resources(self, resources: Resources) -> Self {
        Self { resources, ..self }
    }

    /// A gate over [`Standard`], for a test that builds a [`Call`](crate::Call) without the
    /// server. It applies the provider's own checks, so it never accepts a request the provider
    /// refused. The server builds each gate from the instance's authorizer.
    #[must_use]
    pub fn standard() -> Self {
        Self::new(Arc::new(Standard))
    }

    /// Asks the authorizer, and remembers when its decision is an override of the provider's
    /// verdict.
    ///
    /// When the authorizer lets a control-plane `PUT` on Resource Manager through, the gate then
    /// asks the registered [`Scopes`](crate::resources::Scopes) about the request path, and a
    /// scope that refuses the write turns the decision into a denial with the scope's answer and
    /// [`Reason::Scope`]. The question comes after the authorizer's, so a caller the authorizer
    /// refuses learns nothing about the scope, and before the provider changes anything, so every
    /// provider that asks its gate gets the same refusal.
    pub fn decide(&self, ask: Ask<'_>) -> Decision {
        let request = ask.request;
        let write = ask.plane == Plane::Control
            && ask.host == Host::ResourceManager
            && request.method() == Method::PUT;
        let decision = self.authorizer.decide(ask);
        let decision = match decision {
            Decision::Allow { .. } if write => {
                match self.resources.refuse_write(request.uri().path()) {
                    Some(response) => Decision::Deny {
                        response,
                        reason: Reason::Scope,
                    },
                    None => decision,
                }
            }
            decision => decision,
        };
        let (Decision::Allow { reason, .. } | Decision::Deny { reason, .. }) = &decision;
        if matches!(reason, Reason::AcceptAll { .. }) {
            self.overridden.store(true, Ordering::Release);
        }
        decision
    }

    /// Whether the core let this request through against the provider's refusal.
    #[must_use]
    pub fn overridden(&self) -> bool {
        self.overridden.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests;
