//! The suite file: the product's command, the released clients, and the required scenarios.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// Roles the check gives its own containers and directory, so clients can't use them.
const RESERVED: [&str; 5] = ["product", "recorder", "boundary", "readiness", "results"];

/// A versioned suite of required scenarios and the clients that run them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    /// The suite's name, recorded in the report.
    pub name: String,
    /// The suite's version, recorded in the report.
    pub version: String,
    /// The specification pack, relative to this file, that cites each required scenario's source.
    pub pack: String,
    /// The image that runs the check's environment probes and name recorder.
    pub tools: String,
    /// Host names that resolve to the product's loopback address.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// How long the product and service clients have to start listening.
    #[serde(default = "ready_seconds")]
    pub ready_seconds: u64,
    /// Scenarios that must all pass.
    pub required: Vec<String>,
    /// Scenarios left out of the required count, each with its reason.
    #[serde(default)]
    pub excluded: BTreeMap<String, String>,
    /// How the packaged product starts.
    pub product: Product,
    /// The released clients, in start order.
    pub client: Vec<Client>,
}

/// The packaged product's command and the port that shows it is ready.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Product {
    /// Arguments after the image's entry point.
    #[serde(default)]
    pub args: Vec<String>,
    /// The loopback port the product listens on once ready.
    pub ready: u16,
    /// Environment variables for the product.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// A released client: a service that listens on `ready`, or a runner that writes `results`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Client {
    /// The client's role name in the run.
    pub name: String,
    /// The client's released image.
    pub image: String,
    /// Arguments after the image's entry point.
    #[serde(default)]
    pub args: Vec<String>,
    /// Environment variables for the client.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Released versions the client contains, recorded in the report.
    #[serde(default)]
    pub versions: BTreeMap<String, String>,
    /// The command that prints the installed version of each name in `versions`, run in place
    /// of the image's entry point. Required when `versions` is not empty.
    #[serde(default)]
    pub version_command: Vec<String>,
    /// The loopback port a service client listens on once ready.
    pub ready: Option<u16>,
    /// The file in a runner's container that holds its scenario results.
    pub results: Option<String>,
}

const fn ready_seconds() -> u64 {
    60
}

/// Reads a suite and checks that its scenarios and clients are consistent.
pub fn parse(text: &str) -> Result<Suite, String> {
    let suite: Suite = toml::from_str(text).map_err(|e| format!("invalid suite: {e}"))?;
    let required: BTreeSet<_> = suite.required.iter().collect();
    let names: BTreeSet<_> = suite.client.iter().map(|c| c.name.as_str()).collect();
    if required.is_empty() || required.len() != suite.required.len() {
        return Err("the suite needs one or more required scenarios, each listed once".into());
    }
    if let Some(id) = suite
        .required
        .iter()
        .find(|id| suite.excluded.contains_key(*id))
    {
        return Err(format!("scenario {id} is both required and excluded"));
    }
    if names.len() != suite.client.len() || RESERVED.iter().any(|r| names.contains(r)) {
        return Err(format!(
            "client names must be unique and not one of {RESERVED:?}"
        ));
    }
    if let Some(c) = suite
        .client
        .iter()
        .find(|c| c.ready.is_some() == c.results.is_some())
    {
        return Err(format!(
            "client {} needs exactly one of ready or results",
            c.name
        ));
    }
    if let Some(c) = suite
        .client
        .iter()
        .find(|c| !c.versions.is_empty() && c.version_command.is_empty())
    {
        return Err(format!(
            "client {} declares versions, so it needs a version_command",
            c.name
        ));
    }
    if suite.client.iter().all(|c| c.results.is_none()) {
        return Err("the suite needs a client that writes results".into());
    }
    Ok(suite)
}

#[cfg(test)]
mod tests {
    #[test]
    fn key_vault_suite_accepts_installed_version_probes() {
        super::parse(include_str!(
            "../../../../tests/acceptance/key-vault/suite.toml"
        ))
        .expect("the pinned Key Vault suite must pass the acceptance parser");
    }
}
