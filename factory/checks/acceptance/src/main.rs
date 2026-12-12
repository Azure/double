//! Runs a suite's released clients against the packaged product with no external network.
//!
//! The product starts with no network. Every other container joins its loopback-only network
//! namespace, where a recorder answers name lookups. A probe confirms the boundary before any
//! client runs. The report records images, versions, the environment, destinations, and
//! scenario counts, and the exit status is 0 only when every required scenario passed.
//!
//! No container starts unless each required scenario first traces to a specification pack case
//! with a cited source, a settled expected result, and a client release that the suite runs.
//!
//! Once the product passes, `--control` runs the suite again against a product that closes
//! every connection, and each `--faulty NAME=IMAGE` runs it against a fake with a known defect.
//! A required scenario that passes under control, or a faulty fake the suite accepts, fails
//! the check: either one shows a test that doesn't exercise the product.

mod args;
mod control;
mod engine;
mod session;
mod suite;
mod trace;
mod verdict;

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};

use args::Args;
use engine::{Run, podman};
use session::Product;

const USAGE: &str = "usage: acceptance --image IMAGE --suite FILE --report FILE|- \
     [--timeout SECONDS] [--control] [--faulty NAME=IMAGE]...\n       \
     acceptance --image EVALUATION --suite required --report FILE|- [--timeout SECONDS]";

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

fn check() -> Result<bool, String> {
    let args = args::parse()?;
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
    let product = Product {
        image: &args.image,
        args: &suite.product.args,
        env: &suite.product.env,
    };
    let exercised = session::exercise(
        &product,
        &suite,
        &args.timeout,
        &mut run,
        &mut report,
        &mut reasons,
    );
    let cases = exercised.unwrap_or_else(|e| {
        reasons.push(e);
        Vec::new()
    });
    report["inventory"] = session::inventory(&run, &mut reasons);
    report["destinations"] = session::destinations(&run);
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
    // A product that fails its own suite already fails; the extra sessions would show nothing.
    if reasons.is_empty() {
        if args.control {
            control::control(&suite, &args.timeout, &mut report, &mut reasons);
        }
        control::faulty(
            &suite,
            &args.timeout,
            &args.faulty,
            &mut report,
            &mut reasons,
        );
    }
    finish(&args, report, &reasons, &summary)
}

/// Writes the report unless it goes to standard output only, prints it, and prints the verdict
/// and its reasons to standard error.
fn finish(
    args: &Args,
    mut report: Value,
    reasons: &[String],
    summary: &str,
) -> Result<bool, String> {
    report["accepted"] = json!(reasons.is_empty());
    report["reasons"] = json!(reasons);
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    if let Some(path) = &args.report {
        fs::write(path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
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
