//! Runs a suite's released clients against the packaged product with no external network.
//!
//! The product starts with no network. Every other container joins its loopback-only network
//! namespace, where a recorder answers name lookups. A probe confirms the boundary before any
//! client runs. The report records images, versions, the environment, destinations, and
//! scenario counts, and the exit status is 0 only when every required scenario passed.
//!
//! No container starts unless each required scenario first traces to a specification pack case
//! with a cited source, a settled expected result, and a client release that the suite runs.

mod engine;
mod suite;
mod trace;
mod verdict;
mod versions;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::{env, fs};

use serde_json::{Value, json};

use engine::{Run, output, podman};
use suite::Suite;
use verdict::Case;

const USAGE: &str =
    "usage: acceptance --image IMAGE --suite FILE --report FILE [--timeout SECONDS]";
/// The program in the `tools` image that runs the name recorder and the probes, built from
/// `tools.rs`.
const TOOLS: &str = "/usr/local/bin/acceptance-tools";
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

struct Args {
    image: String,
    suite: PathBuf,
    report: PathBuf,
    timeout: String,
}

fn main() -> ExitCode {
    match check() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn arguments() -> Result<Args, String> {
    let mut found = BTreeMap::new();
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        if found.insert(flag.clone(), value).is_some() {
            return Err(format!("{flag} is given twice"));
        }
    }
    let mut take = |flag: &str| found.remove(flag).ok_or_else(|| format!("missing {flag}"));
    let parsed = Args {
        image: take("--image")?,
        suite: take("--suite")?.into(),
        report: take("--report")?.into(),
        timeout: take("--timeout").unwrap_or_else(|_| "600".into()),
    };
    match found.keys().next() {
        Some(flag) => Err(format!("unknown argument {flag}")),
        None => Ok(parsed),
    }
}

fn check() -> Result<bool, String> {
    let args = arguments()?;
    let text =
        fs::read_to_string(&args.suite).map_err(|e| format!("{}: {e}", args.suite.display()))?;
    let suite = suite::parse(&text)?;
    let pack = args
        .suite
        .parent()
        .unwrap_or(Path::new(""))
        .join(&suite.pack);
    let (trace, untraced) = trace::trace(&suite, &pack)?;
    let clients: Vec<Value> = suite
        .client
        .iter()
        .map(|c| json!({"name": c.name, "image": c.image, "versions": c.versions}))
        .collect();
    let mut report = json!({"suite": {"name": suite.name, "version": suite.version,
        "file": args.suite}, "pack": pack, "trace": trace, "product": args.image,
        "clients": clients});
    if !untraced.is_empty() {
        // No client runs, so every required scenario counts as missing. The trace reasons say
        // why; the per-scenario "has no result" reasons would only repeat that no client ran.
        let counts = verdict::score(&suite, &[], &mut Vec::new());
        for (key, value) in counts.as_object().into_iter().flatten() {
            report[key] = value.clone();
        }
        let summary = "required scenarios don't trace to the specification pack; no client ran";
        return finish(&args, report, &untraced, summary);
    }
    let mut run = Run::start()?;
    let _ = writeln!(io::stderr(), "Run ID: {}", run.id);
    report["run"] = json!(run.id);
    report["engine"] = json!(podman(&["--version"]).unwrap_or_default());
    let mut reasons = Vec::new();
    let cases = exercise(&args, &suite, &mut run, &mut report, &mut reasons).unwrap_or_else(|e| {
        reasons.push(e);
        Vec::new()
    });
    report["inventory"] = inventory(&run, &mut reasons);
    report["destinations"] = destinations(&run);
    if let Err(error) = run.cleanup() {
        reasons.push(error);
    }
    let counts = verdict::score(&suite, &cases, &mut reasons);
    for (key, value) in counts.as_object().into_iter().flatten() {
        report[key] = value.clone();
    }
    let summary = [
        "passed", "failed", "skipped", "errors", "missing", "excluded",
    ]
    .map(|k| format!("{k} {}", counts[k]))
    .join(", ");
    let summary = format!("required {}: {summary}", counts["required"]);
    finish(&args, report, &reasons, &summary)
}

/// Writes the report, prints it, and prints the verdict and its reasons to standard error.
fn finish(
    args: &Args,
    mut report: Value,
    reasons: &[String],
    summary: &str,
) -> Result<bool, String> {
    report["accepted"] = json!(reasons.is_empty());
    report["reasons"] = json!(reasons);
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    fs::write(&args.report, &text).map_err(|e| format!("{}: {e}", args.report.display()))?;
    let _ = writeln!(io::stdout(), "{text}");
    let verdict = if reasons.is_empty() {
        "accepted"
    } else {
        "not accepted"
    };
    let mut stderr = io::stderr().lock();
    let _ = writeln!(stderr, "{summary}\n{verdict}");
    for reason in reasons {
        let _ = writeln!(stderr, "  {reason}");
    }
    Ok(reasons.is_empty())
}

/// Starts the product and clients, confirms the network boundary, and collects runner results.
fn exercise(
    args: &Args,
    suite: &Suite,
    run: &mut Run,
    report: &mut Value,
    reasons: &mut Vec<String>,
) -> Result<Vec<Case>, String> {
    let mut images = BTreeMap::new();
    let references = [&args.image, &suite.tools].into_iter();
    for reference in references.chain(suite.client.iter().map(|c| &c.image)) {
        if !images.contains_key(reference) {
            let id = podman(&["image", "inspect", "--format", "{{.Id}}", reference])?;
            images.insert(reference.clone(), id);
        }
    }
    report["images"] = json!(images);
    let none = BTreeMap::new();
    let mut product = run.container("product", "none", &suite.product.env)?;
    output(
        product
            .args(["-d", images[&args.image].as_str()])
            .args(&suite.product.args),
    )?;
    let shared = format!("container:{}", run.started[0]);
    let tools = images[&suite.tools].as_str();
    let mut recorder = run.container("recorder", &shared, &none)?;
    output(
        recorder
            .args(["-d", tools, TOOLS, "recorder"])
            .args(&suite.hosts),
    )?;

    // No client runs unless each image holds the versions the suite declares.
    let mut mismatched = Vec::new();
    for client in &suite.client {
        let image = images[&client.image].as_str();
        match versions::verify(run, client, image, &args.timeout) {
            Ok(found) => mismatched.extend(found),
            Err(error) => mismatched.push(format!(
                "the version command of client {} failed: {error}",
                client.name
            )),
        }
    }
    if !mismatched.is_empty() {
        reasons.extend(mismatched);
        return Ok(Vec::new());
    }

    let wait = suite.ready_seconds.to_string();
    let mut probe = |run: &mut Run, mode: &str, ports: &[u16]| -> Result<bool, String> {
        let mut command = run.container(mode, &shared, &none)?;
        command.args([tools, TOOLS, mode, &wait]);
        let found = output(command.args(ports.iter().map(u16::to_string)))?;
        let found: Value = serde_json::from_str(&found).map_err(|e| format!("{mode}: {e}"))?;
        let findings = found["findings"].as_array().cloned().unwrap_or_default();
        reasons.extend(findings.iter().filter_map(Value::as_str).map(str::to_owned));
        report["environment"][mode] = found;
        Ok(findings.is_empty())
    };
    if !probe(run, "boundary", &[suite.product.ready])? {
        return Ok(Vec::new());
    }
    let services: Vec<u16> = suite.client.iter().filter_map(|c| c.ready).collect();
    for client in suite.client.iter().filter(|c| c.ready.is_some()) {
        let mut command = run.container(&client.name, &shared, &client.env)?;
        output(
            command
                .args(["-d", images[&client.image].as_str()])
                .args(&client.args),
        )?;
    }
    if !services.is_empty() && !probe(run, "readiness", &services)? {
        return Ok(Vec::new());
    }

    let directory = run.directory("results")?;
    let mut cases = Vec::new();
    for client in &suite.client {
        let Some(results) = &client.results else {
            continue;
        };
        let mut command = run.container(&client.name, &shared, &client.env)?;
        command.args([
            "-d",
            "--timeout",
            &args.timeout,
            images[&client.image].as_str(),
        ]);
        output(command.args(&client.args))?;
        let name = run.started.last().map_or("", String::as_str);
        let status = podman(&["wait", name])?;
        let _ = Command::new("podman")
            .args(["logs", name])
            .stdout(Stdio::from(io::stderr()))
            .status();
        report["runners"][&client.name] = json!(status.parse::<i64>().ok());
        let file = directory.join(&client.name);
        let source = format!("{name}:{results}");
        let copied = output(
            Command::new("podman")
                .args(["cp", source.as_str()])
                .arg(&file),
        );
        let read = copied.and_then(|_| fs::read_to_string(&file).map_err(|e| e.to_string()));
        match read.and_then(|text| verdict::parse(&text)) {
            Ok(found) => cases.extend(found),
            Err(error) => reasons.push(format!("{} gave no results: {error}", client.name)),
        }
    }
    Ok(cases)
}

/// Lists each container's mount destinations and environment names, never values, and adds a
/// reason for any mount or any engine or credential setting.
fn inventory(run: &Run, reasons: &mut Vec<String>) -> Value {
    let mut entries = Vec::new();
    for name in &run.started {
        let inspected = podman(&["container", "inspect", name])
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        let container = match inspected {
            Ok(all) => all[0].clone(),
            Err(error) => {
                reasons.push(error);
                continue;
            }
        };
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
        entries.push(json!({"container": name, "mounts": mounts, "environment": environment}));
    }
    json!(entries)
}

/// Lists the names clients looked up, from the recorder's log after the boundary probe's marker.
fn destinations(run: &Run) -> Value {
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
