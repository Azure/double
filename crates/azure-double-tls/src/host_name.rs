//! How a host name given for a certificate or a listener matches the name a client asks for.

/// Whether `pattern` matches the DNS name `name`, ignoring case.
///
/// A pattern `*.<suffix>` matches a name whose leftmost label is one non-empty label and whose
/// rest is `<suffix>`, as RFC 9525 section 6.3 matches a wildcard in a certificate. It also
/// matches the same wildcard, so two patterns for the same names compare equal. Any other pattern
/// matches only itself.
#[must_use]
pub fn host_matches(pattern: &str, name: &str) -> bool {
    if pattern.eq_ignore_ascii_case(name) {
        return true;
    }
    let Some(suffix) = pattern.strip_prefix("*.") else {
        return false;
    };
    name.split_once('.').is_some_and(|(label, rest)| {
        !label.is_empty() && label != "*" && rest.eq_ignore_ascii_case(suffix)
    })
}

#[cfg(test)]
mod tests {
    use super::host_matches;

    const VAULTS: &str = "*.vault.azure.net";

    #[test]
    fn an_exact_name_matches_itself_in_any_case() {
        assert!(host_matches("graph.microsoft.com", "graph.microsoft.com"));
        assert!(host_matches("graph.microsoft.com", "Graph.Microsoft.COM"));
        assert!(!host_matches(
            "graph.microsoft.com",
            "login.microsoftonline.com"
        ));
        assert!(!host_matches(
            "graph.microsoft.com",
            "x.graph.microsoft.com"
        ));
    }

    #[test]
    fn a_wildcard_matches_one_leftmost_label() {
        assert!(host_matches(VAULTS, "contoso-kv.vault.azure.net"));
        assert!(host_matches(VAULTS, "Fabrikam.Vault.Azure.Net"));
    }

    #[test]
    fn a_wildcard_matches_neither_its_suffix_nor_two_labels() {
        for name in [
            "vault.azure.net",
            ".vault.azure.net",
            "a.b.vault.azure.net",
            "contoso.vault.azure.net.example",
            "contosovault.azure.net",
        ] {
            assert!(!host_matches(VAULTS, name), "{name}");
        }
    }

    #[test]
    fn a_name_matches_a_wildcard_only_as_the_same_wildcard() {
        assert!(host_matches(VAULTS, "*.Vault.Azure.Net"));
        assert!(!host_matches("contoso.vault.azure.net", VAULTS));
    }
}
