//! `prompts` checks the evidence a service-build step returns against that step's contract.
//!
//! - `prompts --workflow FILE --step ID --output FILE [--contract N] [--input NAME FILE]...`
//!   checks one step's output. It validates the output against the schema the workflow names
//!   for the step, then applies the rules a schema can't state, which compare the output with
//!   the inputs it was built from. Exit status 0 prints ``step `ID` output passed its checks``.
//!   Exit status 1 prints one `ID: CODE: DETAIL` line per defect on standard error. Exit status
//!   2 is a usage or file error.
//!
//!   `--contract` names the version of the step contract the workflow's validation asks for.
//!   The docs gate passes `--contract 5`; the other steps pass `--contract 4`. A run keeps the
//!   contract its workflow named
//!   when it started; one pinned to a workflow from before contracts were numbered passes none
//!   and is checked under contract 1. The fields and rules a later contract adds don't fail
//!   steps that ran under the prompts of their time.
//!
//!   An input named `use-case` is the run's use case as markdown text; every other input is
//!   JSON.
//! - `prompts --run-acceptance --evaluation FILE` runs the `acceptance` check on the image and
//!   suite the evaluation step recorded, prints the report, and exits with the check's status.
//! - `prompts --pull-request FILE --state DIR --run ID` checks that a pull request draft
//!   carries the runner's summary of the run under a `## Workflow run` heading.
//! - `prompts --coverage-matrix --input NAME FILE...` prints a service page's coverage matrix,
//!   generated from the `select-scope`, `discover-behavior`, `write-and-validate-scenarios`,
//!   `build-the-fake`, and `run-acceptance` outputs. A provider resolves through
//!   `docs/services/services.yaml` in the working directory; an unregistered one prints
//!   `write-service-docs: provider-unregistered: OPERATION: PROVIDER` on standard error and
//!   exits 1. Exit status 2 is a usage or file error.
//! - `prompts --service-links DIR` checks the service pages in `DIR`, normally `docs/services`
//!   at the top of a published stack: the registry `DIR/services.yaml` names no service twice,
//!   each page is a registered service's, and every relative link resolves. Exit status 1
//!   prints one `service-links: CODE: DETAIL` line per defect.
//! - `prompts --service-catalog DIR [--input NAME FILE]...` updates the current service's
//!   accepted coverage record and regenerates the index and README progress. Without inputs,
//!   it refreshes only the summaries. `DIR` is the repository's `docs/services`.
//! - `prompts --check-service-catalog DIR` checks the same artifacts without writing them.
mod catalog;
mod coverage;
#[path = "../../../runner/src/run/digest.rs"]
mod digest;
mod docs;
mod external;
mod inventory;
mod late;
mod markdown;
mod proof;
mod record;
mod registry;
mod run;
mod scenarios;
mod schema;
mod scope;
mod sources;
mod usecase;
mod workflow;

use registry::Registry;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str =
    "usage: prompts --workflow FILE --step ID --output FILE [--contract N] [--input NAME FILE]...
       prompts --run-acceptance --evaluation FILE
       prompts --pull-request FILE --state DIR --run ID
       prompts --coverage-matrix --input NAME FILE...
       prompts --service-links DIR
       prompts --service-catalog DIR [--input NAME FILE]...
       prompts --check-service-catalog DIR";

/// One defect in a step's output: a stable code and what it concerns.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Defect {
    pub(crate) code: &'static str,
    pub(crate) detail: String,
}

/// A defect with `code` about `detail`.
pub(crate) fn defect(code: &'static str, detail: impl Into<String>) -> Defect {
    Defect {
        code,
        detail: detail.into(),
    }
}

/// The newest step contract this check knows.
const CURRENT: u8 = 5;

/// What the command line asks for.
enum Mode {
    Step {
        workflow: PathBuf,
        step: String,
        output: PathBuf,
        contract: u8,
        inputs: Vec<(String, PathBuf)>,
    },
    Acceptance {
        evaluation: PathBuf,
    },
    PullRequest {
        draft: PathBuf,
        state: String,
        run: String,
    },
    Matrix {
        inputs: Vec<(String, PathBuf)>,
    },
    ServiceLinks {
        dir: PathBuf,
    },
    Catalog {
        dir: PathBuf,
        inputs: Vec<(String, PathBuf)>,
        check: bool,
    },
}

fn arguments() -> Result<Mode, String> {
    let mut args = env::args().skip(1);
    let mut flags = std::collections::BTreeMap::new();
    let mut inputs = Vec::new();
    let mut acceptance = false;
    let mut matrix = false;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--run-acceptance" => acceptance = true,
            "--coverage-matrix" => matrix = true,
            "--input" => {
                let name = args.next().ok_or("`--input` needs a name and a file")?;
                let path = args.next().ok_or("`--input` needs a name and a file")?;
                inputs.push((name, PathBuf::from(path)));
            }
            "--workflow"
            | "--step"
            | "--output"
            | "--contract"
            | "--evaluation"
            | "--pull-request"
            | "--state"
            | "--run"
            | "--service-links"
            | "--service-catalog"
            | "--check-service-catalog" => {
                let value = args.next().ok_or(format!("`{flag}` needs a value"))?;
                if flags.insert(flag.clone(), value).is_some() {
                    return Err(format!("`{flag}` is given twice"));
                }
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    let pull_request = flags.contains_key("--pull-request");
    let links = flags.contains_key("--service-links");
    let catalog = flags.contains_key("--service-catalog");
    let check_catalog = flags.contains_key("--check-service-catalog");
    let contract = if acceptance || pull_request || links || catalog || check_catalog {
        None
    } else {
        flags.remove("--contract")
    };
    let contract = match contract {
        None => 1,
        Some(given) => given
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=CURRENT).contains(n))
            .ok_or(format!(
                "`--contract` is a contract from 1 to {CURRENT}, not `{given}`"
            ))?,
    };
    let mut take = |flag: &str| flags.remove(flag).ok_or(format!("`{flag}` is required"));
    let mode = if catalog || check_catalog {
        Mode::Catalog {
            dir: take(if check_catalog {
                "--check-service-catalog"
            } else {
                "--service-catalog"
            })?
            .into(),
            inputs,
            check: check_catalog,
        }
    } else if matrix {
        Mode::Matrix { inputs }
    } else if links {
        Mode::ServiceLinks {
            dir: take("--service-links")?.into(),
        }
    } else if acceptance {
        Mode::Acceptance {
            evaluation: take("--evaluation")?.into(),
        }
    } else if pull_request {
        Mode::PullRequest {
            draft: take("--pull-request")?.into(),
            state: take("--state")?,
            run: take("--run")?,
        }
    } else {
        Mode::Step {
            workflow: take("--workflow")?.into(),
            step: take("--step")?,
            output: take("--output")?.into(),
            contract,
            inputs,
        }
    };
    match flags.keys().next() {
        Some(flag) => Err(format!("`{flag}` doesn't apply here")),
        None => Ok(mode),
    }
}

/// Reads a file as one JSON value: an unreadable file is an error, unparsable text a defect.
pub(crate) fn read_json(path: &Path) -> Result<Result<Value, String>, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(serde_json::from_slice(&bytes).map_err(|error| error.to_string()))
}

/// Checks one step's output under `contract`; the defects, or an error that stops the check.
fn check_step(
    workflow: &Path,
    step: &str,
    output: &Path,
    contract: u8,
    inputs: &[(String, PathBuf)],
) -> Result<Vec<Defect>, String> {
    let schema = workflow::output_schema(workflow, step)?;
    let mut defects = Vec::new();
    let retained = output;
    let output = match read_json(output)? {
        Ok(value) => value,
        Err(error) => return Ok(vec![defect("output-not-json", error)]),
    };
    let mut read = Vec::new();
    for (name, path) in inputs {
        if name == "use-case" {
            let text = fs::read_to_string(path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            read.push((name.clone(), Value::String(text)));
            continue;
        }
        match read_json(path)? {
            Ok(value) => read.push((name.clone(), value)),
            Err(error) => defects.push(defect("input-not-json", format!("{name}: {error}"))),
        }
    }
    defects.extend(schema::validate(&schema, &output, contract)?);
    let current = contract >= 2;
    let input = |name: &str| {
        read.iter()
            .find(|(given, _)| given == name)
            .map(|(_, value)| value)
    };
    match step {
        "select-scope" => {
            defects.extend(scope::select(&output, &Registry::load(workflow)?));
            let use_case = input("use-case").and_then(Value::as_str);
            defects.extend(usecase::account(&output, use_case, contract >= 3));
        }
        "discover-behavior" => {
            let conditions = workflow::ambient_conditions(workflow)?;
            let registry = Registry::load(workflow)?;
            let scope = input("select-scope");
            defects.extend(scope::discover(&output, scope, &conditions, &registry));
        }
        "write-and-validate-scenarios" => {
            defects.extend(scenarios::check(
                &output,
                input("references"),
                input("discover-behavior"),
            ));
            if let Some(scope) = input("select-scope") {
                if current {
                    defects.extend(coverage::check(&output, scope, input("discover-behavior")));
                }
                defects.extend(usecase::cover(&output, scope));
            }
        }
        "build-the-fake" => defects.extend(late::build(
            &output,
            input("write-and-validate-scenarios"),
            current,
        )),
        "check-and-repair" => {
            defects.extend(late::evaluate(
                &output,
                input("write-and-validate-scenarios"),
            ));
        }
        "run-acceptance" => defects.extend(accepted(&output, retained, &input)),
        "write-service-docs" => {
            let registry = Registry::load(workflow)?;
            defects.extend(docs::check(&registry, &output, workflow, input));
            if contract >= 5
                && let [
                    Some(scope),
                    Some(discovery),
                    Some(scenarios),
                    Some(build),
                    Some(acceptance),
                ] = docs::INPUTS.map(input)
            {
                defects.extend(catalog::check(
                    &workflow::root(workflow),
                    &registry,
                    &output,
                    [scope, discovery, scenarios, build, acceptance],
                ));
            }
        }
        "publish-results" => defects.extend(late::publish(
            &output,
            input("write-and-validate-scenarios"),
            input("run-acceptance"),
        )),
        _ => {}
    }
    Ok(defects)
}

/// Checks the run-acceptance output: its claims against the evaluation and the scenarios, then
/// each implemented claim's proof. Every contract proves implemented claims. A pinned run passes
/// no inputs here, so the check reads what the run accepted from its record, and fails without
/// it.
fn accepted<'v>(
    output: &Value,
    retained: &Path,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let needed = [
        "check-and-repair",
        "write-and-validate-scenarios",
        "build-the-fake",
    ];
    let given: Vec<&str> = needed.into_iter().filter(|n| input(n).is_none()).collect();
    let recorded = record::accepted(retained, &given);
    let find = |name: &str| {
        input(name).or_else(|| {
            recorded
                .iter()
                .find(|(step, _)| step == name)
                .map(|(_, value)| value)
        })
    };
    let absent: Vec<&str> = needed.into_iter().filter(|n| find(n).is_none()).collect();
    if !absent.is_empty() {
        defects.push(defect(
            "proof-inputs-missing",
            format!(
                "{}: pass each with `--input`, or validate the output where its run's \
                 record retains it",
                absent.join(", ")
            ),
        ));
    }
    let found = late::accept(
        output,
        find("check-and-repair"),
        find("write-and-validate-scenarios"),
    );
    if found.is_empty() && absent.is_empty() {
        defects.extend(proof::check(output, find("build-the-fake")));
    }
    defects.extend(found);
    defects
}

/// Prints the coverage matrix generated from the five inputs [`docs::INPUTS`] names.
fn coverage_matrix(inputs: &[(String, PathBuf)]) -> Result<ExitCode, String> {
    let read = documentation_inputs(inputs)?;
    let registry = Registry::read(Path::new(registry::PATH))?;
    let (table, unregistered) = docs::matrix(&registry, read.each_ref());
    if !unregistered.is_empty() {
        return Ok(report("write-service-docs", unregistered, ""));
    }
    io::stdout()
        .lock()
        .write_all(table.as_bytes())
        .map_err(|error| format!("cannot write the matrix: {error}"))?;
    Ok(ExitCode::SUCCESS)
}

fn documentation_inputs(inputs: &[(String, PathBuf)]) -> Result<[Value; 5], String> {
    let mut read = Vec::new();
    for name in docs::INPUTS {
        let (_, path) = inputs
            .iter()
            .find(|(given, _)| given == name)
            .ok_or(format!("needs `--input {name} FILE`"))?;
        read.push(read_json(path)?.map_err(|error| format!("{name}: {error}"))?);
    }
    read.try_into()
        .map_err(|_values: Vec<Value>| "needs five inputs".to_owned())
}

fn service_catalog(
    dir: &Path,
    inputs: &[(String, PathBuf)],
    check: bool,
) -> Result<ExitCode, String> {
    if check && !inputs.is_empty() {
        return Err("`--check-service-catalog` takes no inputs".to_owned());
    }
    let replacement = if inputs.is_empty() {
        None
    } else {
        let read = documentation_inputs(inputs)?;
        let registry = Registry::read(&dir.join("services.yaml"))?;
        match catalog::entry(&registry, read.each_ref()) {
            Ok(entry) => Some(entry),
            Err(defects) => return Ok(report("service-catalog", defects, "")),
        }
    };
    let defects = catalog::run(dir, replacement.as_ref(), check)?;
    Ok(report(
        "service-catalog",
        defects,
        "service catalog and summaries are current",
    ))
}

/// Prints each distinct defect as `step: code: detail`, or `passed`, and returns the exit status.
fn report(step: &str, defects: Vec<Defect>, passed: &str) -> ExitCode {
    if defects.is_empty() {
        let _ = writeln!(io::stdout().lock(), "{passed}");
        return ExitCode::SUCCESS;
    }
    let mut stderr = io::stderr().lock();
    for found in defects.into_iter().collect::<BTreeSet<_>>() {
        let _ = writeln!(stderr, "{step}: {}: {}", found.code, found.detail);
    }
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let result = arguments().and_then(|mode| match mode {
        Mode::Step {
            workflow,
            step,
            output,
            contract,
            inputs,
        } => check_step(&workflow, &step, &output, contract, &inputs).map(|defects| {
            report(
                &step,
                defects,
                &format!("step `{step}` output passed its checks"),
            )
        }),
        Mode::Acceptance { evaluation } => run::acceptance(&evaluation),
        Mode::Matrix { inputs } => coverage_matrix(&inputs),
        Mode::Catalog { dir, inputs, check } => service_catalog(&dir, &inputs, check),
        Mode::ServiceLinks { dir } => docs::service_links(&dir).map(|defects| {
            let passed = format!("every link in {} resolves", dir.display());
            report("service-links", defects, &passed)
        }),
        Mode::PullRequest { draft, state, run } => {
            run::pull_request(&draft, &state, &run).map(|defects| {
                let passed = format!("the pull request draft carries run `{run}`'s summary");
                report("publish-results", defects, &passed)
            })
        }
    });
    result.unwrap_or_else(|error| {
        let _ = writeln!(io::stderr().lock(), "prompts: {error}\n{USAGE}");
        ExitCode::from(2)
    })
}
