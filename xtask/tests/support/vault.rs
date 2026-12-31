//! The sources of one pinned service, `vault`, for the tests that write its coverage tables.

pub(crate) const REGISTRY: &str = r#"services:
  - short: vault
    name: Vault
    provider_crate: vault-provider
    paths:
      - docs/services/vault/**
    spec:
      name: Vault secrets
      commit: 0123456789abcdef0123456789abcdef01234567
      api_version: "7.5"
      files:
        - specification/vault/stable/7.5/secrets.json
"#;

/// The pinned specification's snapshot: `SetSecret`, then any operation that `more` adds.
macro_rules! snapshot {
    ($($more:literal)?) => {
        concat!(
            r#"{
  "services": [
    {
      "api_version": "7.5",
      "commit": "0123456789abcdef0123456789abcdef01234567",
      "files": ["specification/vault/stable/7.5/secrets.json"],
      "newer_stable": ["specification/vault/stable/7.6/secrets.json"],
      "operations": [
        {"file": "specification/vault/stable/7.5/secrets.json", "id": "SetSecret", "line": 5, "method": "PUT", "path": "/secrets/{name}"}"#,
            $($more,)?
            r#"
      ],
      "short": "vault"
    }
  ]
}
"#
        )
    };
}
pub(crate) use snapshot;

pub(crate) const ROUTES: &str = r#"pub fn routes() -> Vec<Route> {
    vec![Route { id: "set", host: Host::KeyVault, method: Method::PUT, path: "/secrets/{name}", operation: Some("SetSecret") }]
}
"#;

pub(crate) const TEST: &str = "// covers: vault SetSecret\n#[test]\nfn sets_a_secret() {}\n";

pub(crate) const PAGE: &str = "# Vault\n\n## Full Vault Operation Reference\n\n<!-- operations:start -->\n<!-- operations:end -->\n\nAfter.\n";

/// The coverage summary, with any rows that `rows` adds to the table under Not Emulated.
macro_rules! summary {
    ($($rows:literal)?) => {
        concat!(
            "# Coverage\n\n<!-- coverage:start -->\n<!-- coverage:end -->\n\nAfter the counts.\n\n<!-- not-emulated:start -->\n| Area | Services |\n|---|---|\n",
            $($rows,)?
            "<!-- not-emulated:end -->\n"
        )
    };
}
pub(crate) use summary;
