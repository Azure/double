//! The rules a schema can't state for the official-integration workflow's steps: each output
//! against the scope, the pinned package, the command group, the client test, and the decisions
//! the person running the factory recorded.
use crate::{
    Defect,
    crates::{checked_out, started},
    defect,
    late::{commit_id, kept},
    record::Attempt,
    schema,
    scope::{items, text},
    workflow,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// The steps this module checks: the workflow's own, and the service-build steps that call the
/// workflow, whose output is the returned result.
pub(crate) const STEPS: &[&str] = &[
    "select-package",
    "expose-controls",
    "run-client-tests",
    "test-client-view",
    "return-result",
    "official-integration",
    "integrate-before-double",
];

/// The step contract from which the workflow runs the client tests itself in
/// `run-client-tests`: expose-controls names the acceptance suite, and test-client-view
/// classifies the report that step kept instead of running clients.
pub(crate) const CLIENT_RUN: u8 = 57;

/// The step contract from which expose-controls reads the acceptance suite it names, and the
/// specification pack that suite cites, with the parsers the client tests run.
pub(crate) const SUITE_CHECKED: u8 = 58;

/// The step contract from which expose-controls lists in `unserved` each scope client whose
/// plane's scope operations select-package marks all unsupported, and run-client-tests needs no
/// scenario that client ran.
pub(crate) const UNSERVED: u8 = 59;

/// The step contract from which run-client-tests refuses a failed case whose `detail` records no
/// error message, and test-client-view's `scenario-failed` finding carries the error the case
/// recorded, so the repair task the next expose-controls attempt receives names it.
pub(crate) const CLIENT_ERROR: u8 = 60;

/// The step contract from which a test-client-view failure whose every finding is one of
/// [`OWN_OUTPUT`] returns to test-client-view, a scenario whose runner reports no client the
/// scope pins fails `client-run-unpinned` rather than `client-runner-mismatch`, and the prompt
/// names the package select-scope pins as each case's client.
pub(crate) const CLIENT_REPAIR: u8 = 61;

/// The step contract from which the runner gives test-client-view's prompt the exact path of the
/// report run-client-tests kept, and the prompt says the report's own `run` isn't part of it. The
/// check is unchanged.
pub(crate) const REPORT_PATH: u8 = 62;

/// The test-client-view findings that only test-client-view's output decides, given the inputs
/// it read and the report run-client-tests kept, so a new output corrects each without another
/// client run. Findings that depend on what the suite ran, or on files only the runner restores,
/// aren't here. `package-unsupported` is here because a new output corrects it by listing the
/// operation as a limitation with a Learn citation; `limitation-unreported` isn't, because only
/// return-result's check raises it.
pub(crate) const OWN_OUTPUT: &[&str] = &[
    "client-report-uncited",
    "client-runner-mismatch",
    "client-unpinned",
    "client-outcome-mismatch",
    "gap-unfounded",
    "gap-unreported",
    "block-mismatch",
    "block-input",
    "limitation-mismatch",
    "limitation-uncited",
    "limitation-passed",
    "limitation-covered",
    "digest-mismatch",
    "scenario-duplicate",
    "scenario-unrequired",
    "package-unsupported",
];

/// Whether a failure of `step` under `contract` returns to that step: from [`CLIENT_REPAIR`], a
/// test-client-view failure whose every finding is one of [`OWN_OUTPUT`].
pub(crate) fn own_output(step: &str, contract: u8, defects: &[Defect]) -> bool {
    step == "test-client-view"
        && contract >= CLIENT_REPAIR
        && !defects.is_empty()
        && defects.iter().all(|found| OWN_OUTPUT.contains(&found.code))
}

/// The most characters of a case's recorded error a finding quotes.
const ERROR_CHARS: usize = 400;

/// A Microsoft page that states a limitation of an official implementation.
const LEARN: &str = "https://learn.microsoft.com/";

/// The defects in `step`'s output. `input` finds a step input by name; a missing input skips
/// the rules that compare with it. `attempt` is the attempt that returned an output a run
/// retains.
pub(crate) fn check<'v>(
    step: &str,
    output: &Value,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
    attempt: Option<&Attempt>,
) -> Result<Vec<Defect>, String> {
    let none = Value::Null;
    let scope = input("select-scope").unwrap_or(&none);
    let package = input("select-package").unwrap_or(&none);
    let controls = input("expose-controls").unwrap_or(&none);
    let routing = contract >= crate::ROUTING;
    Ok(match step {
        "select-package" => {
            let decisions = input("package-decisions").unwrap_or(&none);
            let mut defects = decisions_input("package-decisions", decisions, workflow, contract)?;
            defects.extend(select(output, scope, decisions));
            defects
        }
        "expose-controls" => {
            let mut defects = expose(output, package);
            if contract >= SUITE_CHECKED {
                defects.extend(suite_checked(text(output, "suite")).err());
            }
            if contract >= UNSERVED {
                defects.extend(unserved(output, scope, package).1);
            }
            defects
        }
        "run-client-tests" => {
            let exempt = if contract >= UNSERVED {
                unserved(controls, scope, package).0
            } else {
                BTreeSet::new()
            };
            let mut defects = client_tests(output, scope, package, &exempt, attempt);
            if contract >= CLIENT_ERROR {
                defects.extend(case_errors(output));
            }
            defects
        }
        "test-client-view" => {
            let decisions = input("test-decisions").unwrap_or(&none);
            let mut defects = decisions_input("test-decisions", decisions, workflow, contract)?;
            let errors = if contract >= CLIENT_ERROR {
                case_errors_of(input("run-client-tests"))
            } else {
                BTreeMap::new()
            };
            defects.extend(client_view(
                output, scope, package, controls, decisions, routing, &errors,
            ));
            if contract >= CLIENT_RUN {
                let repair = contract >= CLIENT_REPAIR;
                let report = input("run-client-tests");
                defects.extend(reported(output, scope, report, attempt, repair));
            } else if let Some(attempt) = attempt {
                defects.extend(client_runs(output, attempt));
            }
            defects
        }
        "return-result" | "official-integration" | "integrate-before-double" => {
            let mut defects = returned(
                output,
                scope,
                package,
                controls,
                input("test-client-view").unwrap_or(&none),
                routing,
            );
            if contract >= COMMITTED {
                let target = input("target-base").and_then(Value::as_str);
                let accepted = attempt.is_some_and(|attempt| attempt.accepted);
                defects.extend(committed(
                    output,
                    controls,
                    target,
                    &workflow::root(workflow),
                    accepted,
                ));
            }
            defects
        }
        _ => Vec::new(),
    })
}

/// The contract from which the official integration's `return-result` step and the service
/// build's call steps take the integration only as a commit: the commit the result returns holds
/// the integration on the target base, and the service worktree sits at it with nothing
/// uncommitted, so the steps after it build on it. `return-result` retries a result that fails
/// this, where the call step has one attempt. Revalidating an accepted result checks its commit
/// and not the worktree, which later steps move on. A run on an earlier contract keeps the
/// verdicts its check gave.
pub(crate) const COMMITTED: u8 = 52;

/// The commit build-protocol-crates starts from: from contract 52, under the `both` outcome,
/// the official integration's commit, which holds the integration on the target base; otherwise
/// the target base.
pub(crate) fn crates_base<'v>(
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Option<&'v str> {
    match input("integrate-before-double").filter(|_| contract >= COMMITTED) {
        Some(integrated) => Some(text(integrated, "commit")),
        None => input("target-base").and_then(Value::as_str),
    }
}

/// Defects for a returned result whose `base` isn't the commit `target` names, whose `commit`
/// doesn't hold the integration on it, or whose integration isn't all in that commit: a
/// `commit` that is the base, a file in `tests` or `documentation`, or in the `files` of
/// expose-controls' output `controls`, it doesn't add or change (such as one it deletes), or a
/// service worktree at `root` that isn't at `commit` with nothing uncommitted. The call steps
/// take no `controls`, so only return-result compares its files. When the run already `accepted`
/// the result, later steps have committed on it, so the worktree isn't checked.
fn committed(
    output: &Value,
    controls: &Value,
    target: Option<&str>,
    root: &Path,
    accepted: bool,
) -> Vec<Defect> {
    let base = text(output, "base");
    let commit = text(output, "commit");
    // The schema reports a malformed commit; Git is never given one.
    if !commit_id(commit) {
        return Vec::new();
    }
    let Some(target) = target else {
        return vec![defect(
            "target-base-unresolved",
            format!("the workflow passes no target base, so {base} can't be verified"),
        )];
    };
    let mut defects = Vec::new();
    if commit_id(base) {
        defects.extend(started(root, target, base, commit));
    } else {
        defects.push(defect(
            "base-mismatch",
            format!(
                "{base} isn't a commit ID: record the full ID of the commit the target base names"
            ),
        ));
    }
    if base == commit {
        defects.push(defect(
            "integration-uncommitted",
            format!(
                "the result returns its base {base} as `commit`: commit the integration and \
                 return that commit"
            ),
        ));
    } else if commit_id(base) {
        match kept(root, base, commit) {
            Ok(files) => {
                let missing: BTreeSet<&str> = [
                    (output, "tests"),
                    (output, "documentation"),
                    (controls, "files"),
                ]
                .into_iter()
                .flat_map(|(value, list)| items(value, list))
                .filter_map(Value::as_str)
                .filter(|file| !files.iter().any(|changed| changed == file))
                .collect();
                if !missing.is_empty() {
                    defects.push(defect(
                        "integration-uncommitted",
                        format!(
                            "{commit} doesn't add or change {} from {base}: commit every file the \
                             integration adds or changes",
                            joined(missing)
                        ),
                    ));
                }
            }
            Err(error) => {
                defects.push(defect("diff-failed", format!("{base}...{commit}: {error}")));
            }
        }
    }
    if !accepted {
        defects.extend(checked_out(root, commit));
    }
    defects
}

/// A decisions input against `schemas/decisions.schema.json` beside the workflow.
fn decisions_input(
    name: &str,
    decisions: &Value,
    workflow: &Path,
    contract: u8,
) -> Result<Vec<Defect>, String> {
    if decisions.is_null() {
        return Ok(Vec::new());
    }
    let schema = workflow
        .parent()
        .unwrap_or(Path::new("."))
        .join("schemas/decisions.schema.json");
    Ok(schema::validate(&schema, decisions, contract)?
        .into_iter()
        .map(|found| defect("input-invalid", format!("{name}: {}", found.detail)))
        .collect())
}

/// The items `decisions` settles with `kind`.
fn decided<'v>(decisions: &'v Value, kind: &str) -> BTreeSet<&'v str> {
    items(decisions, "decisions")
        .iter()
        .filter(|decision| text(decision, "decision") == kind)
        .map(|decision| text(decision, "item"))
        .collect()
}

/// The text at `key` in each entry of the array at `list`.
fn names<'v>(value: &'v Value, list: &str, key: &str) -> BTreeSet<&'v str> {
    items(value, list)
        .iter()
        .map(|entry| text(entry, key))
        .collect()
}

fn joined<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names
        .into_iter()
        .map(|name| format!("{name:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The gap flag and block agree with the items no decision settles yet: `gap` is true exactly
/// when one holds the run, and the block lists exactly those items. The block names `input`
/// when decisions in it can settle every item, and names no input when `input` is `None`.
fn held(output: &Value, holding: &BTreeSet<&str>, input: Option<&str>, defects: &mut Vec<Defect>) {
    match output["gap"].as_bool() {
        Some(false) if !holding.is_empty() => defects.push(defect(
            "gap-unreported",
            format!(
                "no decision settles {}, so gap must be true",
                joined(holding.iter().copied())
            ),
        )),
        Some(true) if holding.is_empty() => defects.push(defect(
            "gap-unfounded",
            "every item is supported or decided, so gap must be false",
        )),
        _ => {}
    }
    let Some(block) = output.get("block").filter(|_| !holding.is_empty()) else {
        return;
    };
    let listed: BTreeSet<&str> = items(block, "items")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if listed != *holding {
        defects.push(defect(
            "block-mismatch",
            format!("block.items must be {}", joined(holding.iter().copied())),
        ));
    }
    if block.get("input").and_then(Value::as_str) != input {
        defects.push(defect(
            "block-input",
            input.map_or_else(
                || "no decision settles every item, so block must name no input".to_owned(),
                |input| format!("block.input must be {input}"),
            ),
        ));
    }
}

/// The output pins the digest select-package pinned.
fn same_digest(output: &Value, package: &Value, defects: &mut Vec<Defect>) {
    let pinned = &package["package"]["digest"];
    if !package.is_null() && output["digest"] != *pinned {
        defects.push(defect(
            "digest-mismatch",
            format!("digest must be {pinned}"),
        ));
    }
}

/// Under the `both` outcome the service build builds a double that serves every required
/// scenario, so a documented limitation of the official implementation holds nothing: it is a
/// coverage gap of the official side, which the result still reports.
fn double_owns(scope: &Value) -> bool {
    scope["outcome"] == "both"
}

/// select-package pins the scope's official implementation, accounts for every scope
/// operation, and holds the run for each item no decision settles. Under the `both` outcome an
/// unsupported operation holds nothing.
fn select(output: &Value, scope: &Value, decisions: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !scope.is_null() {
        for key in ["name", "version"] {
            if output["package"][key] != scope["official"][key] {
                defects.push(defect(
                    "package-mismatch",
                    format!("package.{key} differs from the scope's official implementation"),
                ));
            }
        }
        let wanted = names(scope, "operations", "name");
        let mut listed = BTreeSet::new();
        for name in items(output, "operations").iter().map(|o| text(o, "name")) {
            if !wanted.contains(name) {
                defects.push(defect(
                    "operation-unaccounted",
                    format!("{name}: not a scope operation"),
                ));
            } else if !listed.insert(name) {
                defects.push(defect(
                    "operation-unaccounted",
                    format!("{name}: listed twice"),
                ));
            }
        }
        for name in wanted.difference(&listed) {
            defects.push(defect(
                "operation-unaccounted",
                format!("{name}: missing from operations"),
            ));
        }
    }
    let leave = decided(decisions, "leave-unsupported");
    let accepted = decided(decisions, "accept-terms");
    let mut holding = BTreeSet::new();
    let terms = text(&output["terms"], "name");
    if output["terms"]["requires_acceptance"] == true && !accepted.contains(terms) {
        holding.insert(terms);
    }
    for operation in items(output, "operations") {
        let name = text(operation, "name");
        if operation["supported"] == false && !double_owns(scope) && !leave.contains(name) {
            holding.insert(name);
        }
    }
    let offline = output["offline"]["runs"] == false;
    if offline {
        holding.insert("offline");
    }
    let input = (!offline).then_some("package-decisions");
    held(output, &holding, input, &mut defects);
    defects
}

/// Whether select-package pinned a container image: its `package.location` is an image
/// reference, such as `mcr.microsoft.com/azure-storage/azurite:3.38.0`, and no URL. The part
/// before the first `/` names a registry host, as in the reference grammar that container
/// engines share: `localhost`, a domain whose labels are letters, digits, and inner hyphens
/// joined by at least one `.`, or a single such label with a port, each optionally followed by
/// `:<port>`. So a relative path such as `./x/y` or `../x`, a drive such as `C:/x`, a package
/// URL such as `pkg:npm/x`, and a Git remote such as `git@host:org/repo` aren't images.
pub(crate) fn image(package: &Value) -> bool {
    let location = text(&package["package"], "location");
    let Some((host, _)) = location.split_once('/') else {
        return false;
    };
    let (name, port) = match host.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host, None),
    };
    let label = |label: &str| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    let port_valid =
        port.is_none_or(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
    !location.contains("://")
        && port_valid
        && name.split('.').all(label)
        && (name == "localhost" || name.contains('.') || port.is_some())
}

/// An image runs only when something starts it, so an integration of one has at least one
/// command that calls its controls, and the client test runs at least one.
fn image_commands(output: &Value, package: &Value, defects: &mut Vec<Defect>) {
    if image(package) && items(output, "commands").is_empty() {
        defects.push(defect(
            "commands-empty",
            format!(
                "select-package pins the image {}, so commands needs at least one command that \
                 calls its controls",
                text(&package["package"], "location")
            ),
        ));
    }
}

/// expose-controls calls only documented controls, accounts for each one, turns telemetry off
/// with the documented switch, and gives a pinned image at least one command.
fn expose(output: &Value, package: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    let mut commands = BTreeSet::new();
    for name in items(output, "commands").iter().map(|c| text(c, "command")) {
        if !commands.insert(name) {
            defects.push(defect("command-duplicate", name));
        }
    }
    if package.is_null() {
        return defects;
    }
    same_digest(output, package, &mut defects);
    image_commands(output, package, &mut defects);
    let documented = names(package, "controls", "control");
    let called = names(output, "commands", "control");
    let omitted = names(output, "omitted", "control");
    for control in called.union(&omitted).filter(|c| !documented.contains(*c)) {
        defects.push(defect("control-undocumented", *control));
    }
    for control in documented
        .iter()
        .filter(|c| !called.contains(*c) && !omitted.contains(*c))
    {
        defects.push(defect(
            "control-unaccounted",
            format!("{control}: neither called nor omitted"),
        ));
    }
    let switch = &package["telemetry"]["switch"];
    if output["telemetry_off"] != *switch {
        if switch.is_null() {
            defects.push(defect(
                "control-undocumented",
                "telemetry_off sets a switch select-package doesn't record",
            ));
        } else {
            defects.push(defect(
                "telemetry-on",
                format!("telemetry_off must set {switch}"),
            ));
        }
    }
    defects
}

/// The suite at `suite`, a repository path, and the specification pack it cites pass the parsers
/// the client tests run before any client starts, so a suite or pack they would refuse fails
/// here with their message: `suite-invalid` names the suite, `pack-invalid` the pack. An empty
/// `suite` is the schema's to refuse.
fn suite_checked(suite: &str) -> Result<(), Defect> {
    if suite.is_empty() {
        return Ok(());
    }
    let invalid = |why: String| defect("suite-invalid", format!("{suite}: {why}"));
    if !crate::run::repository_path(suite) {
        return Err(invalid(
            "isn't a path relative to the repository with no `..` part".to_owned(),
        ));
    }
    let read = std::fs::read_to_string(suite)
        .map_err(|error| invalid(format!("cannot read it: {error}")))?;
    let parsed = crate::suite::parse(&read).map_err(invalid)?;
    let pack = Path::new(suite)
        .parent()
        .unwrap_or(Path::new(""))
        .join(&parsed.pack);
    let shown = pack.display();
    let read = std::fs::read_to_string(&pack)
        .map_err(|error| defect("pack-invalid", format!("{shown}: cannot read it: {error}")))?;
    factory_schemas::check(&read)
        .map(drop)
        .map_err(|why| defect("pack-invalid", format!("{shown}: {why}")))
}

/// The scope clients `controls` lists in `unserved`, by package and version, that select-package
/// serves none of their plane's operations for, and a defect for each entry that isn't: a client
/// the scope doesn't pin, an operation that isn't one of the scope's on the client's plane, or one
/// of those operations that the entry leaves out or that the package serves. The scope maps no
/// client to the operations it sends, so a client is held to every scope operation on its plane,
/// which its package name gives under the Azure SDK naming rules.
fn unserved<'v>(
    controls: &'v Value,
    scope: &Value,
    package: &Value,
) -> (BTreeSet<(&'v str, &'v str)>, Vec<Defect>) {
    let unsupported = package_unsupported(package);
    let operations = names(scope, "operations", "name");
    let mut listed = BTreeSet::new();
    let mut defects = Vec::new();
    for entry in items(controls, "unserved") {
        let client = &entry["client"];
        let pinned = (text(client, "package"), text(client, "version"));
        let shown = format!("{} {}", pinned.0, pinned.1);
        let mut valid = items(scope, "clients").contains(client);
        if !valid {
            defects.push(defect(
                "unserved-invalid",
                format!("{shown}: isn't a released client of the scope"),
            ));
        }
        let plane = client_plane(pinned.0);
        let sent: BTreeSet<&str> = items(scope, "operations")
            .iter()
            .filter(|operation| operation["plane"] == plane)
            .map(|operation| text(operation, "name"))
            .collect();
        let named: BTreeSet<&str> = entry["operations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if sent.is_empty() {
            valid = false;
            defects.push(defect(
                "unserved-invalid",
                format!("{shown}: the scope has no {plane}-plane operation for the client to send"),
            ));
        }
        for name in named.union(&sent) {
            let why = if !operations.contains(name) {
                "isn't an operation of the scope".to_owned()
            } else if !sent.contains(name) {
                format!(
                    "isn't one of the scope's {plane}-plane operations, the ones the client sends"
                )
            } else if !unsupported.contains(name) {
                "select-package marks it supported, so the client needs a scenario it ran"
                    .to_owned()
            } else if !named.contains(name) {
                format!("is one of the scope's {plane}-plane operations, so the entry lists it")
            } else {
                continue;
            };
            valid = false;
            defects.push(defect(
                "unserved-invalid",
                format!("{shown}: {name}: {why}"),
            ));
        }
        if valid {
            listed.insert(pinned);
        }
    }
    (listed, defects)
}

/// The plane a released client's operations are on: `control` for a package the Azure SDK
/// guidelines name as a management (Azure Resource Manager) library, and `data` for every other
/// package. Select-scope records a client as its language, package and version only, so the
/// package name is the record of its plane. Management packages are `azure-mgmt-*` in Python,
/// `@azure/arm-*` in JavaScript, `Azure.ResourceManager` and `Azure.ResourceManager.*` in .NET,
/// the `com.azure.resourcemanager` group or an `azure-resourcemanager` or
/// `azure-resourcemanager-*` artifact, with or without its group, in Java, and a module under
/// `/sdk/resourcemanager/` or a bare `arm*` module name in Go.
fn client_plane(package: &str) -> &'static str {
    let package = package.trim().to_ascii_lowercase();
    let java = match package.split_once(':') {
        Some((group, artifact)) => {
            group == "com.azure.resourcemanager" || java_management(artifact)
        }
        None => package == "com.azure.resourcemanager" || java_management(&package),
    };
    let management = package.starts_with("azure-mgmt-")
        || package.starts_with("@azure/arm-")
        || package == "azure.resourcemanager"
        || package.starts_with("azure.resourcemanager.")
        || java
        || package.contains("/sdk/resourcemanager/")
        || go_management(&package);
    if management { "control" } else { "data" }
}

/// Whether a bare Go module name is a management library: `arm` and the service, such as
/// `armcosmos`.
fn go_management(module: &str) -> bool {
    module.strip_prefix("arm").is_some_and(|service| {
        !service.is_empty() && service.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Whether a Maven artifact is a Java management library: `azure-resourcemanager`, the umbrella
/// artifact, or `azure-resourcemanager-*` for one service.
fn java_management(artifact: &str) -> bool {
    artifact == "azure-resourcemanager" || artifact.starts_with("azure-resourcemanager-")
}

/// The operations select-package marks unsupported. The official implementation doesn't serve
/// them, whatever the outcome, so the client test lists each as a limitation and the returned
/// result lists each in `unsupported`, where the service build's double takes it over under
/// `both`.
fn package_unsupported(package: &Value) -> BTreeSet<&str> {
    items(package, "operations")
        .iter()
        .filter(|operation| operation["supported"] == false)
        .map(|operation| text(operation, "name"))
        .collect()
}

/// The scenario IDs and commands whose run failed. A skipped run never reached the official
/// implementation, so it shows nothing about it.
fn failed(view: &Value) -> BTreeSet<&str> {
    let scenarios = items(view, "scenarios")
        .iter()
        .filter(|s| text(s, "outcome") == "failed")
        .map(|s| text(&s["case"], "id"));
    let commands = items(view, "commands")
        .iter()
        .filter(|c| text(c, "outcome") == "failed")
        .map(|c| text(c, "command"));
    scenarios.chain(commands).collect()
}

/// A scenario-duplicate defect for each ID that ids yields more than once.
fn unique<'v>(ids: impl Iterator<Item = &'v str>, defects: &mut Vec<Defect>) {
    let mut seen = BTreeSet::new();
    let twice: BTreeSet<&str> = ids.filter(|id| !seen.insert(*id)).collect();
    for id in twice {
        defects.push(defect(
            "scenario-duplicate",
            format!("{id}: listed more than once"),
        ));
    }
}

/// Each source cites a failed run or a Microsoft page.
fn cited(entry: &Value, failed: &BTreeSet<&str>) -> bool {
    items(entry, "sources")
        .iter()
        .filter_map(Value::as_str)
        .any(|source| failed.contains(source) || source.starts_with(LEARN))
}

/// test-client-view ran every command and every scope operation with a pinned released client,
/// tells limitations from defects, and holds the run for each required limitation no decision
/// settles. A released-client operation outside the scope is a limitation outside the required
/// set: it is reported and never holds the run. From [`crate::ROUTING`] (`routing`), each
/// operation select-package marks unsupported is a cited limitation, and a scenario that passed
/// is no limitation and covers none. Under the `both` outcome a limitation holds nothing, but it
/// is still cited. A scenario that failed names the error `errors` holds for its ID.
fn client_view(
    output: &Value,
    scope: &Value,
    package: &Value,
    controls: &Value,
    decisions: &Value,
    routing: bool,
    errors: &BTreeMap<&str, String>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    same_digest(output, package, &mut defects);
    image_commands(output, package, &mut defects);
    let limited = names(output, "limitations", "item");
    let tested = names(output, "commands", "command");
    if !controls.is_null() {
        let shipped = names(controls, "commands", "command");
        if tested != shipped {
            defects.push(defect(
                "command-untested",
                format!("commands must be exactly {}", joined(shipped)),
            ));
        }
    }
    for command in items(output, "commands") {
        let (name, outcome) = (text(command, "command"), text(command, "outcome"));
        if outcome != "passed" && !limited.contains(name) {
            defects.push(defect("command-failed", format!("{name}: {outcome}")));
        }
    }
    unique(
        items(output, "scenarios")
            .iter()
            .map(|s| text(&s["case"], "id")),
        &mut defects,
    );
    let mut scenarios = BTreeMap::new();
    for scenario in items(output, "scenarios") {
        let (id, outcome) = (text(&scenario["case"], "id"), text(scenario, "outcome"));
        scenarios.insert(id, scenario["required"] == true);
        if outcome != "passed" && !limited.contains(id) {
            let detail = match errors.get(id) {
                Some(error) => format!("{id}: {outcome}: {error}"),
                None => format!("{id}: {outcome}"),
            };
            defects.push(defect("scenario-failed", detail));
        }
    }
    if routing {
        passed_unlimited(output, &limited, &mut defects);
    }
    let operations = names(scope, "operations", "name");
    if !scope.is_null() {
        client_scope(output, scope, &operations, &limited, &mut defects);
    }
    let failed = failed(output);
    for limitation in items(output, "limitations") {
        let item = text(limitation, "item");
        let required = limitation["required"] == true;
        let expected = match scenarios.get(item) {
            Some(scenario) => Some(*scenario),
            None if operations.contains(item) => Some(true),
            None if tested.contains(item) || scope.is_null() => None,
            None => Some(false),
        };
        if expected.is_some_and(|expected| expected != required) {
            defects.push(defect(
                "limitation-mismatch",
                format!("{item}: required must be {}", !required),
            ));
        }
        if !cited(limitation, &failed) {
            defects.push(defect(
                "limitation-uncited",
                format!("{item}: cite the failed scenario or command, or a {LEARN} page"),
            ));
        }
    }
    let unsupported = package_unsupported(package);
    let unlisted = unsupported.iter().filter(|name| !limited.contains(*name));
    for name in unlisted.filter(|_| routing) {
        defects.push(defect(
            "package-unsupported",
            format!(
                "{name}: select-package marks it unsupported, so list it as a limitation that \
                 cites the failed scenario or command, or a {LEARN} page"
            ),
        ));
    }
    let leave = decided(decisions, "leave-unsupported");
    let holding: BTreeSet<&str> = items(output, "limitations")
        .iter()
        .filter(|limitation| limitation["required"] == true && !double_owns(scope))
        .map(|limitation| text(limitation, "item"))
        .filter(|item| !leave.contains(item) && !unsupported.contains(item))
        .collect();
    held(output, &holding, Some("test-decisions"), &mut defects);
    defects
}

/// Each scenario's `artifact` is a client run output the client test's attempt wrote in the
/// run's `client-view` folder, where its prompt has it write them: a file that is missing or
/// outside that folder, such as a file the runner wrote, fails `client-file-missing`, and one
/// last written before the attempt began fails `client-file-stale`.
fn client_runs(output: &Value, attempt: &Attempt) -> Vec<Defect> {
    let mut defects = Vec::new();
    let folder = format!("{}client-view/", attempt.run);
    for scenario in items(output, "scenarios") {
        let path = text(scenario, "artifact");
        let detail = format!("{}: {path}", text(&scenario["case"], "id"));
        let wrote = path
            .starts_with(&folder)
            .then(|| attempt.wrote(path))
            .flatten();
        match wrote {
            None => defects.push(defect("client-file-missing", detail)),
            Some(false) => defects.push(defect("client-file-stale", detail)),
            Some(true) => {}
        }
    }
    defects
}

/// The report `prompts --run-client-tests` printed is the one it ran: it names the image
/// select-package pinned, by digest, as its product, a client runner reported at least one
/// scenario in a run with an ID, each released client the scope pins ran at least one
/// scenario at its version, as the scenario's `runner` observed it, and, in a run, it is the
/// report the command kept in the run's `client-view` folder, which test-client-view cites.
/// The suite's declared `clients` aren't evidence that a scenario ran with them. A client in
/// `unserved`, whose operations the package serves none of, needs no scenario: under `both` the
/// double serves those operations, and under `official` the client stays a gap.
fn client_tests(
    output: &Value,
    scope: &Value,
    package: &Value,
    unserved: &BTreeSet<(&str, &str)>,
    attempt: Option<&Attempt>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let ran: BTreeSet<(&str, &str)> = items(output, "scenarios")
        .iter()
        .filter_map(|scenario| scenario["runner"]["versions"].as_object())
        .flatten()
        .map(|(package, version)| (package.as_str(), version.as_str().unwrap_or_default()))
        .collect();
    for client in items(scope, "clients") {
        let pinned = (text(client, "package"), text(client, "version"));
        if !ran.contains(&pinned) && !unserved.contains(&pinned) {
            defects.push(defect(
                "client-untested",
                format!(
                    "{} {}: no scenario in the report ran with this released client of the scope",
                    pinned.0, pinned.1
                ),
            ));
        }
    }
    if !package.is_null() {
        let product = text(output, "product");
        match crate::run::pinned(package) {
            Ok(image) if image == product => {}
            Ok(image) => defects.push(defect(
                "product-mismatch",
                format!("the report tests {product}, not the pinned image {image}"),
            )),
            Err(why) => defects.push(defect("product-mismatch", why)),
        }
    }
    if let Err(why) = crate::run::reached(output) {
        defects.push(defect("client-run-missing", why));
    }
    if let Some(attempt) = attempt {
        let kept = format!("{}{}", attempt.run, crate::run::CLIENT_REPORT);
        defects.extend(same_report(attempt, &kept, output));
    }
    defects
}

/// From [`CLIENT_ERROR`], each failed case of the client test report records the error the
/// client saw in `detail`, such as its status, service error code, and message. A detail that is
/// empty or one word, such as an exception's type name, records no message and fails
/// `case-error-missing`.
fn case_errors(report: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    for scenario in items(report, "scenarios") {
        if text(scenario, "outcome") != "failed" {
            continue;
        }
        let detail = text(scenario, "detail");
        let words = detail
            .trim()
            .trim_end_matches(':')
            .split_whitespace()
            .count();
        if words > 1 {
            continue;
        }
        let recorded = if words == 0 {
            "is empty".to_owned()
        } else {
            format!("is only `{}`", error_text(detail))
        };
        defects.push(defect(
            "case-error-missing",
            format!(
                "{}: the failed case's detail {recorded}; record the error the client saw: \
                 its status, service error code, and message",
                text(scenario, "id")
            ),
        ));
    }
    defects
}

/// The error each case of the client test `report` recorded that didn't pass, by scenario ID,
/// as [`error_text`] quotes it. A case with an empty detail has no entry.
fn case_errors_of(report: Option<&Value>) -> BTreeMap<&str, String> {
    report
        .map(|report| items(report, "scenarios"))
        .unwrap_or_default()
        .iter()
        .filter(|scenario| text(scenario, "outcome") != "passed")
        .map(|scenario| (text(scenario, "id"), error_text(text(scenario, "detail"))))
        .filter(|(_, error)| !error.is_empty())
        .collect()
}

/// The names a quoted error treats as a credential's: an identifier that ends in one of them,
/// whatever its case, such as `AccountKey`, `sig`, `client_secret`, `api-key`, or `api_key`,
/// names a credential.
const CREDENTIALS: [&str; 6] = ["key", "sig", "signature", "token", "password", "secret"];

/// A case's recorded error as a finding quotes it: on one line, with each word that looks like
/// a credential replaced by `[redacted]`, and cut at [`ERROR_CHARS`] characters. A word looks
/// like a credential when it follows an authorization scheme such as `Bearer`, holds or follows
/// the value of a name [`CREDENTIALS`] lists, in the `name=value`, `name: value`,
/// `name = value`, or JSON `"name": "value"` form, or holds a run of 32 or more letters,
/// digits, and `+=_-`, as an encoded token or key does.
fn error_text(detail: &str) -> String {
    let mut words = Vec::new();
    let mut next = false;
    let mut named = false;
    for word in detail.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        let encoded = word
            .split(|c: char| !(c.is_ascii_alphanumeric() || "+=_-".contains(c)))
            .any(|run| run.len() >= 32);
        let (assigned, pending) = credential_value(&lower, named);
        let secret = next || encoded || assigned;
        words.push(if secret { "[redacted]" } else { word });
        next = pending
            || matches!(
                lower.trim_end_matches(':'),
                "bearer" | "basic" | "sharedkey" | "sharedkeylite" | "pop"
            );
        named = credential(lower.trim_matches(|c: char| c == '"' || c == '\''));
    }
    let text = words.join(" ");
    match text.char_indices().nth(ERROR_CHARS) {
        Some((cut, _)) => format!("{}...", &text[..cut]),
        None => text,
    }
}

/// Whether the lowercase `word` holds a credential's value, and whether the word after it does:
/// the word assigns a name [`CREDENTIALS`] lists with `=` or `:`, or, when the word before it
/// was such a `named` name, starts with `=` or `:`. A word that ends at the separator leaves the
/// value to the next word.
fn credential_value(word: &str, named: bool) -> (bool, bool) {
    let value = word.strip_prefix(['=', ':']).filter(|_| named).or_else(|| {
        word.match_indices(['=', ':'])
            .find(|(at, _)| {
                let name = word[..*at].trim_end_matches(['"', '\'']);
                let start = name
                    .rfind(|c: char| !(c.is_ascii_alphanumeric() || "-_".contains(c)))
                    .map_or(0, |index| index + 1);
                credential(&name[start..])
            })
            .map(|(at, _)| &word[at + 1..])
    });
    match value.map(|value| value.trim_matches(|c: char| "\"',;{}[]".contains(c))) {
        Some("") => (false, true),
        Some(_) => (true, false),
        None => (false, false),
    }
}

/// Whether `name`, in lowercase, names a credential: it ends in a name [`CREDENTIALS`] lists.
fn credential(name: &str) -> bool {
    CREDENTIALS
        .iter()
        .any(|credential| name.ends_with(credential))
}

/// A defect when the report kept at `kept`, relative to the state directory, is missing or
/// differs from `report`.
fn same_report(attempt: &Attempt, kept: &str, report: &Value) -> Option<Defect> {
    let Ok(bytes) = std::fs::read(attempt.state.join(kept)) else {
        return Some(defect("client-report-missing", kept));
    };
    let same = serde_json::from_slice::<Value>(&bytes).is_ok_and(|read| read == *report);
    (!same).then(|| {
        defect(
            "client-report-changed",
            format!("{kept} differs from the report run-client-tests returned"),
        )
    })
}

/// The `client-report-uncited` finding for a scenario that cites `path` instead of the `kept`
/// report. The report's own `run` names the acceptance run, which a client test can mistake for
/// the run's folder, so a citation built from it says so.
fn uncited(id: &str, path: &str, kept: Option<&str>, acceptance: &str) -> Defect {
    let mistaken = !acceptance.is_empty()
        && path == format!("runs/{acceptance}/{}", crate::run::CLIENT_REPORT);
    let hint = if mistaken {
        format!(
            "; {acceptance} is the report's `run`, the acceptance run's ID, \
             not the run's folder"
        )
    } else {
        String::new()
    };
    let kept = kept.map_or_else(
        || format!("runs/<run>/{}", crate::run::CLIENT_REPORT),
        str::to_owned,
    );
    defect(
        "client-report-uncited",
        format!("{id}: {path} isn't the report run-client-tests kept, {kept}{hint}"),
    )
}

/// From [`CLIENT_RUN`], test-client-view classifies the report run-client-tests kept rather
/// than running clients: each scenario cites that report, `runs/<run>/client-view/client-tests.json`
/// in the client test's own run, which still holds what run-client-tests returned, and each
/// scenario's outcome is the report's for its ID. The report's `missing` and a scenario the
/// report lacks are no run; any outcome other than passed, failed, or skipped is an error.
/// Each scenario's client is a released client the scope pins, at the version the report's
/// `runner` observed for that scenario. With `repair`, a scenario whose runner reports no client
/// the scope pins at its version fails `client-run-unpinned`, since only another client run can
/// correct it.
fn reported(
    output: &Value,
    scope: &Value,
    report: Option<&Value>,
    attempt: Option<&Attempt>,
    repair: bool,
) -> Vec<Defect> {
    let Some(report) = report else {
        return vec![defect("input-missing", "run-client-tests")];
    };
    let mut defects = Vec::new();
    let kept = attempt.map(|attempt| format!("{}{}", attempt.run, crate::run::CLIENT_REPORT));
    let acceptance = text(report, "run");
    let outcomes: BTreeMap<&str, &str> = items(report, "scenarios")
        .iter()
        .map(|scenario| (text(scenario, "id"), text(scenario, "outcome")))
        .collect();
    let runners: BTreeMap<&str, &Value> = items(report, "scenarios")
        .iter()
        .map(|scenario| (text(scenario, "id"), &scenario["runner"]["versions"]))
        .collect();
    let pins: BTreeSet<(&str, &str)> = items(scope, "clients")
        .iter()
        .map(|client| (text(client, "package"), text(client, "version")))
        .collect();
    let mut cited = false;
    for scenario in items(output, "scenarios") {
        let id = text(&scenario["case"], "id");
        let path = text(scenario, "artifact");
        let report_path = kept
            .as_deref()
            .map_or_else(|| report_file(path), |kept| path == kept);
        if report_path {
            cited = true;
        } else {
            defects.push(uncited(id, path, kept.as_deref(), acceptance));
        }
        let ran = match outcomes.get(id).copied() {
            None | Some("missing") => {
                defects.push(defect(
                    "client-scenario-unreported",
                    format!("{id}: the client tests report no run of it"),
                ));
                continue;
            }
            Some(outcome @ ("passed" | "failed" | "skipped")) => outcome,
            Some(_) => "error",
        };
        let client = &scenario["case"]["client"];
        let (name, version) = (text(client, "name"), text(client, "version"));
        let versions = runners.get(id).copied();
        let observed = versions.and_then(|versions| versions[name].as_str());
        if !pins.contains(&(name, version)) || observed != Some(version) {
            let pinned: Vec<String> = pins
                .iter()
                .map(|(package, version)| format!("{package} {version}"))
                .collect();
            let ran_pinned = versions.is_some_and(|versions| {
                pins.iter()
                    .any(|(package, version)| versions[*package].as_str() == Some(*version))
            });
            let pinned = pinned.join(", ");
            defects.push(if repair && !ran_pinned {
                defect(
                    "client-run-unpinned",
                    format!(
                        "{id}: the runner that ran it reports {}, and the scope pins {pinned}; \
                         the suite has to run a pinned client",
                        reported_packages(versions)
                    ),
                )
            } else {
                let ran = match observed {
                    Some(observed) => format!("the client tests report {name} {observed} ran it"),
                    None => format!(
                        "the runner that ran it reports {}, not {name}",
                        reported_packages(versions)
                    ),
                };
                defect(
                    "client-runner-mismatch",
                    format!("{id}: {name} {version}, but {ran}, and the scope pins {pinned}"),
                )
            });
        }
        let outcome = text(scenario, "outcome");
        if outcome != ran {
            defects.push(defect(
                "client-outcome-mismatch",
                format!("{id}: {outcome}, but the client tests report {ran}"),
            ));
        }
    }
    if let (true, Some(attempt), Some(kept)) = (cited, attempt, &kept) {
        defects.extend(same_report(attempt, kept, report));
    }
    defects
}

/// The packages and versions a scenario's `runner.versions` reports, or "no released client".
fn reported_packages(versions: Option<&Value>) -> String {
    let reported: Vec<String> = versions
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(package, version)| format!("{package} {}", version.as_str().unwrap_or("?")))
        .collect();
    if reported.is_empty() {
        "no released client".to_owned()
    } else {
        reported.join(", ")
    }
}

/// Whether `path` names a run's client test report, `runs/<run>/client-view/client-tests.json`.
fn report_file(path: &str) -> bool {
    path.strip_prefix("runs/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(run, rest)| {
            !run.is_empty() && run != ".." && run != "." && rest == crate::run::CLIENT_REPORT
        })
}

/// A scenario that passed shows the official implementation serves what it tests, so it is
/// never listed as a limitation, and it covers no item listed as one, whatever the reason.
fn passed_unlimited(output: &Value, limited: &BTreeSet<&str>, defects: &mut Vec<Defect>) {
    let passed = items(output, "scenarios")
        .iter()
        .filter(|scenario| text(scenario, "outcome") == "passed");
    for scenario in passed {
        let id = text(&scenario["case"], "id");
        if limited.contains(id) {
            defects.push(defect(
                "limitation-passed",
                format!("{id}: the scenario passed, so it isn't a limitation"),
            ));
        }
        let covers = items(scenario, "covers").iter().filter_map(Value::as_str);
        for item in covers.filter(|item| limited.contains(item)) {
            defects.push(defect(
                "limitation-covered",
                format!("{id}: passed, but covers {item}, which is listed as a limitation"),
            ));
        }
    }
}

/// Every scope operation is covered by a required scenario or is a limitation. Every scenario
/// covers only scope operations, which are the official implementation's required set, so it is
/// required, and it ran with a released client the scope pins.
fn client_scope(
    output: &Value,
    scope: &Value,
    operations: &BTreeSet<&str>,
    limited: &BTreeSet<&str>,
    defects: &mut Vec<Defect>,
) {
    let mut covered = BTreeSet::new();
    let clients: BTreeSet<(&str, &str)> = items(scope, "clients")
        .iter()
        .map(|client| (text(client, "package"), text(client, "version")))
        .collect();
    for scenario in items(output, "scenarios") {
        let id = text(&scenario["case"], "id");
        let required = scenario["required"] == true;
        for name in items(scenario, "covers").iter().filter_map(Value::as_str) {
            if !operations.contains(name) {
                defects.push(defect(
                    "operation-uncovered",
                    format!("{id}: covers {name}, which isn't a scope operation"),
                ));
            } else if required {
                covered.insert(name);
            } else {
                defects.push(defect(
                    "scenario-unrequired",
                    format!("{id}: covers the scope operation {name}, so required must be true"),
                ));
            }
        }
        let client = &scenario["case"]["client"];
        if !clients.contains(&(text(client, "name"), text(client, "version"))) {
            defects.push(defect(
                "client-unpinned",
                format!(
                    "{id}: case.client must name a released client the scope pins, with its \
                     package as name, one of: {}",
                    clients
                        .iter()
                        .map(|(name, version)| format!("{name} {version}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    }
    for name in operations
        .iter()
        .filter(|name| !covered.contains(*name) && !limited.contains(*name))
    {
        defects.push(defect(
            "operation-uncovered",
            format!("{name}: no required scenario covers it and it isn't a limitation"),
        ));
    }
}

/// return-result reports exactly what the client test established, in the service-result
/// format, and reports a missing required behavior as a gap: a required scenario that didn't
/// pass, a required limitation, or a selected operation listed as unsupported. From
/// [`crate::ROUTING`] (`routing`), it holds the case of each required scenario that didn't pass,
/// and lists each operation select-package marks unsupported in `unsupported`. The service
/// build's call step passes only the scope, so the check compares the result with the scope and
/// with itself.
fn returned(
    output: &Value,
    scope: &Value,
    package: &Value,
    controls: &Value,
    view: &Value,
    routing: bool,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !package.is_null() && output["package"] != package["package"] {
        defects.push(defect(
            "package-mismatch",
            "package differs from select-package's",
        ));
    }
    if !controls.is_null() && output["command_group"] != controls["command_group"] {
        defects.push(defect(
            "command-unreported",
            "command_group differs from expose-controls'",
        ));
    }
    if !controls.is_null() && !view.is_null() {
        returned_commands(output, controls, view, &mut defects);
    }
    if !scope.is_null() {
        let clients = |value: &Value| -> BTreeSet<(String, String)> {
            items(value, "clients")
                .iter()
                .map(|c| (text(c, "package").to_owned(), text(c, "version").to_owned()))
                .collect()
        };
        if clients(&output["versions"]) != clients(scope) {
            defects.push(defect(
                "version-mismatch",
                "versions.clients differ from the scope's released clients",
            ));
        }
    }
    let outcomes = items(output, "outcomes");
    unique(outcomes.iter().map(|o| text(o, "id")), &mut defects);
    if !view.is_null() {
        let expected: BTreeMap<&str, (bool, &str)> = items(view, "scenarios")
            .iter()
            .map(|s| {
                (
                    text(&s["case"], "id"),
                    (s["required"] == true, text(s, "outcome")),
                )
            })
            .collect();
        let reported: BTreeMap<&str, (bool, &str)> = outcomes
            .iter()
            .map(|o| (text(o, "id"), (o["required"] == true, text(o, "outcome"))))
            .collect();
        for id in expected
            .keys()
            .chain(reported.keys())
            .collect::<BTreeSet<_>>()
        {
            if expected.get(id) != reported.get(id) {
                defects.push(defect(
                    "result-mismatch",
                    format!("{id}: outcomes must report what the client test shows"),
                ));
            }
        }
    }
    returned_levels(output, outcomes, &mut defects);
    returned_matrix(output, outcomes, view, &mut defects);
    if routing {
        returned_cases(output, outcomes, view, &mut defects);
    }
    let limitations = items(view, "limitations");
    let unsupported = names(output, "unsupported", "item");
    for item in limitations.iter().map(|l| text(l, "item")) {
        if !unsupported.contains(item) {
            defects.push(defect("limitation-unreported", item));
        }
    }
    let unlisted = package_unsupported(package);
    for name in unlisted.difference(&unsupported).filter(|_| routing) {
        defects.push(defect(
            "package-unsupported",
            format!("{name}: select-package marks it unsupported, so list it in unsupported"),
        ));
    }
    if !view.is_null() {
        let failed = failed(view);
        for entry in items(output, "unsupported")
            .iter()
            .filter(|e| !cited(e, &failed))
        {
            defects.push(defect(
                "unsupported-uncited",
                format!(
                    "{}: cite the failed scenario or command, or a {LEARN} page",
                    text(entry, "item")
                ),
            ));
        }
    }
    returned_gap(output, scope, limitations, &unsupported, &mut defects);
    defects
}

/// `gap` is true when a required behavior is missing: a required scenario that didn't pass, a
/// required limitation, or an operation the scope selects that `unsupported` lists.
fn returned_gap(
    output: &Value,
    scope: &Value,
    limitations: &[Value],
    unsupported: &BTreeSet<&str>,
    defects: &mut Vec<Defect>,
) {
    if output["gap"].as_bool() == Some(true) {
        return;
    }
    let short = output["passed"].as_u64() < output["required"].as_u64();
    if short || limitations.iter().any(|l| l["required"] == true) {
        defects.push(defect(
            "gap-unflagged",
            "a required scenario didn't pass or a required item is unsupported, so gap must be true",
        ));
    }
    let operations = names(scope, "operations", "name");
    for item in unsupported.iter().filter(|item| operations.contains(*item)) {
        defects.push(defect(
            "gap-unflagged",
            format!("{item}: the scope selects it and it is unsupported, so gap must be true"),
        ));
    }
}

/// Commands the client test ran and passed ship; a command it lists as a limitation moves to
/// `omitted` with the control it called, beside the controls expose-controls left out.
fn returned_commands(output: &Value, controls: &Value, view: &Value, defects: &mut Vec<Defect>) {
    let limited = names(view, "limitations", "item");
    let pairs = |value: &Value| -> BTreeSet<(String, String)> {
        items(value, "commands")
            .iter()
            .map(|c| (text(c, "command").to_owned(), text(c, "control").to_owned()))
            .collect()
    };
    let (moved, shipped): (BTreeSet<_>, BTreeSet<_>) = pairs(controls)
        .into_iter()
        .partition(|(command, _)| limited.contains(command.as_str()));
    if pairs(output) != shipped {
        defects.push(defect(
            "command-unreported",
            "commands must be expose-controls' commands without the client test's limitations",
        ));
    }
    let mut omitted: BTreeSet<&str> = names(controls, "omitted", "control");
    omitted.extend(moved.iter().map(|(_, control)| control.as_str()));
    if names(output, "omitted", "control") != omitted {
        defects.push(defect(
            "command-unreported",
            format!("omitted must name exactly {}", joined(omitted)),
        ));
    }
}

/// The counts, levels, and open Azure validations follow from the outcomes alone.
fn returned_levels(output: &Value, outcomes: &[Value], defects: &mut Vec<Defect>) {
    let required = outcomes.iter().filter(|o| o["required"] == true);
    let passed = required.clone().filter(|o| text(o, "outcome") == "passed");
    for (key, count) in [("required", required.count()), ("passed", passed.count())] {
        if output[key].as_u64() != u64::try_from(count).ok() {
            defects.push(defect("count-mismatch", format!("{key} must be {count}")));
        }
    }
    for outcome in outcomes {
        let id = text(outcome, "id");
        let earned = if text(outcome, "outcome") == "passed" {
            "implemented"
        } else {
            "inventoried"
        };
        if text(outcome, "level") != earned || outcome["azure_validated"] != false {
            defects.push(defect(
                "level-unearned",
                format!("{id}: level must be {earned} and azure_validated false"),
            ));
        }
    }
    let open: BTreeSet<&str> = outcomes.iter().map(|o| text(o, "id")).collect();
    let listed: BTreeSet<&str> = items(output, "azure_validated_open")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if open != listed {
        defects.push(defect(
            "azure-validation-unreported",
            format!("azure_validated_open must be {}", joined(open)),
        ));
    }
}

/// `cases` holds, once each, the case of every required scenario that didn't pass, as the client
/// test ran it, so a double that takes the scenario over tests the same behavior.
fn returned_cases(output: &Value, outcomes: &[Value], view: &Value, defects: &mut Vec<Defect>) {
    let missed: BTreeSet<&str> = outcomes
        .iter()
        .filter(|o| o["required"] == true && text(o, "outcome") != "passed")
        .map(|o| text(o, "id"))
        .collect();
    let runs: BTreeMap<&str, &Value> = items(view, "scenarios")
        .iter()
        .map(|s| (text(&s["case"], "id"), s))
        .collect();
    let mut carried = BTreeSet::new();
    for case in items(output, "cases") {
        let id = text(case, "id");
        if !missed.contains(id) || !carried.insert(id) {
            defects.push(defect(
                "case-mismatch",
                format!("{id}: one case for each required scenario that didn't pass"),
            ));
        } else if runs.get(id).is_some_and(|run| run["case"] != *case) {
            defects.push(defect(
                "case-mismatch",
                format!("{id}: the case must be the one the client test ran"),
            ));
        }
    }
    for id in missed.difference(&carried) {
        defects.push(defect(
            "case-mismatch",
            format!("{id}: didn't pass, so cases must hold its case"),
        ));
    }
}

/// The matrix holds one implemented entry for each scenario that passed, with the case and the
/// run's output the client test recorded, and claims no Azure reference.
fn returned_matrix(output: &Value, outcomes: &[Value], view: &Value, defects: &mut Vec<Defect>) {
    let passed: BTreeSet<&str> = outcomes
        .iter()
        .filter(|o| text(o, "outcome") == "passed")
        .map(|o| text(o, "id"))
        .collect();
    let runs: BTreeMap<&str, &Value> = items(view, "scenarios")
        .iter()
        .map(|s| (text(&s["case"], "id"), s))
        .collect();
    let mut entered = BTreeSet::new();
    for entry in items(output, "matrix") {
        let id = text(entry, "scenario");
        let evidence = &entry["evidence"];
        if ["reference", "comparison", "released_client"]
            .iter()
            .any(|key| !evidence[*key].is_null())
            || text(entry, "level") != "implemented"
        {
            defects.push(defect(
                "level-unearned",
                format!("{id}: the matrix entry is implemented, with no Azure reference"),
            ));
        }
        if !passed.contains(id) || !entered.insert(id) || text(&evidence["case"], "id") != id {
            defects.push(defect(
                "matrix-mismatch",
                format!("{id}: one entry for each scenario that passed, under its own case"),
            ));
            continue;
        }
        if let Some(run) = runs.get(id)
            && (evidence["case"] != run["case"]
                || evidence["implementation"]["artifact"] != run["artifact"])
        {
            defects.push(defect(
                "matrix-mismatch",
                format!("{id}: case and artifact must be the client test's"),
            ));
        }
    }
    for id in passed.difference(&entered) {
        defects.push(defect(
            "matrix-mismatch",
            format!("{id}: passed but missing from matrix"),
        ));
    }
}
