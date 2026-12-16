//! The origin of the vault a request reaches.

use std::borrow::Cow;

use azure_double_provider::Call;
use azure_double_provider::http::header::HOST;

/// The origin of the vault that `call` reaches, given the Key Vault listener's `origin`. A
/// wildcard origin such as `https://*.vault.localhost:7404/` serves every vault, each at its own
/// name, as the public cloud serves each vault at `<vault-name>.vault.azure.net`. The vault's
/// name from the request's target takes the place of the `*`, in lowercase, so identifiers and
/// links name the vault the client reached. Any other origin, or a target that the wildcard
/// doesn't match, leaves the origin as it is.
pub(crate) fn vault_origin<'a>(origin: &'a str, call: &Call<'_>) -> Cow<'a, str> {
    let target = call.request.uri().host().or_else(|| {
        call.request
            .headers()
            .get(HOST)
            .and_then(|host| host.to_str().ok())
    });
    with_vault(origin, target)
}

fn with_vault<'a>(origin: &'a str, target: Option<&str>) -> Cow<'a, str> {
    let Some((scheme, rest)) = origin.split_once("://*.") else {
        return Cow::Borrowed(origin);
    };
    let suffix = rest.split([':', '/']).next().unwrap_or_default();
    let vault = target.and_then(|target| {
        let name = target.split(':').next()?;
        let (vault, under) = name.split_once('.')?;
        let valid = !vault.is_empty()
            && vault
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        (valid && under.eq_ignore_ascii_case(suffix)).then_some(vault)
    });
    vault.map_or(Cow::Borrowed(origin), |vault| {
        Cow::Owned(format!("{scheme}://{}.{rest}", vault.to_ascii_lowercase()))
    })
}

#[cfg(test)]
mod tests {
    use super::with_vault;

    const WILDCARD: &str = "https://*.vault.localhost:7404/";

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
}
