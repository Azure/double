//! The vault an instance serves: its one name, and the origin of the vault a request reaches.

use std::borrow::Cow;
use std::net::IpAddr;

use azure_double_provider::Call;
use azure_double_provider::authority::{normalize_name, target_name, wildcard_target_matches};
use azure_double_provider::http::Request;

/// An origin such as `https://contoso.vault.localhost:7404/` in parts.
struct Parts<'a> {
    /// The scheme, such as `https`.
    scheme: &'a str,
    /// The host as the origin writes it, such as `*.vault.localhost` or `[::1]`.
    host: &'a str,
    /// The rest after the host: the port, if any, and the path.
    tail: &'a str,
}

impl<'a> Parts<'a> {
    fn of(origin: &'a str) -> Option<Self> {
        let (scheme, rest) = origin.split_once("://")?;
        let end = if rest.starts_with('[') {
            rest.find(']')? + 1
        } else {
            rest.find([':', '/']).unwrap_or(rest.len())
        };
        let (host, tail) = rest.split_at(end);
        Some(Self { scheme, host, tail })
    }

    /// The host as a request names it: lowercase, without IPv6 brackets or a trailing dot.
    fn name(&self) -> String {
        let host = self
            .host
            .strip_prefix('[')
            .and_then(|inner| inner.strip_suffix(']'))
            .unwrap_or(self.host);
        normalize_name(host)
    }
}

/// Whether `name` follows Azure's naming rules for a vault: 3 to 24 letters, digits and hyphens,
/// starting with a letter, ending with a letter or digit, without consecutive hyphens
/// (<https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault>).
fn is_vault_name(name: &str) -> bool {
    (3..=24).contains(&name.len())
        && name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name.ends_with(|last: char| last.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !name.contains("--")
}

/// Whether a configuration's `vaultName` fits the Key Vault listener's `origin`. Under a wildcard
/// origin such as `https://*.vault.localhost:7404/` the name is required, because it chooses the
/// one name under the wildcard that the instance serves, and follows Azure's vault naming rules.
/// Under a concrete origin the origin's host names the vault, so a name is optional and, when
/// given, equals the host's first label in any case.
pub(crate) fn accepts_vault_name(origin: Option<&str>, name: Option<&serde_json::Value>) -> bool {
    let wildcard = origin
        .and_then(Parts::of)
        .is_some_and(|parts| parts.host.starts_with("*."));
    let Some(name) = name else {
        return !wildcard;
    };
    let Some(name) = name.as_str().filter(|name| is_vault_name(name)) else {
        return false;
    };
    wildcard
        || origin.and_then(Parts::of).is_none_or(|parts| {
            parts
                .name()
                .split('.')
                .next()
                .is_some_and(|label| label.eq_ignore_ascii_case(name))
        })
}

/// Whether the instance's one vault answers a request that targets `target`, a name as
/// [`target_name`] gives it. Under a concrete origin the vault answers at the origin's host.
/// Under a wildcard origin it answers only at `vault_name`, the configured `vaultName`, in the
/// wildcard's place, so it answers no name before a configuration names it. A request that
/// targets an IP address reaches the vault under either origin.
pub(crate) fn serves(origin: &str, vault_name: Option<&str>, target: &str) -> bool {
    if target.parse::<IpAddr>().is_ok() {
        return true;
    }
    let Some(parts) = Parts::of(origin) else {
        return false;
    };
    let host = parts.name();
    match host.strip_prefix("*.") {
        Some(suffix) => vault_name.is_some_and(|name| {
            wildcard_target_matches(&host, target)
                && target
                    .strip_suffix(suffix)
                    .and_then(|label| label.strip_suffix('.'))
                    .is_some_and(|label| label.eq_ignore_ascii_case(name))
        }),
        None => target == host,
    }
}

/// The host of the instance's one vault, as [`serves`] answers it: the origin's host under a
/// concrete origin, and `vault_name` in the wildcard's place, in lowercase, under a wildcard
/// origin. A wildcard origin without a configured name serves no vault yet, so it has none.
pub(crate) fn served_host(origin: &str, vault_name: Option<&str>) -> Option<String> {
    let host = Parts::of(origin)?.name();
    match host.strip_prefix("*.") {
        Some(suffix) => vault_name.map(|name| format!("{}.{suffix}", name.to_ascii_lowercase())),
        None => Some(host),
    }
}

/// The origin of the vault that `call` reaches, given the Key Vault listener's `origin`. Under a
/// wildcard origin such as `https://*.vault.localhost:7404/` the vault's name from the request's
/// target takes the place of the `*`, in lowercase, so identifiers and links name the vault the
/// client reached, as the public cloud serves each vault at `<vault-name>.vault.azure.net`. Any
/// other origin, or a target that the wildcard doesn't match, leaves the origin as it is.
pub(crate) fn vault_origin<'a>(origin: &'a str, call: &Call<'_>) -> Cow<'a, str> {
    with_vault(origin, call.request)
}

fn with_vault<'a, B>(origin: &'a str, request: &Request<B>) -> Cow<'a, str> {
    let Some(Parts { scheme, host, tail }) = Parts::of(origin) else {
        return Cow::Borrowed(origin);
    };
    if host.starts_with("*.")
        && let Some(name) = target_name(request)
        && wildcard_target_matches(host, &name)
    {
        return Cow::Owned(format!("{scheme}://{name}{tail}"));
    }
    Cow::Borrowed(origin)
}
#[cfg(test)]
mod tests {
    use azure_double_provider::http::Request;

    use serde_json::json;

    use super::{accepts_vault_name, served_host, serves, with_vault as render};

    const WILDCARD: &str = "https://*.vault.localhost:7404/";

    fn with_vault<'a>(origin: &'a str, target: Option<&str>) -> std::borrow::Cow<'a, str> {
        let mut request = Request::get("/");
        if let Some(target) = target {
            request = request.header("host", target);
        }
        let request = request.body(()).expect("a request");
        render(origin, &request)
    }

    #[test]
    fn a_wildcard_origin_names_the_vault_the_request_reaches() {
        assert_eq!(
            with_vault(WILDCARD, Some("contoso.vault.localhost:7404")),
            "https://contoso.vault.localhost:7404/"
        );
        assert_eq!(
            with_vault(WILDCARD, Some("Fabrikam-1.Vault.LocalHost")),
            "https://fabrikam-1.vault.localhost:7404/"
        );
        assert_eq!(
            with_vault(
                "https://*.vault.localhost/",
                Some("contoso.vault.localhost")
            ),
            "https://contoso.vault.localhost/"
        );
    }

    #[test]
    fn an_unmatched_target_or_a_concrete_origin_leaves_the_origin_as_it_is() {
        for target in [
            None,
            Some("vault.localhost:7404"),
            Some("a.b.vault.localhost:7404"),
            Some(".vault.localhost:7404"),
            Some("contoso.keys.localhost:7404"),
            Some("con\"toso.vault.localhost:7404"),
            Some("127.0.0.1:7404"),
        ] {
            assert_eq!(with_vault(WILDCARD, target), WILDCARD, "{target:?}");
        }
        let concrete = "https://contoso.vault.localhost:7404/";
        assert_eq!(
            with_vault(concrete, Some("fabrikam.vault.localhost:7404")),
            concrete
        );
        assert_eq!(
            with_vault("http://localhost:7404/", Some("localhost:7404")),
            "http://localhost:7404/"
        );
    }

    #[test]
    fn a_concrete_origin_serves_its_host_and_ip_addresses() {
        for origin in ["https://localhost:7404/", "https://LocalHost.:7404"] {
            assert!(serves(origin, None, "localhost"), "{origin}");
            assert!(serves(origin, Some("other"), "localhost"), "{origin}");
            assert!(serves(origin, None, "127.0.0.1"), "{origin}");
            assert!(
                !serves(origin, None, "fabrikam.vault.localhost"),
                "{origin}"
            );
        }
        assert!(serves("https://[::1]:7404/", None, "::1"));
        assert!(!serves("https://[::1]:7404/", None, "localhost"));
    }

    #[test]
    fn a_wildcard_origin_serves_only_the_configured_name() {
        assert!(serves(WILDCARD, Some("Contoso"), "contoso.vault.localhost"));
        assert!(serves(WILDCARD, Some("contoso"), "127.0.0.1"));
        for target in [
            "fabrikam.vault.localhost",
            "contoso-2.vault.localhost",
            "contoso.keys.localhost",
            "vault.localhost",
            "a.contoso.vault.localhost",
        ] {
            assert!(!serves(WILDCARD, Some("contoso"), target), "{target}");
        }
        assert!(!serves(WILDCARD, None, "contoso.vault.localhost"));
    }

    #[test]
    fn the_served_host_is_the_one_name_the_vault_answers() {
        assert_eq!(
            served_host(WILDCARD, Some("Contoso")).as_deref(),
            Some("contoso.vault.localhost")
        );
        assert_eq!(served_host(WILDCARD, None), None);
        assert_eq!(
            served_host("https://LocalHost.:7404/", Some("other")).as_deref(),
            Some("localhost")
        );
        assert_eq!(
            served_host("https://[::1]:7404/", None).as_deref(),
            Some("::1")
        );
    }

    #[test]
    fn the_vault_name_fits_the_origin() {
        let name = |value: &str| Some(json!(value));
        assert!(accepts_vault_name(
            Some(WILDCARD),
            name("Contoso-1").as_ref()
        ));
        for refused in [
            None,
            name("ab"),
            name("1abc"),
            name("abc-"),
            name("a--b"),
            Some(json!(7)),
        ] {
            assert!(
                !accepts_vault_name(Some(WILDCARD), refused.as_ref()),
                "{refused:?}"
            );
        }
        let concrete = Some("https://contoso.vault.localhost:7404/");
        assert!(accepts_vault_name(concrete, None));
        assert!(accepts_vault_name(concrete, name("CONTOSO").as_ref()));
        assert!(!accepts_vault_name(concrete, name("fabrikam").as_ref()));
        assert!(!accepts_vault_name(
            Some("https://[::1]:7404/"),
            name("abc").as_ref()
        ));
        assert!(accepts_vault_name(None, name("abc").as_ref()));
    }
}
