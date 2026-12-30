//! The shared access signatures that a client puts on the `$cbs` node of one connection, and what
//! they cover. A signature is an HMAC-SHA256 made with a key of an authorization rule, as [Service
//! Bus access control with Shared Access
//! Signatures](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-sas) and
//! [Authenticate access to Event Hubs resources using shared access
//! signatures](https://learn.microsoft.com/azure/event-hubs/authenticate-shared-access-signature)
//! describe.
//!
//! [`Claims`] checks each signature and keeps the paths they are for. The service looks up its own
//! namespaces, keys, and entities, and decides which paths open a link.

use std::collections::BTreeMap;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::percent_decode_str;
use ring::hmac;

use crate::cbs::Status;
use crate::values::missing_entity;

/// The token types a client puts on the `$cbs` node with a shared access signature.
pub const TOKEN_TYPES: [&str; 2] = ["servicebus.windows.net:sastoken", "jwt"];

/// An authorization rule of a namespace, whose keys sign shared access signatures.
#[derive(Clone)]
pub struct SigningRule {
    /// The rule's name, which a signature names in any letter case.
    pub name: &'static str,
    /// The primary and the secondary key, either of which signs.
    pub keys: [String; 2],
    /// The ID of the operation that created the namespace, which tells it from a later one of the
    /// same name. It is empty for a service whose namespaces can't be deleted.
    pub created_by: String,
}

impl fmt::Debug for SigningRule {
    /// Leaves out the keys, so that a log line can't disclose them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SigningRule")
            .field("name", &self.name)
            .field("created_by", &self.created_by)
            .finish_non_exhaustive()
    }
}

/// What a valid shared access signature covers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Grant {
    /// The namespace, in lowercase.
    pub namespace: String,
    /// The [`SigningRule::created_by`] of the rule whose key made the signature.
    pub created_by: String,
    /// The path in the namespace, in lowercase, which is empty for the whole namespace.
    pub path: String,
    /// When the signature expires, in Unix seconds.
    pub expiry: u64,
}

/// The namespace that a connection opened, the namespace its client put a valid signature for, and
/// the paths in it that its signatures are for.
///
/// A namespace that is deleted and created again under the same name has other keys, so what the
/// earlier one's signatures cover doesn't carry over.
#[derive(Debug, Default)]
pub struct Claims {
    opened: Option<String>,
    namespace: Option<String>,
    /// The operation that created the namespace whose keys made the signatures.
    created_by: String,
    /// When the latest signature for each path expires, in Unix seconds.
    paths: BTreeMap<String, u64>,
}

impl Claims {
    /// Notes the namespace that the first label of `hostname` names, the only one whose signatures
    /// the connection takes afterward. Without a label, it takes those of any namespace.
    pub fn open(&mut self, hostname: Option<&str>) {
        self.opened = hostname
            .and_then(|host| host.split('.').next())
            .filter(|label| !label.is_empty())
            .map(str::to_ascii_lowercase);
    }

    /// Checks the shared access signature `token` at the time `now`, and reads what it covers.
    /// `rule` finds the authorization rule of a namespace, named in lowercase.
    ///
    /// # Errors
    ///
    /// The reason that the signature isn't valid.
    pub fn verify(
        &self,
        token: &str,
        now: SystemTime,
        rule: impl FnOnce(&str) -> Option<SigningRule>,
    ) -> Result<Grant, &'static str> {
        let body = token
            .strip_prefix("SharedAccessSignature ")
            .ok_or("The token isn't a shared access signature.")?;
        let field = |name: &str| {
            body.split('&')
                .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
        };
        let (Some(resource), Some(signature), Some(expiry), Some(rule_name)) =
            (field("sr"), field("sig"), field("se"), field("skn"))
        else {
            return Err("The shared access signature needs sr, sig, se and skn.");
        };
        let (namespace, path) = scope_of(&percent_decode_str(resource).decode_utf8_lossy())
            .ok_or("The shared access signature's sr names no namespace.")?;
        if self
            .opened
            .as_ref()
            .is_some_and(|opened| *opened != namespace)
        {
            return Err("The shared access signature is for another namespace.");
        }
        let rule = rule(&namespace).ok_or("The namespace doesn't exist.")?;
        if !rule_name.eq_ignore_ascii_case(rule.name) {
            return Err("The namespace has no authorization rule of that name.");
        }
        let expiry: u64 = expiry.parse().map_err(|_number| "The se isn't a number.")?;
        let now = now
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        if expiry <= now {
            return Err("The shared access signature expired.");
        }
        let signature = STANDARD
            .decode(percent_decode_str(signature).decode_utf8_lossy().as_bytes())
            .map_err(|_base64| "The sig isn't base64.")?;
        let signed = format!("{resource}\n{expiry}");
        let valid = rule.keys.iter().any(|key| {
            let key = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
            hmac::verify(&key, signed.as_bytes(), &signature).is_ok()
        });
        if valid {
            Ok(Grant {
                namespace,
                created_by: rule.created_by,
                path,
                expiry,
            })
        } else {
            Err("The shared access signature's sig doesn't match a key of the rule.")
        }
    }

    /// Adds what a valid `token` covers to what the connection can open. A token for another
    /// namespace, or for a later one of the same name, replaces the earlier ones. `missing` gets
    /// the token's namespace and the first segment of its path, which is empty for a token for the
    /// whole namespace, and names the entity that the token needs and that doesn't exist, if any.
    ///
    /// # Errors
    ///
    /// The `$cbs` node's answer to a token that adds nothing: `400` for a token type other than
    /// [`TOKEN_TYPES`], `401` for a signature that isn't valid, and `404` for an entity that
    /// doesn't exist, as Azure answers one.
    pub fn authorize(
        &mut self,
        token_type: &str,
        token: &str,
        now: SystemTime,
        rule: impl FnOnce(&str) -> Option<SigningRule>,
        missing: impl FnOnce(&str, &str) -> Option<String>,
    ) -> Result<(), Status> {
        if !TOKEN_TYPES.contains(&token_type) {
            return Err(Status::new(
                400,
                format!("The token type '{token_type}' isn't served."),
            ));
        }
        let Grant {
            namespace,
            created_by,
            path,
            expiry,
        } = self
            .verify(token, now, rule)
            .map_err(|reason| Status::new(401, reason))?;
        let entity = path.split('/').next().unwrap_or_default();
        if let Some(entity) = missing(&namespace, entity) {
            return Err(Status::new(404, missing_entity(&entity)));
        }
        if self.namespace.as_ref() != Some(&namespace) || self.created_by != created_by {
            self.paths.clear();
        }
        self.namespace = Some(namespace);
        self.created_by = created_by;
        self.paths.insert(path, expiry);
        Ok(())
    }

    /// The namespace, in lowercase, that the connection's signatures are for.
    ///
    /// # Errors
    ///
    /// The description of the error for a link of a client that put no valid signature.
    pub fn namespace(&self) -> Result<&str, &'static str> {
        self.namespace
            .as_deref()
            .ok_or("Put a valid shared access signature on $cbs before attaching a link.")
    }

    /// Checks that a key of the namespace that the operation `created_by` created made the
    /// connection's signatures, and not a key of an earlier namespace of the same name.
    ///
    /// # Errors
    ///
    /// The description of the error for a link when a key of an earlier namespace made the
    /// signatures.
    pub fn check_namespace(&self, created_by: &str) -> Result<(), &'static str> {
        if self.created_by == created_by {
            Ok(())
        } else {
            Err(
                "The namespace was deleted and created again. Put a signature made with one of its new keys on $cbs before attaching a link.",
            )
        }
    }

    /// Each path in the namespace that a signature is for, in lowercase, with when the latest one
    /// for it expires, in Unix seconds. The empty path is the whole namespace.
    pub fn paths(&self) -> impl Iterator<Item = (&str, u64)> {
        self.paths
            .iter()
            .map(|(path, expiry)| (path.as_str(), *expiry))
    }

    /// Whether a signature is for `path` itself, in any letter case. A signature for the whole
    /// namespace is for the empty path only.
    #[must_use]
    pub fn names(&self, path: &str) -> bool {
        self.paths.contains_key(&path.to_ascii_lowercase())
    }
}

/// The namespace and the path an `sr` names, in lowercase: the first label of its host and what
/// follows the host, as in `amqps://<namespace>.servicebus.windows.net/<entity>`. The path is empty
/// when the `sr` names the whole namespace.
fn scope_of(resource: &str) -> Option<(String, String)> {
    let rest = resource
        .split_once("://")
        .map_or(resource, |(_, rest)| rest);
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.split(':').next()?;
    let label = host.split('.').next()?;
    (!label.is_empty() && host.contains('.')).then(|| {
        (
            label.to_ascii_lowercase(),
            path.trim_matches('/').to_ascii_lowercase(),
        )
    })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    use ring::hmac;

    use super::{Claims, SigningRule, TOKEN_TYPES, scope_of};

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    /// The rule of each namespace other than `missing`.
    fn rule(namespace: &str) -> Option<SigningRule> {
        (namespace != "missing").then(|| SigningRule {
            name: "Root",
            keys: ["first".to_owned(), "second".to_owned()],
            created_by: "creation".to_owned(),
        })
    }

    /// A signature made with `key` for `path` in `namespace`, which expires at `expiry`.
    fn signature(namespace: &str, path: &str, key: &str, expiry: u64) -> String {
        let resource = format!("amqps://{namespace}.example.test/{path}");
        let resource = utf8_percent_encode(&resource, NON_ALPHANUMERIC).to_string();
        let key = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
        let signature =
            STANDARD.encode(hmac::sign(&key, format!("{resource}\n{expiry}").as_bytes()));
        let signature = utf8_percent_encode(&signature, NON_ALPHANUMERIC);
        format!("SharedAccessSignature sr={resource}&sig={signature}&se={expiry}&skn=root")
    }

    /// The code that refuses `token` at 10 seconds, in namespaces whose only entity is `events`.
    fn put(claims: &mut Claims, token_type: &str, token: &str) -> Option<i32> {
        let missing = |namespace: &str, entity: &str| {
            (!["", "events"].contains(&entity)).then(|| format!("{namespace}/{entity}"))
        };
        claims
            .authorize(token_type, token, at(10), rule, missing)
            .err()
            .map(|status| status.code)
    }

    #[test]
    fn a_resource_names_the_first_label_of_its_host_and_a_path() {
        let scope = |namespace: &str, path: &str| Some((namespace.to_owned(), path.to_owned()));
        assert_eq!(
            scope_of("amqps://Orders.service-bus.azure-double.localhost/Queue/"),
            scope("orders", "queue")
        );
        assert_eq!(
            scope_of("sb://orders.servicebus.windows.net:5671"),
            scope("orders", "")
        );
        assert_eq!(scope_of("amqps://localhost/queue"), None);
        assert_eq!(scope_of("orders"), None);
    }

    #[test]
    fn a_refused_token_adds_no_path() {
        let mut claims = Claims::default();
        claims.open(Some("Orders.example.test"));
        let valid = signature("orders", "", "first", 60);
        assert_eq!(put(&mut claims, "another", &valid), Some(400));
        for token in [
            "a token".to_owned(),
            signature("orders", "", "third", 60),
            signature("orders", "", "first", 10),
            signature("billing", "", "first", 60),
        ] {
            assert_eq!(put(&mut claims, TOKEN_TYPES[0], &token), Some(401));
        }
        let unknown = signature("orders", "other/node", "first", 60);
        assert_eq!(put(&mut claims, TOKEN_TYPES[0], &unknown), Some(404));
        assert_eq!(claims.namespace().ok(), None);
        assert_eq!(claims.paths().next(), None);
    }

    #[test]
    fn each_path_has_the_expiry_of_its_latest_token_until_another_namespace_replaces_it() {
        let mut claims = Claims::default();
        for token in [
            signature("orders", "", "first", 60),
            signature("orders", "Events/Node", "second", 60),
            signature("orders", "", "second", 90),
        ] {
            assert_eq!(put(&mut claims, TOKEN_TYPES[1], &token), None);
        }
        assert_eq!(claims.namespace(), Ok("orders"));
        let paths: Vec<_> = claims.paths().collect();
        assert_eq!(paths, [("", 90), ("events/node", 60)]);
        for (path, named) in [
            ("", true),
            ("EVENTS/node", true),
            ("events", false),
            ("events/node/other", false),
        ] {
            assert_eq!(claims.names(path), named, "{path}");
        }
        let billing = signature("billing", "events", "first", 60);
        assert_eq!(put(&mut claims, TOKEN_TYPES[0], &billing), None);
        assert_eq!(claims.namespace(), Ok("billing"));
        assert_eq!(claims.paths().collect::<Vec<_>>(), [("events", 60)]);
    }

    #[test]
    fn a_namespace_created_again_replaces_the_paths_of_the_earlier_one() {
        let mut claims = Claims::default();
        let earlier = signature("orders", "", "first", 60);
        assert_eq!(put(&mut claims, TOKEN_TYPES[0], &earlier), None);
        assert_eq!(claims.check_namespace("creation"), Ok(()));
        assert!(claims.check_namespace("later").is_err());

        let later = |_: &str| {
            Some(SigningRule {
                name: "Root",
                keys: ["third".to_owned(), "fourth".to_owned()],
                created_by: "later".to_owned(),
            })
        };
        let mut authorize = |token: &str| {
            claims
                .authorize(TOKEN_TYPES[0], token, at(10), later, |_, _| None)
                .map_err(|status| status.code)
        };
        assert_eq!(authorize(&earlier), Err(401));
        assert_eq!(
            authorize(&signature("orders", "events", "third", 60)),
            Ok(())
        );
        assert_eq!(claims.check_namespace("later"), Ok(()));
        assert!(claims.check_namespace("creation").is_err());
        assert_eq!(claims.paths().collect::<Vec<_>>(), [("events", 60)]);
    }

    #[test]
    fn a_namespace_that_does_not_exist_has_no_rule() {
        let token = signature("missing", "", "first", 60);
        assert_eq!(
            Claims::default().verify(&token, at(10), rule),
            Err("The namespace doesn't exist.")
        );
    }
}
