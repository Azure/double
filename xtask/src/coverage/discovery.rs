//! Compares the operations that a page lists by hand with the endpoints that the service's
//! discovery document names.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::check::segments;
use super::listed::fits;
use crate::operations;

/// The saved endpoints of a service's live discovery document, the file `discovery.json` beside
/// the service's page.
#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Discovery {
    /// The URL of the live document.
    source: String,
    /// The URL of each endpoint by its name in the document.
    endpoints: BTreeMap<String, String>,
}

/// Reads the saved endpoints in `text`, the file `file`.
///
/// # Errors
///
/// Returns an error when the text isn't a saved document, names no endpoint, or has a `source` or an
/// endpoint that isn't an `https` URL.
pub(super) fn from_text(file: &str, text: &str) -> Result<Discovery, String> {
    let saved: Discovery = serde_json::from_str(text)
        .map_err(|error| format!("{file} isn't a saved discovery document: {error}."))?;
    if !saved.source.starts_with("https://") {
        return Err(format!(
            "{file} has the `source` `{}`. Write a URL that starts with `https://`.",
            saved.source
        ));
    }
    saved.paths(file)?;
    Ok(saved)
}

impl Discovery {
    /// Reads the live document again through `fetch`, which returns the body of a URL.
    pub(super) fn refresh(
        self,
        fetch: &dyn Fn(&str) -> Result<String, String>,
    ) -> Result<Self, String> {
        let source = self.source;
        let document: Map<String, Value> = serde_json::from_str(&fetch(&source)?)
            .map_err(|error| format!("The body of {source} isn't a JSON object: {error}."))?;
        let endpoints: BTreeMap<String, String> = document
            .into_iter()
            .filter(|(name, _)| name.ends_with("_endpoint") || name == "jwks_uri")
            .map(|(name, url)| match url {
                Value::String(url) => (name, url),
                // `paths` refuses the text of any other value.
                other => (name, other.to_string()),
            })
            .collect();
        let name = format!("The discovery document {source}");
        let live = Self { source, endpoints };
        live.paths(&name)?;
        Ok(live)
    }

    /// The name and path of each endpoint, or an error when the document names none or gives one a
    /// value that isn't a URL with a path. `document` is what an error calls the document.
    fn paths(&self, document: &str) -> Result<Vec<(&str, &str)>, String> {
        if self.endpoints.is_empty() {
            return Err(format!("{document} names no endpoint."));
        }
        self.endpoints
            .iter()
            .map(|(name, url)| {
                let path = path(url).ok_or_else(|| {
                    format!(
                        "{document} gives `{name}` the value `{url}`, which isn't an `https://` URL with a host and a path."
                    )
                })?;
                Ok((name.as_str(), path))
            })
            .collect()
    }

    /// The text of the saved file.
    pub(super) fn to_text(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self)
            .map(|text| text + "\n")
            .map_err(|error| format!("The endpoints of {} can't be saved: {error}.", self.source))
    }

    /// A finding for each endpoint whose path no operation in `text`, the YAML file `page`, lists.
    /// The document names no methods, so an operation with any method lists the endpoint. `file`
    /// is the saved file.
    pub(super) fn findings(
        &self,
        file: &str,
        page: &str,
        text: &str,
    ) -> Result<Vec<String>, String> {
        let listed = operations::listed(text).map_err(|problem| format!("{page}: {problem}."))?;
        let mut findings = Vec::new();
        for (name, path) in self.paths(file)? {
            let endpoint = segments(path, false);
            if !listed
                .iter()
                .any(|entry| fits(&segments(&entry.path, false), &endpoint))
            {
                findings.push(format!(
                    "{file} has `{name}` at `{path}`, which {page} doesn't list. Add an entry for it, with the status ❌ if Azure Double doesn't serve it, and run `cargo xtask pages`."
                ));
            }
        }
        Ok(findings)
    }
}

/// The path of `url`, an `https` URL, or `None` when it has no host, an invalid port, no path, or
/// only `/`.
fn path(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let rest = &rest[..end];
    let (authority, path) = rest.split_at(rest.find('/')?);
    (names_a_host(authority) && path != "/").then_some(path)
}

/// Whether `authority`, the part of a URL between `https://` and its path, has a host name or IPv4
/// address, and a valid port if it gives one. User information or a port alone isn't a host.
fn names_a_host(authority: &str) -> bool {
    let (user, host) = authority.rsplit_once('@').unwrap_or(("", authority));
    let (host, port) = host.split_once(':').unwrap_or((host, "443"));
    !user.contains(char::is_whitespace)
        && host.starts_with(|first: char| first.is_ascii_alphanumeric())
        && host
            .chars()
            .all(|each| each.is_ascii_alphanumeric() || matches!(each, '.' | '-'))
        && port.chars().all(|each| each.is_ascii_digit())
        && port.parse::<u16>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "docs/services/login/discovery.json";
    const PAGE: &str = "docs/services/login/reference.yaml";
    const SAVED: &str = r#"{
  "source": "https://login.example.com/common/openid-configuration",
  "endpoints": {
    "jwks_uri": "https://login.example.com/common/keys",
    "token_endpoint": "https://login.example.com/common/token?p=1"
  }
}
"#;

    /// The findings for `SAVED` and a page with the operations `items`.
    fn check(items: &str) -> Vec<String> {
        let items = items.replace(
            "        path: ",
            "        summary: Signs in.\n        path: ",
        );
        let text = format!(
            "operations:\n  routes:\n    heading: Operation\n    items:\n{items}statuses:\n  - {{label: served, meaning: Served.}}\n  - {{label: ❌, meaning: Not served.}}\n"
        );
        from_text(FILE, SAVED)
            .unwrap()
            .findings(FILE, PAGE, &text)
            .unwrap()
    }

    #[test]
    fn refresh_saves_each_endpoint_of_the_live_document() {
        let fetch = |url: &str| {
            assert_eq!(url, "https://login.example.com/common/openid-configuration");
            Ok(r#"{
                "token_endpoint": "https://login.example.com/common/token?p=1",
                "issuer": "https://login.example.com/{tenantid}",
                "token_endpoint_auth_methods_supported": ["private_key_jwt"],
                "mtls_endpoint_aliases": {"token_endpoint": "https://mtls.example.com/common/token"},
                "jwks_uri": "https://login.example.com/common/keys"
            }"#
            .to_owned())
        };
        let old = r#"{"source": "https://login.example.com/common/openid-configuration", "endpoints": {"gone_endpoint": "https://login.example.com/gone"}}"#;

        let refreshed = from_text(FILE, old).unwrap().refresh(&fetch).unwrap();

        assert_eq!(refreshed.to_text().unwrap(), SAVED);
    }

    #[test]
    fn a_live_document_without_endpoints_is_refused() {
        let refresh = |body: &str| {
            from_text(FILE, SAVED)
                .unwrap()
                .refresh(&|_| Ok(body.to_owned()))
                .unwrap_err()
        };

        assert_eq!(
            refresh(r#"{"issuer": "https://login.example.com"}"#),
            "The discovery document https://login.example.com/common/openid-configuration names no endpoint."
        );
        assert!(refresh("<html>").contains("isn't a JSON object"));
    }

    #[test]
    fn a_saved_document_without_an_https_source_or_an_endpoint_is_refused() {
        for source in ["-Kevil.cfg", "http://login.example.com/d", ""] {
            let saved = format!(
                r#"{{"source": "{source}", "endpoints": {{"jwks_uri": "https://login.example.com/keys"}}}}"#
            );

            assert_eq!(
                from_text(FILE, &saved).unwrap_err(),
                format!(
                    "docs/services/login/discovery.json has the `source` `{source}`. Write a URL that starts with `https://`."
                )
            );
        }
        assert_eq!(
            from_text(
                FILE,
                r#"{"source": "https://login.example.com/d", "endpoints": {}}"#
            )
            .unwrap_err(),
            "docs/services/login/discovery.json names no endpoint."
        );
    }

    #[test]
    fn an_entry_for_any_tenant_lists_the_endpoint_whatever_its_status() {
        let items = "      - method: GET
        path: /{tenant}/keys
        status: served
      - method: POST
        path: /{tenant}/token
        status: ❌
";

        assert_eq!(check(items), Vec::<String>::new());
    }

    #[test]
    fn an_endpoint_that_the_page_lists_only_for_another_value_fails() {
        let items = "      - method: GET
        path: /common/keys
      - method: POST
        path: /organizations/token
";

        assert_eq!(
            check(items),
            [
                "docs/services/login/discovery.json has `token_endpoint` at `/common/token`, which docs/services/login/reference.yaml doesn't list. Add an entry for it, with the status ❌ if Azure Double doesn't serve it, and run `cargo xtask pages`."
            ]
        );
    }

    #[test]
    fn a_url_without_an_endpoint_path_is_refused() {
        for url in [
            "https://login.example.com",
            "https://login.example.com/",
            "https://login.example.com?next=/common/token",
            "https://login.example.com#/common/token",
            "http://login.example.com/common/token",
            "https:///common/token",
            "https://:443/common/token",
            "https:// /common/token",
            "https://u@/common/token",
            "https://u:p@:443/common/token",
            "https://login.example.com:/common/token",
            "https://login.example.com:port/common/token",
            "https://login.example.com:+443/common/token",
            "https://./common/token",
            "/common/token",
        ] {
            let saved = format!(
                r#"{{"source": "https://login.example.com/d", "endpoints": {{"token_endpoint": "{url}"}}}}"#
            );

            assert_eq!(
                from_text(FILE, &saved).unwrap_err(),
                format!(
                    "docs/services/login/discovery.json gives `token_endpoint` the value `{url}`, which isn't an `https://` URL with a host and a path."
                )
            );
        }
    }

    #[test]
    fn a_path_starts_after_the_host_and_ends_at_the_query_or_fragment() {
        for url in [
            "https://login.example.com/common/token",
            "https://login.example.com/common/token?next=/a",
            "https://login.example.com/common/token#/a?b",
            "https://login.example.com:8443/common/token",
            "https://u:p@login.example.com:8443/common/token",
        ] {
            assert_eq!(path(url), Some("/common/token"), "{url}");
        }
    }

    #[test]
    fn a_live_endpoint_that_isnt_a_url_is_refused() {
        for (value, shown) in [("null", "null"), ("7", "7"), (r#""none""#, "none")] {
            let body = format!(
                r#"{{"jwks_uri": "https://login.example.com/common/keys", "token_endpoint": {value}}}"#
            );

            let error = from_text(FILE, SAVED)
                .unwrap()
                .refresh(&|_| Ok(body.clone()))
                .unwrap_err();

            assert_eq!(
                error,
                format!(
                    "The discovery document https://login.example.com/common/openid-configuration gives `token_endpoint` the value `{shown}`, which isn't an `https://` URL with a host and a path."
                )
            );
        }
    }
}
