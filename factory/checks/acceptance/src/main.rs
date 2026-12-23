//! Runs a suite's released clients against the packaged product with no external network.
//!
//! The product starts with no network, and the recorder, the probes, and the scenario clients
//! join its loopback-only network namespace, where the recorder answers name lookups. Client
//! version commands run in namespaces of their own. For a suite with link-local `addresses`,
//! such as a cloud host's fixed metadata address, a holder with no network owns the namespace
//! instead: a short-lived setup container, the only container with an added capability, joins it
//! first and adds the addresses to its loopback interface, and the product and the others join
//! after that. A probe confirms the boundary before any client runs. The report records images,
//! versions, the environment, destinations, and scenario counts, and the exit status is 0 only
//! when every required scenario passed.
//!
//! No container starts unless each required scenario first traces to a specification pack case
//! with a cited source, a settled expected result, and a client release that the suite runs.
//!
//! Once the product passes, `--control` runs the suite again against a product that closes
//! every connection. Each required scenario must then fail with a recorded failure. A pass shows
//! a test that doesn't exercise the product; a skip, an error, or no result shows nothing about
//! whether it does, so each of them fails the check too.
//!
//! `--replay FILE` runs no client. It starts the product the same way, confirms the boundary,
//! and replays a service page's demonstrations on the product image with the variables the
//! page's setup assigns, so the page's output can be compared with what the product printed.
//! Setup that is anything but such assignments runs nothing. The report is then a transcript; its
//! exit status is 0 when the replay ran inside the boundary, whatever the commands printed.
//!
//! `--build-image` runs the check's own cargo commands, the run harness and the pack validator,
//! in the pinned build image instead of with the host's cargo; see the `factory-build-image` crate.
//! An enforcing `SELinux` host denies the harness's container the engine socket, and
//! `--disable-selinux-labels` turns that container's labelling off.

mod args;
mod control;
mod engine;
mod link_local;
mod replay;
mod session;
mod setup;
mod suite;
mod trace;
mod verdict;
mod versions;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use args::Args;
use engine::{Run, podman};
use factory_build_image::{Cargo, EngineAdmission};
use session::Product;

const USAGE: &str = "usage: acceptance --image IMAGE --suite FILE --report FILE|- \
     [--timeout SECONDS] [--control] [--build-image [--disable-selinux-labels]]\n       \
     acceptance --evaluation FILE --report FILE|- [--timeout SECONDS] \
     [--build-image [--disable-selinux-labels]]\n       \
     acceptance --replay FILE --image IMAGE --suite FILE --report FILE|- [--timeout SECONDS] \
     [--build-image [--disable-selinux-labels]]";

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
    // A replay's plan is read and its setup checked before anything is provisioned, so a setup
    // the replay refuses gives its transcript without any engine command.
    let plan = args.replay.as_deref().map(read_plan).transpose()?;
    if let Some(plan) = &plan
        && let Err(refused) = setup::environment(&plan.setup, &plan.demonstrations)
    {
        return refused_setup(&args, &suite, plan, &refused);
    }
    let admission = EngineAdmission::acquire()?;
    let result = check_admitted(&args, &suite, plan.as_ref(), &admission);
    match result {
        Err(error) => admission.finish(Err(error)),
        Ok((mut outcome, log)) => match admission.finish(Ok(())) {
            Ok(()) => finish(&args, outcome, log.as_deref()),
            Err(error) => {
                outcome.reasons.push(error.clone());
                match finish(&args, outcome, log.as_deref()) {
                    Ok(_) => Err(error),
                    Err(write_error) => Err(format!("{error}\n{write_error}")),
                }
            }
        },
    }
}

fn check_admitted(
    args: &Args,
    suite: &suite::Suite,
    plan: Option<&replay::Plan>,
    admission: &EngineAdmission,
) -> Result<(Outcome, Option<PathBuf>), String> {
    // Provisioning starts containers, so in build-image mode a refused address setup stops the
    // check before it; otherwise the check refuses it just before the run starts.
    if args.build_image {
        addresses(args, suite)?;
    }
    // What the check created for its build image is removed when the check returns.
    let (mut cargo, mut build) = if args.build_image {
        let kept = args
            .report
            .as_ref()
            .map(|report| report.parent().unwrap_or(Path::new("")));
        let (cargo, build) = build_image(kept, args.disable_selinux_labels, admission)?;
        (cargo, Some(build))
    } else {
        (Cargo::Host, None)
    };
    loop {
        let outcome = match plan {
            Some(plan) => replayed(args, suite, plan, &cargo)?,
            None => accepted(args, suite, &cargo)?,
        };
        // A pass with a build cache that other checks can write doesn't stand: the whole check runs
        // again with an empty one of its own, and only that outcome is reported.
        if outcome.reasons.is_empty()
            && let Some(build) = &mut build
            && let Some(fresh) = build.fresh(&cargo)?
        {
            show(&fresh, build);
            cargo = fresh;
            continue;
        }
        let log = build.as_ref().and_then(factory_build_image::Build::log);
        return Ok((outcome, log.map(Path::to_owned)));
    }
}

/// What one run of the check found: its report without the verdict, the verdict's name, `accepted`
/// or `replayed`, the reasons against it, and a one-line summary.
struct Outcome {
    report: Value,
    key: &'static str,
    reasons: Vec<String>,
    summary: String,
}

/// Runs the suite on the product, with the check's cargo commands run by `cargo`.
fn accepted(args: &Args, suite: &suite::Suite, cargo: &Cargo) -> Result<Outcome, String> {
    let pack = args
        .suite
        .parent()
        .unwrap_or(Path::new(""))
        .join(&suite.pack);
    let (trace, untraced) = trace::trace(suite, &pack, cargo)?;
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
        let counts = verdict::score(suite, &[], &mut Vec::new());
        for (key, value) in counts.as_object().into_iter().flatten() {
            report[key] = value.clone();
        }
        let summary = "required scenarios don't trace to the specification pack; no client ran";
        return Ok(Outcome {
            report,
            key: "accepted",
            reasons: untraced,
            summary: summary.to_owned(),
        });
    }
    if !args.build_image {
        addresses(args, suite)?;
    }
    // A recording that can't be read stops the check before any container starts.
    let recorded = verdict::recorded(args.suite.parent().unwrap_or(Path::new("")), suite)?;
    let mut run = Run::start(cargo)?;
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
        suite,
        &args.timeout,
        &mut run,
        &mut report,
        &mut reasons,
    );
    let mut cases = exercised.unwrap_or_else(|e| {
        reasons.push(e);
        Vec::new()
    });
    if let Some(recorded) = &recorded
        && let Err(error) = verdict::compare(recorded, suite, &mut cases)
    {
        reasons.push(error);
    }
    report["inventory"] = session::inventory(&run, &mut reasons);
    report["destinations"] = session::destinations(&run);
    if let Err(error) = run.cleanup() {
        reasons.push(error);
    }
    let counts = verdict::score(suite, &cases, &mut reasons);
    for (key, value) in counts.as_object().into_iter().flatten() {
        report[key] = value.clone();
    }
    let summary = [
        "passed",
        "failed",
        "skipped",
        "errors",
        "missing",
        "excluded",
        "not_compared",
    ]
    .map(|k| format!("{} {}", k.replace('_', " "), counts[k]))
    .join(", ");
    let summary = format!("required {}: {summary}", counts["required"]);
    // A product that fails its own suite already fails; the control would show nothing.
    if reasons.is_empty() && args.control {
        control::control(suite, &args.timeout, cargo, &mut report, &mut reasons);
    }
    Ok(Outcome {
        report,
        key: "accepted",
        reasons,
        summary,
    })
}

/// Provisions the build image for the current directory, keeping its log in `kept`, and shows
/// the pack validator's and run harness's commands on standard error and in the log.
fn build_image(
    kept: Option<&Path>,
    disable_selinux_labels: bool,
    admission: &EngineAdmission,
) -> Result<(Cargo, factory_build_image::Build), String> {
    let (cargo, build) = admission.build_image(Path::new("."), kept, disable_selinux_labels)?;
    show(&cargo, &build);
    Ok((cargo, build))
}

/// Shows the pack validator's and run harness's commands as `cargo` runs them, on standard error
/// and in the provisioning log.
fn show(cargo: &Cargo, build: &factory_build_image::Build) {
    for (role, command) in [
        ("pack validator", cargo.shown(false)),
        ("run harness", cargo.shown(true)),
    ] {
        let line = format!("The {role} runs: {command:?}");
        let _ = writeln!(io::stderr(), "{line}");
        build.note(&line);
    }
}

/// Refuses the suite's address setup unless it runs the operator's approved tools image on
/// rootless Podman, before any run or container starts.
fn addresses(args: &Args, suite: &suite::Suite) -> Result<(), String> {
    suite.approved(args.tools.as_deref())?;
    if !suite.link_local().is_empty() {
        session::rootless()?;
    }
    Ok(())
}

/// The replay plan in the file at `path`.
fn read_plan(path: &Path) -> Result<replay::Plan, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reports a replay whose setup the replay refuses: setup status 2 with the reasons, and no
/// demonstration run.
fn refused_setup(
    args: &Args,
    suite: &suite::Suite,
    plan: &replay::Plan,
    refused: &[String],
) -> Result<bool, String> {
    let report = json!({"suite": {"name": suite.name, "version": suite.version,
        "file": args.suite}, "product": args.image,
        "setup": {"commands": plan.setup, "status": 2, "output": refused.join("\n")},
        "demonstrations": replay::transcript(plan, "", "")});
    let summary = "replayed no command, because the setup isn't one the replay runs";
    let outcome = Outcome {
        report,
        key: "replayed",
        reasons: Vec::new(),
        summary: summary.to_owned(),
    };
    finish(args, outcome, None)
}

/// Replays the demonstrations in `plan`, whose setup the replay runs, on the product, and reports
/// the transcript. The verdict says only whether the replay ran inside the boundary.
fn replayed(
    args: &Args,
    suite: &suite::Suite,
    plan: &replay::Plan,
    cargo: &Cargo,
) -> Result<Outcome, String> {
    if !args.build_image {
        addresses(args, suite)?;
    }
    let mut run = Run::start(cargo)?;
    let _ = writeln!(io::stderr(), "Run ID: {}", run.id);
    let mut report = json!({"suite": {"name": suite.name, "version": suite.version,
        "file": args.suite}, "product": args.image, "run": run.id,
        "engine": podman(&["--version"]).unwrap_or_default(),
        "setup": {"commands": plan.setup, "status": null, "output": ""},
        "demonstrations": []});
    let mut reasons = Vec::new();
    let product = Product {
        image: &args.image,
        args: &suite.product.args,
        env: &suite.product.env,
    };
    let replayed = replay::replay(
        plan,
        &product,
        suite,
        &args.timeout,
        &mut run,
        &mut report,
        &mut reasons,
    );
    if let Err(error) = replayed {
        reasons.push(error);
    }
    report["inventory"] = session::inventory(&run, &mut reasons);
    report["destinations"] = session::destinations(&run);
    if let Err(error) = run.cleanup() {
        reasons.push(error);
    }
    let summary = format!(
        "replayed {} demonstration commands with {} setup variables",
        plan.demonstrations.len(),
        plan.setup.len()
    );
    Ok(Outcome {
        report,
        key: "replayed",
        reasons,
        summary,
    })
}

/// Writes the report unless it goes to standard output only, prints it, and prints the verdict,
/// the outcome's `key` or `not key`, and its reasons to standard error. `key` also names the
/// report's verdict field, and `log`, the build image's provisioning log, is named in the report as
/// `provision_log`.
fn finish(args: &Args, outcome: Outcome, log: Option<&Path>) -> Result<bool, String> {
    let Outcome {
        mut report,
        key,
        reasons,
        summary,
    } = outcome;
    if let Some(log) = log {
        report["provision_log"] = json!(log);
    }
    report[key] = json!(reasons.is_empty());
    report["reasons"] = json!(reasons);
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    if let Some(path) = &args.report {
        fs::write(path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let _ = writeln!(io::stdout(), "{text}");
    let verdict = if reasons.is_empty() {
        key.to_owned()
    } else {
        format!("not {key}")
    };
    let mut stderr = io::stderr().lock();
    let _ = writeln!(stderr, "{summary}\n{verdict}");
    for reason in &reasons {
        let _ = writeln!(stderr, "  {reason}");
    }
    Ok(reasons.is_empty())
}
