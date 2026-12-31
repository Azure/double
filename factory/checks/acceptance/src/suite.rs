//! The suite file: the product's command, the released clients, and the required scenarios.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

use serde::Deserialize;

use crate::link_local::link_local;

/// Roles the check gives its own containers and directory, so clients can't use them.
const RESERVED: [&str; 5] = ["product", "recorder", "boundary", "readiness", "results"];
/// The roles of the holder and setup containers, which start only for a suite with addresses,
/// so only such a suite reserves them.
const ADDRESS_ROLES: [&str; 2] = ["network", "addresses"];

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
    /// Link-local IPv4 addresses, each bare or as a `/32`, added to the shared loopback
    /// interface before the product starts.
    #[serde(default)]
    pub addresses: Vec<String>,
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
    /// Whether the check compares the runner's exchanges with Azure's recorded ones, which are
    /// in a file beside the suite file.
    #[serde(default)]
    pub exchanges: bool,
}

const fn ready_seconds() -> u64 {
    60
}

impl Suite {
    /// The suite's addresses, each once and without its `/32` suffix, as the setup container
    /// takes them.
    pub fn link_local(&self) -> Vec<String> {
        let unique: BTreeSet<Ipv4Addr> = self
            .addresses
            .iter()
            .filter_map(|a| link_local(a).ok())
            .collect();
        unique.iter().map(Ipv4Addr::to_string).collect()
    }

    /// Checks that a suite with addresses names the tools image the check's operator approved.
    /// The setup container runs that image with `NET_ADMIN`, so the suite alone doesn't choose
    /// it: `approved`, from `ACCEPTANCE_TOOLS_IMAGE`, names the image by digest, and the suite's
    /// `tools` must be the same reference. A suite without addresses needs no approval.
    pub fn approved(&self, approved: Option<&str>) -> Result<(), String> {
        if self.addresses.is_empty() {
            return Ok(());
        }
        match approved {
            None => Err(format!(
                "a suite with addresses runs its tools image with NET_ADMIN, so the operator \
                 approves that image: set {TOOLS_VARIABLE} to the name and digest of the tools \
                 image built from the check's Containerfile"
            )),
            Some(approved) if !pinned(approved) => Err(format!(
                "{TOOLS_VARIABLE} names the approved tools image by digest: set it to the image \
                 name, @, and the full digest Podman prints, not {approved}"
            )),
            Some(approved) if approved != self.tools => Err(format!(
                "the suite's tools image {} isn't the image {TOOLS_VARIABLE} approves, {approved}",
                self.tools
            )),
            Some(_) => Ok(()),
        }
    }
}

/// The environment variable in which the check's operator names the tools image approved for
/// address setup.
pub const TOOLS_VARIABLE: &str = "ACCEPTANCE_TOOLS_IMAGE";

/// Whether an image reference is an image name followed by a full content digest, which names
/// one image. The name is an optional registry host and port, path components of lowercase
/// letters and digits joined by `.`, `_`, `__`, or dashes, and an optional tag; the digest is
/// `sha256:` and 64 lowercase hexadecimal digits.
fn pinned(reference: &str) -> bool {
    reference
        .rsplit_once("@sha256:")
        .is_some_and(|(name, hex)| {
            named(name)
                && hex.len() == 64
                && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// Whether `name` is an image name, with an optional tag.
fn named(name: &str) -> bool {
    let (path, tag) = match name.rsplit_once(':') {
        Some((path, tag)) if !tag.contains('/') => (path, Some(tag)),
        _ => (name, None),
    };
    let tagged = tag.is_none_or(|tag| {
        tag.len() <= 128
            && tag.bytes().enumerate().all(|(i, b)| {
                b.is_ascii_alphanumeric() || b == b'_' || (i > 0 && matches!(b, b'.' | b'-'))
            })
            && !tag.is_empty()
    });
    let mut components: Vec<&str> = path.split('/').collect();
    let first = components[0];
    let registry = components.len() > 1
        && (first.contains('.') || first.contains(':') || first == "localhost");
    if registry {
        if !host(first) {
            return false;
        }
        components.remove(0);
    }
    tagged && components.iter().all(|c| component(c))
}

/// Whether `text` is a registry host name, with an optional port.
fn host(text: &str) -> bool {
    let (name, port) = match text.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (text, None),
    };
    let port = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    port && name.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Whether `text` is one path component of an image name: lowercase letters and digits, with
/// `.`, `_`, `__`, or one or more dashes only between them.
fn component(text: &str) -> bool {
    let alphanumeric = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let bytes = text.as_bytes();
    let mut index = 0;
    loop {
        let start = index;
        while bytes.get(index).is_some_and(alphanumeric) {
            index += 1;
        }
        if index == start {
            return false;
        }
        if index == bytes.len() {
            return true;
        }
        let separator = index;
        while bytes.get(index).is_some_and(|b| !alphanumeric(b)) {
            index += 1;
        }
        let separator = &text[separator..index];
        if !matches!(separator, "." | "_" | "__") && !separator.bytes().all(|b| b == b'-') {
            return false;
        }
    }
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
    if let Some(r) = ADDRESS_ROLES
        .iter()
        .find(|r| !suite.addresses.is_empty() && names.contains(*r))
    {
        return Err(format!(
            "a suite with addresses can't name a client {r}: the check's address containers use \
             {ADDRESS_ROLES:?}"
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
    // A public address on the shared loopback interface would answer calls meant to leave the
    // host, and loopback addresses are already local, so each entry names one link-local address.
    if let Some(error) = suite.addresses.iter().find_map(|a| link_local(a).err()) {
        return Err(error);
    }
    // The address setup container runs from the tools image with NET_ADMIN, so the suite names
    // that image by the digest Podman gives it, which a later build under the same tag can't
    // change.
    if !suite.addresses.is_empty() && !pinned(&suite.tools) {
        return Err(format!(
            "a suite with addresses names its tools image by digest: set tools to the image \
             name, @, and the full digest Podman prints, sha256: and 64 lowercase hexadecimal \
             digits, not {}",
            suite.tools
        ));
    }
    Ok(suite)
}

#[cfg(test)]
mod tests {
    use super::{parse, pinned};

    /// A minimal suite with one client, named `client`, and `extra` before the product.
    fn sample(extra: &str, client: &str) -> String {
        format!(
            r#"
name = "sample"
version = "1"
pack = "pack.json"
tools = "tools@sha256:{digest}"
required = ["first"]
{extra}

[product]
ready = 8080

[[client]]
name = "{client}"
image = "runner"
results = "/tmp/results.json"
"#,
            digest = "0".repeat(64)
        )
    }

    #[test]
    fn address_roles_are_reserved_only_when_the_suite_adds_addresses() {
        // A suite without addresses starts no holder or setup container, so it keeps the client
        // names it could use before `addresses` existed.
        for name in ["network", "addresses"] {
            parse(&sample("", name)).expect("a suite without addresses may use the name");
            let Err(refused) = parse(&sample("addresses = [\"169.254.169.254\"]", name)) else {
                panic!("a suite with addresses can't name a client {name}");
            };
            assert!(
                refused.contains(&format!("can't name a client {name}")),
                "{refused}"
            );
        }
        parse(&sample("addresses = [\"169.254.169.254\"]", "runner"))
            .expect("other names stay available");
    }

    #[test]
    fn key_vault_suite_accepts_installed_version_probes() {
        parse(include_str!(
            "../../../../tests/acceptance/key-vault/suite.toml"
        ))
        .expect("the pinned Key Vault suite must pass the acceptance parser");
    }

    #[test]
    fn a_pinned_reference_has_an_image_name_and_a_full_digest() {
        let digest = format!("sha256:{}", "0".repeat(64));
        for name in [
            "tools",
            "localhost/acceptance-check-tools",
            "localhost:5000/acceptance-check-tools",
            "mcr.microsoft.com/azurelinux/base/python:3.12.16-2-azl3.0.20261207-amd64",
            "registry.example/a.b_c__d---e/f:Tag_1.2-3",
        ] {
            assert!(pinned(&format!("{name}@{digest}")), "{name}");
        }
        for name in [
            "",
            " ",
            "Local/Tools",
            "localhost/tools:",
            "localhost/-tools",
            "localhost/tools-",
            "localhost/a...b",
            "localhost//tools",
            "-host.example/tools",
            "host.example:/tools",
            "localhost/tools:.tag",
            "localhost/tools tag",
        ] {
            assert!(!pinned(&format!("{name}@{digest}")), "{name:?}");
        }
        let upper = format!("tools@sha256:{}", "A".repeat(64));
        assert!(!pinned(&upper), "{upper}");
    }
}
