//! The protocol registry, `factory/protocols.yaml`: each protocol Azure Double implements, where
//! its implementation runs, what it needs from Azure Double, and the path of that
//! implementation. A protocol's facts are recorded once there, for every service that speaks it,
//! rather than in each run's scope. The registry is read at a commit a step returns, so a step
//! that adds a protocol adds its entry and implementation together.
use crate::{
    late::{commit_id, text_at},
    schema,
    scope::{items, text},
};
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

/// The registry's path from the repository root.
pub(crate) const PATH: &str = "factory/protocols.yaml";

/// The registry's schema, from the repository this check was built from, so a commit can't
/// loosen the rules it is checked against.
const SCHEMA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../workflows/schemas/protocols.schema.json"
);

/// Where a protocol's implementation runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Runtime {
    /// Inside the azure-double process, from a path under `crates/`, or `built-in` for HTTP.
    Server,
    /// In a portal page, from a module under `portal/protocols/`.
    Browser,
}

/// One registered protocol.
#[derive(PartialEq, Eq)]
pub(crate) struct Protocol {
    pub(crate) name: String,
    pub(crate) runtime: Runtime,
    pub(crate) requires: Vec<String>,
    pub(crate) implementation: String,
}

impl Protocol {
    /// Whether the protocol needs a listener of its own in the server.
    pub(crate) fn listens(&self) -> bool {
        self.requires.iter().any(|need| need == "listener")
    }

    /// Whether the server answers the protocol itself, with no implementation of its own.
    pub(crate) fn built_in(&self) -> bool {
        self.implementation == "built-in"
    }
}

/// The protocols the registry lists.
pub(crate) struct Protocols(Vec<Protocol>);

impl Protocols {
    /// The registry at `commit` in the repository at `root`, or `None` when the commit has none.
    pub(crate) fn at(root: &Path, commit: &str) -> Result<Option<Self>, String> {
        text_at(root, commit, PATH)?
            .map(|text| Self::parse(&text).map_err(|error| format!("{PATH} at {commit}: {error}")))
            .transpose()
    }

    /// The registry in `text`: YAML that the registry's schema accepts, with each name once, each
    /// implementation path once and the plain path of a place its runtime allows, and `listener`
    /// only on a protocol the server runs.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let document = factory_schemas::yaml::parse(text)
            .map_err(|error| format!("isn't valid YAML: {error}"))?;
        let mut problems: Vec<String> = schema::validate(Path::new(SCHEMA), &document, u8::MAX)?
            .into_iter()
            .map(|defect| defect.detail)
            .collect();
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        let mut protocols = Vec::new();
        let mut names = BTreeSet::new();
        let mut paths = BTreeSet::new();
        for entry in document["protocols"].as_array().into_iter().flatten() {
            let field = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
            let protocol = Protocol {
                name: field("name"),
                runtime: if field("runtime") == "browser" {
                    Runtime::Browser
                } else {
                    Runtime::Server
                },
                requires: entry["requires"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                implementation: field("implementation"),
            };
            if !names.insert(protocol.name.clone()) {
                problems.push(format!("{}: listed more than once", protocol.name));
            }
            if !protocol.built_in() && !paths.insert(protocol.implementation.clone()) {
                problems.push(format!(
                    "{}: {} implements another listed protocol too",
                    protocol.name, protocol.implementation
                ));
            }
            problems.extend(placed(&protocol));
            protocols.push(protocol);
        }
        if problems.is_empty() {
            Ok(Self(protocols))
        } else {
            Err(problems.join("; "))
        }
    }

    /// The protocol named `name`, if the registry lists it.
    pub(crate) fn get(&self, name: &str) -> Option<&Protocol> {
        self.0.iter().find(|protocol| protocol.name == name)
    }

    /// Every protocol the registry lists.
    pub(crate) fn all(&self) -> &[Protocol] {
        &self.0
    }
}

/// The portal files the build of the service `short` may change: its own extension module, which
/// imports a browser protocol's implementation, the files `portal/build.mjs` bundles from it, and
/// its test. None unless a protocol the build-protocol-crates output `crates` lists runs in the
/// browser, as the registry at the build's `commit` records.
pub(crate) fn portal_module(
    root: &Path,
    commit: &str,
    crates: Option<&Value>,
    short: &str,
) -> Vec<String> {
    // The listener check reports a registry it can't read; without one, the build owns none.
    let Some(Ok(Some(protocols))) = commit_id(commit).then(|| Protocols::at(root, commit)) else {
        return Vec::new();
    };
    let in_browser = crates
        .into_iter()
        .flat_map(|crates| items(crates, "protocols"))
        .filter_map(|listed| protocols.get(text(listed, "protocol")))
        .any(|protocol| protocol.runtime == Runtime::Browser);
    if !in_browser {
        return Vec::new();
    }
    vec![
        format!("portal/extensions/{short}/**"),
        format!("portal/extensions/modules/{short}/**"),
        format!("portal/extensions/tests/{short}.test.mjs"),
    ]
}

/// What is wrong with where `protocol` says its implementation is: a path that isn't plain, one
/// outside the place its runtime allows, `built-in` for a protocol other than HTTP, or a
/// `listener` on a protocol the server doesn't run.
fn placed(protocol: &Protocol) -> Vec<String> {
    let name = &protocol.name;
    let path = protocol.implementation.as_str();
    let mut problems = Vec::new();
    let plain = !path.contains('\\')
        && !path
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."));
    let (allowed, place) = match protocol.runtime {
        Runtime::Server if protocol.built_in() => (name == "http", "only `http` is `built-in`"),
        Runtime::Server => (
            path.starts_with("crates/"),
            "a `server` implementation is under `crates/`",
        ),
        Runtime::Browser => (
            path.starts_with("portal/protocols/"),
            "a `browser` implementation is under `portal/protocols/`",
        ),
    };
    if !plain {
        problems.push(format!(
            "{name}: {path} isn't a plain path from the repository root"
        ));
    } else if !allowed {
        problems.push(format!("{name}: {path} doesn't fit its runtime; {place}"));
    }
    if protocol.runtime == Runtime::Browser && protocol.listens() {
        problems.push(format!(
            "{name}: a `browser` protocol runs in a portal page, so it can't require a `listener`"
        ));
    }
    problems
}
