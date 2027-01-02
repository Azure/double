//! What a connection's shared access signatures let it open. A signature covers the resource its
//! `sr` names and every resource under that one, until the time its `se` names, as
//! [Authenticate access to Event Hubs resources using shared access
//! signatures](https://learn.microsoft.com/azure/event-hubs/authenticate-shared-access-signature)
//! describes. [`Claims`] checks the signatures.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use azure_double_amqp::{Claims, Grant, SigningRule, Status};
use azure_double_provider::namespaces::ROOT_RULE;

use crate::hubs::Hubs;

/// The namespace a connection opened, and the signatures its client put on `$cbs`.
pub(crate) struct Tokens {
    hubs: Arc<Hubs>,
    claims: Claims,
}

impl Tokens {
    pub(crate) fn new(hubs: Arc<Hubs>) -> Self {
        Self {
            hubs,
            claims: Claims::default(),
        }
    }

    /// Notes the namespace that the first label of `hostname` names.
    pub(crate) fn open(&mut self, hostname: Option<&str>) {
        self.claims.open(hostname);
    }

    /// Checks the shared access signature `token`, and reads what it covers.
    pub(crate) fn verify(&self, token: &str) -> Result<Grant, &'static str> {
        self.claims
            .verify(token, self.hubs.clock.now(), |name| rule(&self.hubs, name))
    }

    /// Adds what a valid `token` covers to what the connection can open, and returns the `$cbs`
    /// node's answer.
    pub(crate) fn put(&mut self, token_type: &str, token: &str) -> Status {
        let hubs = &self.hubs;
        let missing = |namespace: &str, hub: &str| {
            (!hub.is_empty() && hubs.event_hub(namespace, hub).is_none())
                .then(|| format!("{namespace}/{hub}"))
        };
        self.claims
            .authorize(
                token_type,
                token,
                hubs.clock.now(),
                |name| rule(hubs, name),
                missing,
            )
            .map_or_else(|refused| refused, |()| Status::new(200, "OK"))
    }

    /// The namespace of the connection's tokens, when one of them covers `path` now.
    pub(crate) fn covering(&self, path: &str) -> Result<&str, String> {
        let namespace = self.claims.namespace()?;
        if let Some(found) = self.hubs.namespace(namespace) {
            self.claims.check_namespace(&found.operation)?;
        }
        let wanted = path.to_ascii_lowercase();
        let now = self
            .hubs
            .clock
            .now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        if self
            .claims
            .paths()
            .any(|(scope, expiry)| expiry > now && covers(scope, &wanted))
        {
            Ok(namespace)
        } else {
            Err(format!(
                "No shared access signature on $cbs covers '{namespace}/{path}', or it expired."
            ))
        }
    }
}

/// The authorization rule of the namespace `name`, when the namespace exists.
fn rule(hubs: &Hubs, name: &str) -> Option<SigningRule> {
    let namespace = hubs.namespace(name)?;
    Some(SigningRule {
        name: ROOT_RULE,
        keys: namespace.keys.clone(),
        created_by: namespace.operation.clone(),
    })
}

/// Whether the path `scope` is the path `wanted` or one above it. Both are in lowercase.
pub(crate) fn covers(scope: &str, wanted: &str) -> bool {
    scope.is_empty()
        || wanted
            .strip_prefix(scope)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::covers;

    #[test]
    fn a_signature_covers_its_path_and_the_paths_under_it() {
        let hub = "telemetry";
        let partition = "telemetry/consumergroups/$default/partitions/0";
        assert!(covers("", hub) && covers("", partition));
        assert!(covers(hub, hub) && covers(hub, partition));
        assert!(covers(partition, partition));
        assert!(!covers(partition, hub));
        assert!(!covers(
            partition,
            "telemetry/consumergroups/$default/partitions/01"
        ));
        assert!(!covers("tele", hub));
    }
}
