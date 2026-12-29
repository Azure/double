//! One session: a product image and the suite's released clients in a harness run.
//!
//! Without link-local addresses, the product starts with no network, and the recorder, the
//! probes and the clients join its loopback-only namespace. With addresses, a holder starts with
//! no network and owns that namespace, a short-lived setup container, the only container with an
//! added capability, adds the addresses to its loopback interface, and then the product and the
//! others join it. A recorder answers name lookups in the namespace, and a probe confirms the
//! boundary before any client runs. Client version checks run in containers of their own with no
//! network.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::engine::{Run, output, podman};
use crate::suite::Suite;
use crate::verdict::{self, Case, Runner};
use crate::versions;
use factory_build_image::Cargo;

/// The program in the `tools` image that runs the name recorder, the probes, the control
/// listener, the namespace holder, and the address setup, built from `tools.rs`.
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

/// Runs the suite against `product` in its own harness run, driven with `cargo`, and cleans the
/// run up.
pub fn run(
    product: &Product<'_>,
    suite: &Suite,
    timeout: &str,
    cargo: &Cargo,
) -> Result<Session, String> {
    let mut run = Run::start(cargo)?;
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

/// The run's shared network namespace, the product's or, for a suite with addresses, the
/// holder's, which every other container in the session joins, and what a probe in it needs.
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

/// Starts the product from its resolved image in `images`, as [`start_product`] does, and the
/// name recorder in the namespace that every other container joins.
pub fn start(
    product: &Product<'_>,
    suite: &Suite,
    images: &BTreeMap<String, String>,
    run: &mut Run,
    report: &mut Value,
) -> Result<Namespace, String> {
    let shared = start_product(product, suite, images, run, report)?;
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
    let namespace = start(product, suite, &images, run, report)?;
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

/// Starts the product and returns the network namespace every other container joins.
///
/// With no suite addresses, the product starts with no network and owns the namespace. With
/// addresses, which need rootless Podman, a holder with no network owns it, and a setup
/// container joins it with only `NET_ADMIN` added, adds the addresses to its loopback interface,
/// and exits before the product joins. Both run the tools program, and the setup container gets
/// the validated addresses as its only arguments. The product gets scratch space at each path
/// its image declares as a volume, as [`scratch_paths`] describes.
fn start_product(
    product: &Product<'_>,
    suite: &Suite,
    images: &BTreeMap<String, String>,
    run: &mut Run,
    report: &mut Value,
) -> Result<String, String> {
    let none = BTreeMap::new();
    let addresses = suite.link_local();
    let mut network = "none".to_owned();
    if !addresses.is_empty() {
        rootless()?;
        report["environment"]["rootless"] = json!(true);
        let tools = images[&suite.tools].as_str();
        let mut holder = run.container("network", "none", &none)?;
        output(holder.args(["-d", tools, TOOLS, "hold"]))?;
        network = format!("container:{}", run.roles["network"]);
        let mut setup = run.container("addresses", &network, &none)?;
        run.setup = run.roles.get("addresses").cloned();
        // The tools program runs as the entry point, holds only the capability it needs on a
        // read-only root, and gets a bounded time.
        setup
            .args(["--cap-drop", "all", "--cap-add", "NET_ADMIN"])
            .args(["--security-opt", "no-new-privileges", "--read-only"])
            .args(["--timeout", &SETUP_SECONDS.to_string()])
            .args(["--entrypoint", TOOLS, tools, "addresses"]);
        output(setup.args(&addresses))?;
        report["environment"]["addresses"] = json!(suite.addresses);
    }
    let image = images[product.image].as_str();
    let volumes = "{{json .Config.Volumes}}";
    let declared = podman(&["image", "inspect", "--format", volumes, image])?;
    let scratch = scratch_paths(&declared)?;
    let mut started = run.container("product", &network, product.env)?;
    for path in &scratch {
        started
            .arg("--mount")
            .arg(format!("type=tmpfs,destination={path}"));
    }
    run.scratch.insert(run.roles["product"].clone(), scratch);
    output(started.args(["-d", image]).args(product.args))?;
    if addresses.is_empty() {
        network = format!("container:{}", run.roles["product"]);
    }
    Ok(network)
}

/// The paths an image declares as volumes, from `podman image inspect`'s `.Config.Volumes` in
/// JSON: `null` or an object keyed by path.
///
/// Podman gives each such path an anonymous volume, which outlives the run, unless the run
/// mounts something there itself. The product gets a memory-backed mount at each path instead,
/// which Podman removes with the container. A path that isn't absolute, or that holds a comma,
/// which would end the mount's destination, is refused. Podman cleans a mount's destination and
/// lists the clean path, and refuses two mounts at one, so each path is returned in its clean
/// form, as [`clean`] gives it, once.
fn scratch_paths(declared: &str) -> Result<Vec<String>, String> {
    let listed: Value = serde_json::from_str(declared.trim())
        .map_err(|e| format!("the product image's volume list: {e}"))?;
    let paths: Vec<String> = match listed {
        Value::Null => Vec::new(),
        Value::Object(paths) => paths.into_iter().map(|(path, _)| path).collect(),
        other => {
            return Err(format!(
                "the product image's volume list is {other}, not paths"
            ));
        }
    };
    if let Some(path) = paths
        .iter()
        .find(|p| !p.starts_with('/') || p.contains(','))
    {
        return Err(format!(
            "the product image declares the volume {path:?}, which isn't an absolute path the \
             check can mount scratch space at"
        ));
    }
    let mut clean_paths: Vec<String> = Vec::new();
    for path in paths.iter().map(|path| clean(path)) {
        if !clean_paths.contains(&path) {
            clean_paths.push(path);
        }
    }
    Ok(clean_paths)
}

/// An absolute `path` as Podman cleans a mount's destination, with Go's `path.Clean`: repeated
/// slashes collapse, `.` goes, `..` removes the name before it, and no trailing slash remains.
fn clean(path: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name),
        }
    }
    format!("/{}", names.join("/"))
}

/// Refuses address setup unless Podman runs rootless, so the setup container's `NET_ADMIN`
/// reaches only network namespaces the user's own namespace owns.
pub fn rootless() -> Result<(), String> {
    require_rootless(&podman(&[
        "info",
        "--format",
        "{{.Host.Security.Rootless}}",
    ])?)
}

/// Reads `podman info`'s rootless answer, refusing anything but `true`.
fn require_rootless(info: &str) -> Result<(), String> {
    match info.trim() {
        "true" => Ok(()),
        other => Err(format!(
            "a suite with addresses runs only on rootless Podman, which keeps the setup \
             container's NET_ADMIN inside the user's namespace; Podman reports rootless {other:?}"
        )),
    }
}

/// Lists each container's mount destinations, environment names, never values, and
/// capabilities, and adds a reason for any mount, engine or credential setting, or capability
/// outside the rule `entry` applies. The only mounts it accepts are the scratch mounts the run
/// records for a container.
pub fn inventory(run: &Run, reasons: &mut Vec<String>) -> Value {
    let mut entries = Vec::new();
    for name in &run.started {
        let inspected = podman(&["container", "inspect", name])
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        match inspected {
            Ok(all) => {
                let setup = run.setup.as_ref() == Some(name);
                let scratch = run.scratch.get(name).map_or(&[][..], Vec::as_slice);
                entries.push(entry(name, setup, scratch, &all[0], reasons));
            }
            Err(error) => reasons.push(error),
        }
    }
    json!(entries)
}

/// The address setup container's time limit, in seconds. The inventory requires the record to
/// show it.
const SETUP_SECONDS: u64 = 30;

pub use factory_build_image::DENIED;

/// Lists one inspected container and adds a reason for each finding.
///
/// Mounts: every mount the record lists is a finding, except a memory-backed mount at a path in
/// `scratch`, the paths of the scratch mounts the check gave the container. Podman lists those
/// in `HostConfig.Tmpfs`, not in `Mounts`, so a host path, a volume, or a tmpfs mount anywhere
/// else is a finding wherever the record lists it.
///
/// Capabilities: the setup container adds and holds exactly `CAP_NET_ADMIN`; every other
/// container adds none and holds nothing in `DENIED`; no container runs privileged. A record
/// without the capability lists or the privileged flag is a finding, not an empty list.
///
/// Restrictions: the setup container's record shows a read-only root file system, no new
/// privileges, and the `SETUP_SECONDS` limit. A setup record without one of them is a finding.
/// The report lists all three for every container.
pub fn entry(
    name: &str,
    setup: bool,
    scratch: &[String],
    container: &Value,
    reasons: &mut Vec<String>,
) -> Value {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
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
    let mounts = mounts(name, scratch, container, reasons);
    let allowed: &[&str] = if setup { &["CAP_NET_ADMIN"] } else { &[] };
    let added = capabilities(
        name,
        "added",
        container["HostConfig"].get("CapAdd"),
        reasons,
    );
    if let Some(added) = &added {
        let extra: Vec<&String> = added
            .iter()
            .filter(|c| !allowed.contains(&c.as_str()))
            .collect();
        if !extra.is_empty() {
            reasons.push(format!("{name} adds capabilities {extra:?}"));
        }
        if setup && !added.iter().any(|c| c == "CAP_NET_ADMIN") {
            reasons.push(format!("{name} doesn't add CAP_NET_ADMIN"));
        }
    }
    let effective = capabilities(name, "effective", container.get("EffectiveCaps"), reasons);
    // Each reason names only the capabilities that triggered it; the entry keeps both lists.
    if let Some(effective) = &effective {
        if setup {
            let extra: Vec<&String> = effective
                .iter()
                .filter(|c| !allowed.contains(&c.as_str()))
                .collect();
            if !extra.is_empty() {
                reasons.push(format!("{name} holds capabilities {extra:?}"));
            }
            if !effective.iter().any(|c| c == "CAP_NET_ADMIN") {
                reasons.push(format!("{name} doesn't hold CAP_NET_ADMIN"));
            }
        } else {
            let denied: Vec<&String> = effective
                .iter()
                .filter(|c| DENIED.contains(&c.as_str()))
                .collect();
            if !denied.is_empty() {
                reasons.push(format!("{name} holds capabilities {denied:?}"));
            }
        }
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
    let restrictions = restrictions(container);
    if setup {
        restricted(name, restrictions, reasons);
    }
    let (read_only, no_new_privileges, timeout) = restrictions;
    json!({
        "container": name,
        "image": container["Image"].as_str(),
        "mounts": mounts,
        "environment": environment,
        "capabilities": added,
        "effective": effective,
        "privileged": privileged,
        "read_only": read_only,
        "no_new_privileges": no_new_privileges,
        "timeout": timeout,
    })
}

/// Lists every mount destination in a record and adds a reason for each one outside the rule
/// [`entry`] describes.
fn mounts(
    name: &str,
    scratch: &[String],
    container: &Value,
    reasons: &mut Vec<String>,
) -> Vec<String> {
    let mut mounts: Vec<String> = container["Mounts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| m["Destination"].as_str().unwrap_or_default().to_owned())
        .collect();
    let mut refused = mounts.clone();
    for path in container["HostConfig"]["Tmpfs"]
        .as_object()
        .into_iter()
        .flat_map(|tmpfs| tmpfs.keys())
    {
        if !scratch.contains(path) {
            refused.push(path.clone());
        }
        mounts.push(path.clone());
    }
    reasons.extend(refused.iter().map(|m| format!("{name} mounts {m}")));
    mounts
}

/// Reads whether a record shows a read-only root file system, whether it shows no new
/// privileges, and its time limit in seconds. Podman writes the security options as a list of
/// words, empty when there are none, and the check reads `null` as none too. A field the record
/// doesn't hold in that form is `None`.
fn restrictions(container: &Value) -> (Option<bool>, Option<bool>, Option<u64>) {
    let host = &container["HostConfig"];
    let read_only = host.get("ReadonlyRootfs").and_then(Value::as_bool);
    let no_new_privileges = match host.get("SecurityOpt") {
        Some(Value::Null) => Some(false),
        Some(Value::Array(options)) => Some(options.iter().any(|o| o == "no-new-privileges")),
        _ => None,
    };
    let timeout = container["Config"].get("Timeout").and_then(Value::as_u64);
    (read_only, no_new_privileges, timeout)
}

/// Adds a reason for each restriction the setup container's record doesn't show.
fn restricted(
    name: &str,
    (read_only, no_new_privileges, timeout): (Option<bool>, Option<bool>, Option<u64>),
    reasons: &mut Vec<String>,
) {
    match read_only {
        Some(true) => {}
        Some(false) => reasons.push(format!("{name} has a writable root file system")),
        None => reasons.push(format!("{name}'s record has no read-only flag")),
    }
    match no_new_privileges {
        Some(true) => {}
        Some(false) => reasons.push(format!("{name} can gain new privileges")),
        None => reasons.push(format!("{name}'s record has no security options")),
    }
    match timeout {
        Some(SETUP_SECONDS) => {}
        Some(seconds) => reasons.push(format!(
            "{name} has a {seconds}-second limit, not {SETUP_SECONDS}"
        )),
        None => reasons.push(format!("{name}'s record has no time limit")),
    }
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
        .roles
        .get("recorder")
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

    use super::{entry, require_rootless, scratch_paths};

    /// An inspect record with the given added and effective capabilities and the restrictions
    /// the check gives the setup container.
    fn record(added: &Value, effective: &Value) -> Value {
        json!({
            "Mounts": [],
            "Config": {"Env": ["PATH=/usr/bin"], "Timeout": 30},
            "HostConfig": {
                "CapAdd": added,
                "Privileged": false,
                "ReadonlyRootfs": true,
                "SecurityOpt": ["no-new-privileges"],
            },
            "EffectiveCaps": effective,
        })
    }

    fn reasons(setup: bool, container: &Value) -> Vec<String> {
        let mut reasons = Vec::new();
        entry("c", setup, &[], container, &mut reasons);
        reasons
    }

    #[test]
    fn declared_volumes_get_scratch_space_only_at_absolute_paths() {
        assert_eq!(scratch_paths("null\n").unwrap(), Vec::<String>::new());
        assert_eq!(
            scratch_paths(r#"{"/data":{},"/var/log":{}}"#).unwrap(),
            ["/data", "/var/log"]
        );
        // Podman cleans a mount's destination and lists the clean path, so the check mounts and
        // records each declared path in that form, once.
        assert_eq!(scratch_paths(r#"{"/data/":{}}"#).unwrap(), ["/data"]);
        assert_eq!(
            scratch_paths(r#"{"/data":{},"/data//":{}}"#).unwrap(),
            ["/data"]
        );
        assert_eq!(
            scratch_paths(r#"{"//var/./cache/../log/":{}}"#).unwrap(),
            ["/var/log"]
        );
        // A path that isn't absolute, or whose comma would end the mount's destination and start
        // another option, gets no mount, and neither does a list Podman's record doesn't show.
        for declared in [r#"{"data":{}}"#, r#"{"/data,ro":{}}"#, "[]", "volumes"] {
            assert!(scratch_paths(declared).is_err(), "{declared}");
        }
    }

    #[test]
    fn only_the_checks_own_scratch_mounts_are_accepted() {
        let scratch = ["/data".to_owned()];
        let mut found = Vec::new();
        let mut product = record(&json!(null), &json!([]));
        product["HostConfig"]["Tmpfs"] = json!({"/data": "rprivate,nosuid,nodev,tmpcopyup"});
        let listed = entry("c", false, &scratch, &product, &mut found);
        assert_eq!(found, Vec::<String>::new());
        assert_eq!(listed["mounts"], json!(["/data"]));
        // A host path, a volume, or a tmpfs mount the check didn't make is still a finding, at
        // the scratch path itself too.
        product["HostConfig"]["Tmpfs"] = json!({"/cache": "rw", "/data": "rw"});
        product["Mounts"] = json!([
            {"Type": "bind", "Source": "/tmp", "Destination": "/data"},
            {"Type": "volume", "Name": "cache", "Destination": "/var"},
        ]);
        let mut found = Vec::new();
        entry("c", false, &scratch, &product, &mut found);
        let refused = ["c mounts /data", "c mounts /var", "c mounts /cache"];
        assert_eq!(found, refused);
        // Without scratch paths, the check's own kind of mount is a finding too.
        let mut unexpected = refused.to_vec();
        unexpected.push("c mounts /data");
        assert_eq!(reasons(false, &product), unexpected);
    }

    #[test]
    fn addresses_need_rootless_podman() {
        require_rootless("true\n").expect("rootless Podman runs address setup");
        for info in ["false", ""] {
            let refused = require_rootless(info).expect_err("only rootless Podman runs setup");
            assert!(refused.contains("rootless"), "{refused}");
        }
    }

    #[test]
    fn only_the_setup_container_adds_and_holds_net_admin() {
        let setup = record(&json!(["CAP_NET_ADMIN"]), &json!(["CAP_NET_ADMIN"]));
        assert_eq!(reasons(true, &setup), Vec::<String>::new());
        assert_eq!(
            reasons(false, &setup),
            [
                "c adds capabilities [\"CAP_NET_ADMIN\"]",
                "c holds capabilities [\"CAP_NET_ADMIN\"]",
            ]
        );
        let broader = record(
            &json!(["CAP_NET_ADMIN"]),
            &json!(["CAP_NET_ADMIN", "CAP_CHOWN"]),
        );
        // The reason names only the capability beyond the one the setup container needs.
        assert_eq!(
            reasons(true, &broader),
            ["c holds capabilities [\"CAP_CHOWN\"]"]
        );
        let more = record(
            &json!(["CAP_NET_ADMIN", "CAP_SYS_ADMIN"]),
            &json!(["CAP_NET_ADMIN"]),
        );
        assert_eq!(
            reasons(true, &more),
            ["c adds capabilities [\"CAP_SYS_ADMIN\"]"]
        );
        // A setup container that adds nothing still fails the rule it must meet exactly.
        let defaults = record(&json!(null), &json!(["CAP_CHOWN"]));
        assert_eq!(
            reasons(true, &defaults),
            [
                "c doesn't add CAP_NET_ADMIN",
                "c holds capabilities [\"CAP_CHOWN\"]",
                "c doesn't hold CAP_NET_ADMIN",
            ]
        );
    }

    #[test]
    fn the_setup_container_runs_restricted() {
        let caps = (json!(["CAP_NET_ADMIN"]), json!(["CAP_NET_ADMIN"]));
        let setup = record(&caps.0, &caps.1);
        let mut found = Vec::new();
        let listed = entry("c", true, &[], &setup, &mut found);
        assert_eq!(found, Vec::<String>::new());
        assert_eq!(listed["read_only"], json!(true));
        assert_eq!(listed["no_new_privileges"], json!(true));
        assert_eq!(listed["timeout"], json!(30));
        // Each restriction the record doesn't show is a finding for the setup container.
        let mut loose = setup.clone();
        loose["HostConfig"]["ReadonlyRootfs"] = json!(false);
        loose["HostConfig"]["SecurityOpt"] = json!(["label=disable"]);
        loose["Config"]["Timeout"] = json!(0);
        assert_eq!(
            reasons(true, &loose),
            [
                "c has a writable root file system",
                "c can gain new privileges",
                "c has a 0-second limit, not 30",
            ]
        );
        // Podman writes no security options as an empty list; null reads the same.
        for options in [json!([]), json!(null)] {
            let mut none = setup.clone();
            none["HostConfig"]["SecurityOpt"] = options;
            assert_eq!(reasons(true, &none), ["c can gain new privileges"]);
        }
        let mut missing = setup;
        for field in ["ReadonlyRootfs", "SecurityOpt"] {
            missing["HostConfig"].as_object_mut().unwrap().remove(field);
        }
        missing["Config"].as_object_mut().unwrap().remove("Timeout");
        assert_eq!(
            reasons(true, &missing),
            [
                "c's record has no read-only flag",
                "c's record has no security options",
                "c's record has no time limit",
            ]
        );
        // Another container needs none of them, and the report still lists what it has.
        let mut other = record(&json!(null), &json!(["CAP_CHOWN"]));
        other["HostConfig"]["ReadonlyRootfs"] = json!(false);
        other["HostConfig"]["SecurityOpt"] = json!([]);
        other["Config"]["Timeout"] = json!(0);
        let mut found = Vec::new();
        let listed = entry("c", false, &[], &other, &mut found);
        assert_eq!(found, Vec::<String>::new());
        assert_eq!(listed["read_only"], json!(false));
        assert_eq!(listed["no_new_privileges"], json!(false));
        assert_eq!(listed["timeout"], json!(0));
    }

    #[test]
    fn containers_add_nothing_and_hold_no_denied_capability() {
        // Podman writes an empty list as null or as an array.
        for empty in [json!(null), json!([])] {
            let defaults = record(&empty, &json!(["CAP_CHOWN", "CAP_KILL"]));
            assert_eq!(reasons(false, &defaults), Vec::<String>::new());
            // The reason names only the denied capability, not the defaults held beside it.
            for denied in ["CAP_NET_ADMIN", "CAP_SYS_ADMIN"] {
                let held = record(&empty, &json!(["CAP_CHOWN", denied]));
                assert_eq!(
                    reasons(false, &held),
                    [format!("c holds capabilities [\"{denied}\"]")]
                );
            }
        }
        let added = record(&json!(["CAP_SYS_PTRACE"]), &json!(null));
        assert_eq!(
            reasons(false, &added),
            ["c adds capabilities [\"CAP_SYS_PTRACE\"]"]
        );
    }

    #[test]
    fn a_record_without_capability_fields_is_a_finding() {
        let mut missing = record(&json!(null), &json!(null));
        missing["HostConfig"] = json!({});
        missing.as_object_mut().unwrap().remove("EffectiveCaps");
        assert_eq!(
            reasons(false, &missing),
            [
                "c's record has no added capability list",
                "c's record has no effective capability list",
                "c's record has no privileged flag",
            ]
        );
        let malformed = record(&json!("CAP_NET_ADMIN"), &json!([1]));
        assert_eq!(reasons(false, &malformed).len(), 2);
        let mut privileged = record(&json!(null), &json!(null));
        privileged["HostConfig"]["Privileged"] = json!(true);
        assert_eq!(reasons(false, &privileged), ["c runs privileged"]);
    }

    #[test]
    fn the_report_gives_the_privileged_flag_only_as_a_boolean() {
        let mut found = Vec::new();
        let listed = entry(
            "c",
            false,
            &[],
            &record(&json!(null), &json!(null)),
            &mut found,
        );
        assert_eq!(listed["privileged"], json!(false));
        assert_eq!(found, Vec::<String>::new());
        for flag in [json!("false"), json!(0), json!({"value": false})] {
            let mut odd = record(&json!(null), &json!(null));
            odd["HostConfig"]["Privileged"] = flag.clone();
            let mut found = Vec::new();
            let listed = entry("c", false, &[], &odd, &mut found);
            assert_eq!(found, ["c's record has no privileged flag"], "{flag}");
            assert_eq!(listed["privileged"], json!(null), "{flag}");
        }
    }
}
