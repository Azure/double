//! The origin of the vault a request reaches.

use std::borrow::Cow;

use azure_double_provider::Call;
use azure_double_provider::authority::{target_name, wildcard_target_matches};
use azure_double_provider::http::Request;

/// The origin of the vault that `call` reaches, given the Key Vault listener's `origin`. A
/// wildcard origin such as `https://*.vault.azure-double.localhost:7404/` serves every vault, each at its own
/// name, as the public cloud serves each vault at `<vault-name>.vault.azure.net`. The vault's
/// name from the request's target takes the place of the `*`, in lowercase, so identifiers and
/// links name the vault the client reached. Any other origin, or a target that the wildcard
/// doesn't match, leaves the origin as it is.
pub(crate) fn vault_origin<'a>(origin: &'a str, call: &Call<'_>) -> Cow<'a, str> {
    with_vault(origin, call.request)
}

fn with_vault<'a, B>(origin: &'a str, request: &Request<B>) -> Cow<'a, str> {
    let Some((scheme, rest)) = origin.split_once("://") else {
        return Cow::Borrowed(origin);
    };
    let (pattern, tail) = rest.split_at(rest.find([':', '/']).unwrap_or(rest.len()));
    if pattern.starts_with("*.")
        && let Some(name) = target_name(request)
        && wildcard_target_matches(pattern, &name)
    {
        return Cow::Owned(format!("{scheme}://{name}{tail}"));
    }
    Cow::Borrowed(origin)
}

#[cfg(test)]
mod tests {
    use azure_double_provider::http::Request;

    use super::with_vault as render;

    const WILDCARD: &str = "https://*.vault.azure-double.localhost:7404/";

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
            with_vault(WILDCARD, Some("contoso.vault.azure-double.localhost:7404")),
            "https://contoso.vault.azure-double.localhost:7404/"
        );
        assert_eq!(
            with_vault(WILDCARD, Some("Fabrikam-1.Vault.Azure-Double.LocalHost")),
            "https://fabrikam-1.vault.azure-double.localhost:7404/"
        );
        assert_eq!(
            with_vault(
                "https://*.vault.azure-double.localhost/",
                Some("contoso.vault.azure-double.localhost")
            ),
            "https://contoso.vault.azure-double.localhost/"
        );
    }

    #[test]
    fn an_unmatched_target_or_a_concrete_origin_leaves_the_origin_as_it_is() {
        for target in [
            None,
            Some("vault.azure-double.localhost:7404"),
            Some("a.b.vault.azure-double.localhost:7404"),
            Some(".vault.azure-double.localhost:7404"),
            Some("contoso.keys.azure-double.localhost:7404"),
            Some("con\"toso.vault.azure-double.localhost:7404"),
            Some("127.0.0.1:7404"),
        ] {
            assert_eq!(with_vault(WILDCARD, target), WILDCARD, "{target:?}");
        }
        let concrete = "https://contoso.vault.azure-double.localhost:7404/";
        assert_eq!(
            with_vault(concrete, Some("fabrikam.vault.azure-double.localhost:7404")),
            concrete
        );
        assert_eq!(
            with_vault("http://localhost:7404/", Some("localhost:7404")),
            "http://localhost:7404/"
        );
    }
}
