//! One session: a product image and the suite's released clients in a harness run.
//!
//! The product starts with no network. Every other container joins its loopback-only network
//! namespace, where a recorder answers name lookups. A probe confirms the boundary before any
//! client runs.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::engine::{Run, output, podman};
use crate::suite::Suite;
use crate::verdict::{self, Case, Runner};
use crate::versions;

/// The program in the `tools` image that runs the name recorder, the probes, and the control
/// listener, built from `tools.rs`.
pub const TOOLS: &str = "/usr/local/bin/acceptance-tools";
/// The name the boundary probe looks up last, as `MARKER` in `tools.rs`.
const MARKER: &str = "boundary.acceptance.invalid";
/// Environment names that hand a container the engine or host credentials.
const CREDENTIALS: [&str; 8] = [
    "DOCKER_HOST",
    "CONTAINER_HOST",
    "DOCKER_CONFIG",
    "REGISTRY_AUTH_FILE",
    "AZURE_CONFIG_DIR",
    "KUBECONFIG",
    "SSH_AUTH_SOCK",
    "GOOGLE_APPLICATION_CREDENTIALS",
];

/// What runs as the product: its image, the arguments after its entry point, and its settings.
pub struct Product<'a> {
    /// The image reference.
    pub image: &'a str,
    /// Arguments after the image's entry point.
    pub args: &'a [String],
    /// Environment variables.
    pub env: &'a BTreeMap<String, String>,
}

/// A finished session: its run ID, its scores, and why it wasn't accepted, if it wasn't.
pub struct Session {
    /// The harness run ID.
    pub id: String,
    /// The counts and scenario list `verdict::score` gives.
    pub counts: Value,
    /// Every finding from the boundary, the runners, and the scores.
    pub reasons: Vec<String>,
    /// Why the session stopped before its runners finished, when an engine step failed.
    pub error: Option<String>,
    /// The images, environment probes, and the exit status of each runner whose results the
    /// session read.
    pub report: Value,
    /// Each container's mounts, environment names, and capabilities, as `inventory` lists them.
    pub inventory: Value,
    /// The mount, setting, and capability findings `inventory` added, kept apart from the
    /// scores because they apply whatever product runs.
    pub policy: Vec<String>,
    /// Why the harness couldn't remove what the session created, kept apart from the scores
    /// because it fails the check whatever the scenarios show.
    pub cleanup: Option<String>,
}

/// Runs the suite against `product` in its own harness run and cleans the run up.
pub fn run(product: &Product<'_>, suite: &Suite, timeout: &str) -> Result<Session, String> {
    let mut run = Run::start()?;
    let mut reasons = Vec::new();
    let mut report = json!({});
    let mut error = None;
    let cases = exercise(product, suite, timeout, &mut run, &mut report, &mut reasons)
        .unwrap_or_else(|e| {
            reasons.push(e.clone());
            error = Some(e);
            Vec::new()
        });
    let mut policy = Vec::new();
    let inventory = inventory(&run, &mut policy);
    let cleanup = run.cleanup().err();
    let counts = verdict::score(suite, &cases, &mut reasons);
    Ok(Session {
        id: run.id,
        counts,
        reasons,
        error,
        report,
        inventory,
        policy,
        cleanup,
    })
}

/// Resolves each image once so verification and execution use the same image IDs.
pub fn resolve_images<'a>(
    references: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeMap<String, String>, String> {
    let mut images = BTreeMap::new();
    for reference in references {
        if !images.contains_key(reference) {
            let id = podman(&["image", "inspect", "--format", "{{.Id}}", reference])?;
            images.insert(reference.to_owned(), id);
        }
    }
    Ok(images)
}

/// The product's network namespace, which every other container in the session joins, and what
/// a probe in it needs.
pub struct Namespace {
    /// The `--network` value that joins the namespace, `container:NAME`.
    pub shared: String,
    /// The resolved `tools` image.
    tools: String,
    /// How long a probe waits for a port, in seconds.
    wait: String,
}

impl Namespace {
    /// Runs the `mode` probe of `tools.rs` on `ports`, records what it found in
    /// `report["environment"][mode]`, adds its findings to `reasons`, and says whether it found
    /// none.
    pub fn probe(
        &self,
        run: &mut Run,
        mode: &str,
        ports: &[u16],
        report: &mut Value,
        reasons: &mut Vec<String>,
    ) -> Result<bool, String> {
        let mut command = run.container(mode, &self.shared, &BTreeMap::new())?;
        command.args([self.tools.as_str(), TOOLS, mode, &self.wait]);
        let found = output(command.args(ports.iter().map(u16::to_string)))?;
        let found: Value = serde_json::from_str(&found).map_err(|e| format!("{mode}: {e}"))?;
        let findings = found["findings"].as_array().cloned().unwrap_or_default();
        reasons.extend(findings.iter().filter_map(Value::as_str).map(str::to_owned));
        report["environment"][mode] = found;
        Ok(findings.is_empty())
    }
}

/// Starts the product with no network, from its resolved image in `images`, and the name
/// recorder in its namespace.
pub fn start(
    product: &Product<'_>,
    suite: &Suite,
    images: &BTreeMap<String, String>,
    run: &mut Run,
) -> Result<Namespace, String> {
    let mut started = run.container("product", "none", product.env)?;
    output(
        started
            .args(["-d", images[product.image].as_str()])
            .args(product.args),
    )?;
    let shared = format!("container:{}", run.started[0]);
    let tools = images[&suite.tools].clone();
    let mut recorder = run.container("recorder", &shared, &BTreeMap::new())?;
    output(
        recorder
            .args(["-d", tools.as_str(), TOOLS, "recorder"])
            .args(&suite.hosts),
    )?;
    Ok(Namespace {
        shared,
        tools,
        wait: suite.ready_seconds.to_string(),
    })
}

/// Starts the product and clients, confirms the network boundary, and collects runner results.
pub fn exercise(
    product: &Product<'_>,
    suite: &Suite,
    timeout: &str,
    run: &mut Run,
    report: &mut Value,
    reasons: &mut Vec<String>,
) -> Result<Vec<Case>, String> {
    let references = [product.image, suite.tools.as_str()].into_iter();
    let images = resolve_images(references.chain(suite.client.iter().map(|c| c.image.as_str())))?;
    report["images"] = json!(images);
    let namespace = start(product, suite, &images, run)?;
    let shared = namespace.shared.as_str();

    // No client runs unless each image holds the versions the suite declares.
    let mut mismatched = Vec::new();
    let mut installed = BTreeMap::new();
    for client in &suite.client {
        let image = images[&client.image].as_str();
        match versions::verify(run, client, image, timeout) {
            Ok(found) => {
                installed.insert(client.name.as_str(), found);
            }
            Err(reasons) => mismatched.extend(reasons),
        }
    }
    if !mismatched.is_empty() {
        reasons.extend(mismatched);
        return Ok(Vec::new());
    }

    if !namespace.probe(run, "boundary", &[suite.product.ready], report, reasons)? {
        return Ok(Vec::new());
    }
    let services: Vec<u16> = suite.client.iter().filter_map(|c| c.ready).collect();
    for client in suite.client.iter().filter(|c| c.ready.is_some()) {
        let mut command = run.container(&client.name, shared, &client.env)?;
        output(
            command
                .args(["-d", images[&client.image].as_str()])
                .args(&client.args),
        )?;
    }
    if !services.is_empty() && !namespace.probe(run, "readiness", &services, report, reasons)? {
        return Ok(Vec::new());
    }

    let directory = run.directory("results")?;
    let mut cases = Vec::new();
    for client in &suite.client {
        let Some(results) = &client.results else {
            continue;
        };
        let image = &images[&client.image];
        let mut command = run.container(&client.name, shared, &client.env)?;
        command.args(["-d", "--timeout", timeout, image]);
        output(command.args(&client.args))?;
        let name = run.started.last().map_or("", String::as_str);
        let status = podman(&["wait", name])?;
        let _ = Command::new("podman")
            .args(["logs", name])
            .stdout(Stdio::from(io::stderr()))
            .status();
        let file = directory.join(&client.name);
        let source = format!("{name}:{results}");
        let copied = output(
            Command::new("podman")
                .args(["cp", source.as_str()])
                .arg(&file),
        );
        let read = copied.and_then(|_| fs::read_to_string(&file).map_err(|e| e.to_string()));
        let runner = Runner {
            name: client.name.clone(),
            image: image.clone(),
            versions: installed.remove(client.name.as_str()).unwrap_or_default(),
        };
        // A runner counts as run only once its results are read; one that left none is a reason.
        match read.and_then(|text| verdict::parse(&text, Some(&runner))) {
            Ok(found) => {
                report["runners"][&client.name] = json!(status.parse::<i64>().ok());
                cases.extend(found);
            }
            Err(error) => reasons.push(format!(
                "{} gave no results (exit status {status}): {error}",
                client.name
            )),
        }
    }
    Ok(cases)
}

/// Lists each container's mount destinations, environment names, never values, and
/// capabilities, and adds a reason for any mount, engine or credential setting, or capability
/// outside the rule `entry` applies.
pub fn inventory(run: &Run, reasons: &mut Vec<String>) -> Value {
    let mut entries = Vec::new();
    for name in &run.started {
        let inspected = podman(&["container", "inspect", name])
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        match inspected {
            Ok(all) => entries.push(entry(name, &all[0], reasons)),
            Err(error) => reasons.push(error),
        }
    }
    json!(entries)
}

/// The capabilities no container may hold. Podman's default set has neither, so this names the
/// two that reach network and mount configuration rather than listing the defaults, which an
/// engine's configuration can change.
const DENIED: [&str; 2] = ["CAP_NET_ADMIN", "CAP_SYS_ADMIN"];

/// Lists one inspected container and adds a reason for each finding.
///
/// Capabilities: a container adds none, holds nothing in `DENIED`, and doesn't run privileged.
/// A record without the capability lists or the privileged flag is a finding, not an empty list.
pub fn entry(name: &str, container: &Value, reasons: &mut Vec<String>) -> Value {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let mounts: Vec<String> = list(&container["Mounts"])
        .iter()
        .map(|m| m["Destination"].as_str().unwrap_or_default().to_owned())
        .collect();
    let mut environment = Vec::new();
    for setting in list(&container["Config"]["Env"])
        .iter()
        .filter_map(Value::as_str)
    {
        let (key, value) = setting.split_once('=').unwrap_or((setting, ""));
        if CREDENTIALS.contains(&key) || value.contains(".sock") {
            reasons.push(format!("{name} receives {key}"));
        }
        environment.push(key.to_owned());
    }
    reasons.extend(mounts.iter().map(|m| format!("{name} mounts {m}")));
    let added = capabilities(
        name,
        "added",
        container["HostConfig"].get("CapAdd"),
        reasons,
    );
    if let Some(added) = added.as_ref().filter(|added| !added.is_empty()) {
        reasons.push(format!("{name} adds capabilities {added:?}"));
    }
    let effective = capabilities(name, "effective", container.get("EffectiveCaps"), reasons);
    // The reason names only the denied capabilities; the entry keeps the whole effective set.
    let denied: Vec<&String> = effective
        .iter()
        .flatten()
        .filter(|c| DENIED.contains(&c.as_str()))
        .collect();
    if !denied.is_empty() {
        reasons.push(format!("{name} holds capabilities {denied:?}"));
    }
    // A flag that isn't a boolean is no answer, and the report records it as null.
    let privileged = container["HostConfig"]
        .get("Privileged")
        .and_then(Value::as_bool);
    match privileged {
        Some(false) => {}
        Some(true) => reasons.push(format!("{name} runs privileged")),
        None => reasons.push(format!("{name}'s record has no privileged flag")),
    }
    json!({
        "container": name,
        "mounts": mounts,
        "environment": environment,
        "capabilities": added,
        "effective": effective,
        "privileged": privileged,
    })
}

/// Reads a capability list, which Podman writes as an array of names or as null when empty,
/// and adds a reason when the record has no such list.
fn capabilities(
    name: &str,
    kind: &str,
    value: Option<&Value>,
    reasons: &mut Vec<String>,
) -> Option<Vec<String>> {
    let names = match value {
        Some(Value::Null) => Some(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|c| c.as_str().map(str::to_owned))
            .collect(),
        _ => None,
    };
    if names.is_none() {
        reasons.push(format!("{name}'s record has no {kind} capability list"));
    }
    names
}

/// Lists the names clients looked up, from the recorder's log after the boundary probe's marker.
pub fn destinations(run: &Run) -> Value {
    let log = run
        .started
        .get(1)
        .map(|recorder| podman(&["logs", recorder]));
    let log = log.and_then(Result::ok).unwrap_or_default();
    let lines: Vec<Value> = log
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let start = lines
        .iter()
        .position(|l| l["name"] == MARKER)
        .map_or(lines.len(), |i| i + 1);
    json!(
        lines[start..]
            .iter()
            .filter(|l| l["name"] != MARKER)
            .collect::<Vec<_>>()
    )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::entry;

    /// An inspect record with the given added and effective capabilities.
    fn record(added: &Value, effective: &Value) -> Value {
        json!({
            "Mounts": [],
            "Config": {"Env": ["PATH=/usr/bin"]},
            "HostConfig": {"CapAdd": added, "Privileged": false},
            "EffectiveCaps": effective,
        })
    }

    fn reasons(container: &Value) -> Vec<String> {
        let mut reasons = Vec::new();
        entry("c", container, &mut reasons);
        reasons
    }

    #[test]
    fn containers_add_nothing_and_hold_no_denied_capability() {
        // Podman writes an empty list as null or as an array.
        for empty in [json!(null), json!([])] {
            let defaults = record(&empty, &json!(["CAP_CHOWN", "CAP_KILL"]));
            assert_eq!(reasons(&defaults), Vec::<String>::new());
            // The reason names only the denied capability, not the defaults held beside it.
            for denied in ["CAP_NET_ADMIN", "CAP_SYS_ADMIN"] {
                let held = record(&empty, &json!(["CAP_CHOWN", denied]));
                assert_eq!(
                    reasons(&held),
                    [format!("c holds capabilities [\"{denied}\"]")]
                );
            }
        }
        let added = record(&json!(["CAP_SYS_PTRACE"]), &json!(null));
        assert_eq!(
            reasons(&added),
            ["c adds capabilities [\"CAP_SYS_PTRACE\"]"]
        );
    }

    #[test]
    fn a_record_without_capability_fields_is_a_finding() {
        let mut missing = record(&json!(null), &json!(null));
        missing["HostConfig"] = json!({});
        missing.as_object_mut().unwrap().remove("EffectiveCaps");
        assert_eq!(
            reasons(&missing),
            [
                "c's record has no added capability list",
                "c's record has no effective capability list",
                "c's record has no privileged flag",
            ]
        );
        let malformed = record(&json!("CAP_NET_ADMIN"), &json!([1]));
        assert_eq!(reasons(&malformed).len(), 2);
        let mut privileged = record(&json!(null), &json!(null));
        privileged["HostConfig"]["Privileged"] = json!(true);
        assert_eq!(reasons(&privileged), ["c runs privileged"]);
    }

    #[test]
    fn the_report_gives_the_privileged_flag_only_as_a_boolean() {
        let mut found = Vec::new();
        let listed = entry("c", &record(&json!(null), &json!(null)), &mut found);
        assert_eq!(listed["privileged"], json!(false));
        assert_eq!(found, Vec::<String>::new());
        for flag in [json!("false"), json!(0), json!({"value": false})] {
            let mut odd = record(&json!(null), &json!(null));
            odd["HostConfig"]["Privileged"] = flag.clone();
            let mut found = Vec::new();
            let listed = entry("c", &odd, &mut found);
            assert_eq!(found, ["c's record has no privileged flag"], "{flag}");
            assert_eq!(listed["privileged"], json!(null), "{flag}");
        }
    }
}
