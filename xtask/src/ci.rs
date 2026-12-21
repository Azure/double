//! Runs every workspace check in a fixed order, as `cargo xtask ci`.
//!
//! `STEPS` is the standard CI suite. The continuous integration workflow runs
//! this task, so a new check becomes part of continuous integration by joining
//! `STEPS`.
//!
//! The `test` step spends most of its time waiting, so the steps after it,
//! which `beside_tests` marks, run one after another while it runs. A step
//! beside the tests needs nothing from them and changes no file that they
//! read. Cargo's lock on the build directory makes a step that compiles wait
//! until the tests have compiled. The tests keep the terminal. The steps beside
//! them write to files, and the task prints their output after the result of
//! `test`, in `STEPS` order. A run that doesn't include `test`, such as
//! `cargo xtask lint`, runs its steps in turn.
//!
//! `cargo xtask lint` runs the steps of `STEPS` marked `lint`, in the same order.
//! Those steps check the code, the documentation comments, and the dependencies
//! without building the executable or running a test, so they report sooner
//! than the whole suite.
//!
//! The tests of the isolated run check its containers and cleanup, not the
//! workspace, so they set `DOUBLE_TEST_CI_STEPS` to a comma-separated list of
//! step names for `cargo xtask ci --runtime podman`. The isolated run checks
//! the names and passes them to the acceptance container as
//! `cargo xtask ci --steps`, which runs only those steps, in `STEPS` order.
//! Plain `cargo xtask ci` ignores the variable and runs every step.
//!
//! Every step runs even when an earlier step fails, so one run reports every
//! failing check. Each step's own diagnostics, such as the name of a failing
//! lint, appear in the output. Warnings fail
//! every Cargo command because each step runs with `CARGO_BUILD_WARNINGS=deny`.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::thread;

use crate::{cargo, content, workspace_root};

/// One check, run as `cargo` with its arguments from the workspace root.
#[derive(Debug)]
struct Step {
    name: &'static str,
    args: &'static [&'static str],
    /// Whether `cargo xtask lint` runs the step.
    lint: bool,
    /// Whether the step runs beside the `test` step when the run has both.
    beside_tests: bool,
}

const STEPS: [Step; 12] = [
    Step {
        name: "fmt",
        args: &["fmt", "--all", "--", "--check"],
        lint: true,
        beside_tests: false,
    },
    Step {
        name: "build",
        args: &["build", "--workspace", "--locked"],
        lint: false,
        beside_tests: false,
    },
    Step {
        name: "test",
        args: &["test", "--workspace", "--locked"],
        lint: false,
        beside_tests: false,
    },
    Step {
        name: "clippy",
        args: &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
        lint: true,
        beside_tests: true,
    },
    Step {
        name: "doc",
        args: &["doc", "--workspace", "--no-deps", "--locked"],
        lint: true,
        beside_tests: true,
    },
    Step {
        name: "lint-fixtures",
        args: &["xtask", "lint-fixtures"],
        lint: true,
        beside_tests: true,
    },
    Step {
        name: "lint-map",
        args: &["xtask", "lint-map"],
        lint: true,
        beside_tests: true,
    },
    Step {
        name: "content",
        args: &["xtask", "lint-content"],
        lint: true,
        beside_tests: true,
    },
    Step {
        name: "coverage",
        args: &["xtask", "coverage", "--check"],
        lint: true,
        beside_tests: true,
    },
    Step {
        name: "deny",
        args: &["xtask", "deny"],
        lint: true,
        beside_tests: true,
    },
    Step {
        name: "portal-assets",
        args: &["xtask", "portal-assets", "--check"],
        lint: false,
        beside_tests: true,
    },
    Step {
        name: "notices",
        args: &["xtask", "notices", "--check"],
        lint: false,
        beside_tests: true,
    },
];

/// The environment variable that names the steps an isolated run's test runs.
pub(crate) const STEPS_VARIABLE: &str = "DOUBLE_TEST_CI_STEPS";

/// The argument that passes the selected steps to the acceptance container.
pub(crate) const STEPS_ARGUMENT: &str = "--steps";

/// Runs every check, or with `--steps` the named checks, and prints each step's name and result.
/// Only the isolated run passes `--steps`; `DOUBLE_TEST_CI_STEPS` doesn't change a plain run.
///
/// # Errors
///
/// Returns an error that names each failed step, or an unknown step name.
pub fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    match (args.next(), args.next(), args.next()) {
        (None, None, None) => run_steps(&STEPS, &mut io::stdout()).map(|()| ExitCode::SUCCESS),
        (Some(flag), Some(names), None) if flag == STEPS_ARGUMENT => {
            let names = names.to_str().ok_or_else(|| {
                format!("{STEPS_ARGUMENT} takes step names, and its value isn't Unicode")
            })?;
            let steps = selected(STEPS_ARGUMENT, names)?;
            let mut report = io::stdout();
            writeln!(report, "Runs {} of {} steps.", steps.len(), STEPS.len())?;
            run_steps(steps, &mut report).map(|()| ExitCode::SUCCESS)
        }
        (Some(flag), Some(runtime), None) if flag == "--runtime" => {
            crate::run::acceptance(runtime.to_str().ok_or("expected --runtime podman")?)
        }
        _ => Err("Usage: cargo xtask ci [--runtime podman | --steps <names>]".into()),
    }
}

/// Runs the lint steps and prints each step's name and result. With
/// `--staged`, runs only the content rules, on the staged files, so a
/// pre-commit hook gets their result without the other steps.
///
/// # Errors
///
/// Returns an error that names each failed step, or the usage when the task
/// gets another argument.
pub fn lint(mut args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    match (args.next(), args.next()) {
        (None, None) => run_steps(STEPS.iter().filter(|step| step.lint), &mut io::stdout()),
        (Some(flag), None) if flag == "--staged" => content::run([flag]),
        _ => Err("Usage: cargo xtask lint [--staged]".into()),
    }
}

/// The value of `DOUBLE_TEST_CI_STEPS` after checking its step names, or none when it's unset.
///
/// # Errors
///
/// Returns an error for a value that isn't Unicode, an empty list, or a name that isn't a step.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
pub(crate) fn requested() -> Result<Option<String>, Box<dyn Error>> {
    match env::var(STEPS_VARIABLE) {
        Ok(requested) => selected(STEPS_VARIABLE, &requested).map(|_| Some(requested)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err(format!("{STEPS_VARIABLE} takes step names, and its value isn't Unicode").into())
        }
    }
}

/// The steps that a comma-separated list of step names selects, in `STEPS` order. `source`
/// names where the list came from, for the error.
///
/// # Errors
///
/// Returns an error for an empty list or a name that isn't a step.
fn selected(source: &str, requested: &str) -> Result<Vec<&'static Step>, Box<dyn Error>> {
    let names: Vec<&str> = requested.split(',').map(str::trim).collect();
    let known: Vec<&str> = STEPS.iter().map(|step| step.name).collect();
    if let Some(unknown) = names.iter().find(|name| !known.contains(name)) {
        return Err(format!(
            "{source} takes step names separated by commas, from {}; not '{unknown}'",
            known.join(", ")
        )
        .into());
    }
    Ok(STEPS
        .iter()
        .filter(|step| names.contains(&step.name))
        .collect())
}

fn command(step: &Step) -> Command {
    let mut command = Command::new(cargo());
    command
        .args(step.args)
        .env("CARGO_BUILD_WARNINGS", "deny")
        .current_dir(workspace_root());
    command
}

/// The step that the steps marked `beside_tests` run beside.
const TESTS: &str = "test";

/// What a step that ran beside the tests printed, and how it ended.
struct Captured {
    output: Vec<u8>,
    result: io::Result<ExitStatus>,
}

/// Runs `steps` one after another with their output in files under `logs`, so that they can run
/// while another step owns the terminal. Each file is read back and removed.
fn run_captured(steps: &[&Step], logs: &Path) -> Vec<Captured> {
    steps
        .iter()
        .map(|step| {
            let mut output = Vec::new();
            let path = logs.join(format!("{}.log", step.name));
            let result = (|| {
                fs::create_dir_all(logs)?;
                let file = File::create(&path)?;
                // Both streams share the file and its offset, so their lines keep their order.
                let status = command(step)
                    .stdin(Stdio::null())
                    .stdout(file.try_clone()?)
                    .stderr(file)
                    .status()?;
                output = fs::read(&path)?;
                Ok(status)
            })();
            let _ = fs::remove_file(&path);
            Captured { output, result }
        })
        .collect()
}

/// Prints a step's result, and records its name when it failed.
fn record<'a>(
    report: &mut impl Write,
    name: &'a str,
    result: io::Result<ExitStatus>,
    failed: &mut Vec<&'a str>,
) -> io::Result<()> {
    match result {
        Ok(status) if status.success() => writeln!(report, "ok {name}"),
        Ok(status) => {
            failed.push(name);
            writeln!(report, "FAILED {name}: {status}")
        }
        Err(error) => {
            failed.push(name);
            writeln!(report, "FAILED {name}: {error}")
        }
    }
}

fn run_steps<'a>(
    steps: impl IntoIterator<Item = &'a Step>,
    report: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    // A test of the workspace can run `cargo xtask ci` itself while this run's steps write their
    // files, so each process has a folder of its own.
    let logs = workspace_root()
        .join("target/xtask-ci")
        .join(std::process::id().to_string());
    let result = run_steps_beside(steps, TESTS, &logs, report);
    let _ = fs::remove_dir(&logs);
    result
}

/// Runs the steps in order. When the run has the step `anchor`, the steps marked `beside_tests`
/// leave the order: they run one after another while `anchor` runs, and their output follows
/// its result, in the order of `steps`. The anchor keeps the terminal, so its output appears as
/// it is written.
fn run_steps_beside<'a>(
    steps: impl IntoIterator<Item = &'a Step>,
    anchor: &str,
    logs: &Path,
    report: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let steps: Vec<&Step> = steps.into_iter().collect();
    let anchored = steps.iter().any(|step| step.name == anchor);
    let (lane, sequence): (Vec<&Step>, Vec<&Step>) = steps
        .iter()
        .copied()
        .partition(|step| anchored && step.beside_tests);
    let mut failed = Vec::new();
    let mut count = lane.len();
    thread::scope(|scope| -> Result<(), Box<dyn Error>> {
        let mut beside = None;
        for step in sequence {
            count += 1;
            if step.name == anchor && !lane.is_empty() {
                let names: Vec<&str> = lane.iter().map(|step| step.name).collect();
                writeln!(
                    report,
                    "Runs {} beside {anchor}, and prints their output after its result.",
                    names.join(", ")
                )?;
                beside = Some(scope.spawn(|| run_captured(&lane, logs)));
            }
            writeln!(report, "==> {}: cargo {}", step.name, step.args.join(" "))?;
            report.flush()?;
            record(report, step.name, command(step).status(), &mut failed)?;
            if step.name == anchor
                && let Some(beside) = beside.take()
            {
                let captured = beside
                    .join()
                    .map_err(|_panic| format!("a step beside {anchor} panicked"))?;
                for (step, captured) in lane.iter().zip(captured) {
                    writeln!(report, "==> {}: cargo {}", step.name, step.args.join(" "))?;
                    report.write_all(&captured.output)?;
                    record(report, step.name, captured.result, &mut failed)?;
                }
            }
        }
        Ok(())
    })?;
    if failed.is_empty() {
        if count == 1 {
            writeln!(report, "the 1 step passed")?;
        } else {
            writeln!(report, "all {count} steps passed")?;
        }
        Ok(())
    } else {
        Err(format!(
            "{} of {count} steps failed: {}",
            failed.len(),
            failed.join(", ")
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use super::*;

    /// A folder for a test's logs, in the workspace's `target` folder, that the test removes.
    fn logs(name: &str) -> PathBuf {
        let logs = workspace_root().join("target/xtask-ci-tests").join(name);
        let _ = fs::remove_dir_all(&logs);
        logs
    }

    const VERSION: &[&str] = &["--version"];
    const NO_SUCH_COMMAND: &[&str] = &["no-such-command"];

    fn step(name: &'static str, args: &'static [&'static str], beside_tests: bool) -> Step {
        Step {
            name,
            args,
            lint: false,
            beside_tests,
        }
    }

    #[test]
    fn every_step_denies_warnings() {
        for step in &STEPS {
            let command = command(step);
            let warnings = command
                .get_envs()
                .find(|(key, _)| *key == "CARGO_BUILD_WARNINGS")
                .and_then(|(_, value)| value);

            assert_eq!(warnings, Some(OsStr::new("deny")), "{}", step.name);
        }
    }

    #[test]
    fn every_step_runs_and_each_failed_step_is_named() {
        let steps = [
            Step {
                name: "rejected-option",
                args: &["--no-such-option"],
                lint: false,
                beside_tests: false,
            },
            Step {
                name: "version",
                args: &["--version"],
                lint: false,
                beside_tests: false,
            },
            Step {
                name: "unknown-command",
                args: &["no-such-command"],
                lint: false,
                beside_tests: false,
            },
        ];
        let mut report = Vec::new();

        let error = run_steps(&steps, &mut report).unwrap_err().to_string();
        let report = String::from_utf8(report).unwrap();

        assert!(report.contains("ok version"), "{report}");
        assert!(report.contains("FAILED rejected-option"), "{report}");
        assert!(report.contains("FAILED unknown-command"), "{report}");
        assert!(
            error.contains("2 of 3 steps failed: rejected-option, unknown-command"),
            "{error}"
        );
    }

    #[test]
    fn the_variable_selects_named_steps_in_suite_order() {
        let names: Vec<&str> = selected(STEPS_VARIABLE, "doc, fmt")
            .unwrap()
            .iter()
            .map(|step| step.name)
            .collect();

        assert_eq!(names, ["fmt", "doc"]);
    }

    #[test]
    fn an_unknown_or_empty_step_name_is_refused() {
        for (requested, unknown) in [("fmt,docs", "docs"), ("", ""), ("fmt,", "")] {
            let error = selected(STEPS_VARIABLE, requested).unwrap_err().to_string();

            assert_eq!(
                error,
                format!(
                    "DOUBLE_TEST_CI_STEPS takes step names separated by commas, from fmt, build, test, clippy, doc, lint-fixtures, lint-map, content, coverage, deny, portal-assets, notices; not '{unknown}'"
                )
            );
        }
    }

    #[test]
    fn one_passing_step_is_reported_in_the_singular() {
        let steps = [Step {
            name: "version",
            args: &["--version"],
            lint: false,
            beside_tests: false,
        }];
        let mut report = Vec::new();

        run_steps(&steps, &mut report).unwrap();

        assert!(
            String::from_utf8(report)
                .unwrap()
                .ends_with("ok version\nthe 1 step passed\n")
        );
    }

    #[test]
    fn passing_steps_succeed() {
        let steps = [Step {
            name: "version",
            args: &["--version"],
            lint: false,
            beside_tests: false,
        }];
        let mut report = Vec::new();

        run_steps(&steps, &mut report).unwrap();

        let report = String::from_utf8(report).unwrap();
        assert!(report.contains("==> version: cargo --version"), "{report}");
        assert!(report.contains("ok version"), "{report}");
    }

    #[test]
    fn steps_beside_the_anchor_print_after_it_in_suite_order() {
        let steps = [
            step("first", VERSION, false),
            step("second", VERSION, true),
            step("third", NO_SUCH_COMMAND, true),
            step("fourth", VERSION, true),
        ];
        let logs = logs("beside");
        let mut report = Vec::new();

        let error = run_steps_beside(&steps, "first", &logs, &mut report)
            .unwrap_err()
            .to_string();
        let report = String::from_utf8(report).unwrap();

        let at = |text: &str| {
            report
                .find(text)
                .unwrap_or_else(|| panic!("{text}: {report}"))
        };
        assert!(
            report.starts_with(
                "Runs second, third, fourth beside first, and prints their output after its result.\n==> first: cargo --version\n"
            ),
            "{report}"
        );
        assert!(at("ok first") < at("==> second"), "{report}");
        assert!(at("ok second") < at("==> third"), "{report}");
        assert!(at("FAILED third") < at("==> fourth"), "{report}");
        assert!(at("ok fourth") > at("FAILED third"), "{report}");
        // The captured diagnostics of the failed step sit between its header and its result.
        let diagnostics = &report[at("==> third")..at("FAILED third")];
        assert!(diagnostics.contains("no such command"), "{report}");
        assert_eq!(error, "1 of 4 steps failed: third", "{report}");
        assert_eq!(
            fs::read_dir(&logs).unwrap().count(),
            0,
            "the logs are removed"
        );
        fs::remove_dir_all(&logs).unwrap();
    }

    #[test]
    fn steps_marked_beside_run_in_their_turn_without_the_anchor() {
        let steps = [
            step("first", VERSION, false),
            step("second", VERSION, true),
            step("third", VERSION, true),
        ];
        let logs = logs("no-anchor");
        let mut report = Vec::new();

        run_steps_beside(&steps, "missing", &logs, &mut report).unwrap();
        let report = String::from_utf8(report).unwrap();

        assert!(!report.contains("Runs "), "{report}");
        let order: Vec<usize> = [
            "==> first",
            "ok first",
            "==> second",
            "ok second",
            "==> third",
        ]
        .iter()
        .map(|text| {
            report
                .find(text)
                .unwrap_or_else(|| panic!("{text}: {report}"))
        })
        .collect();
        assert!(order.is_sorted(), "{report}");
        assert!(report.ends_with("all 3 steps passed\n"), "{report}");
        assert!(!logs.exists(), "no log folder is made");
    }

    #[test]
    fn a_step_beside_the_anchor_that_cant_keep_its_output_fails_and_the_rest_still_run() {
        let steps = [
            step("first", VERSION, false),
            step("second", VERSION, true),
            step("third", VERSION, true),
        ];
        // `Cargo.toml` is a file, so no folder can be made under it.
        let logs = workspace_root().join("Cargo.toml/logs");
        let mut report = Vec::new();

        let error = run_steps_beside(&steps, "first", &logs, &mut report)
            .unwrap_err()
            .to_string();
        let report = String::from_utf8(report).unwrap();

        assert!(report.contains("ok first"), "{report}");
        assert!(report.contains("FAILED second: "), "{report}");
        assert!(report.contains("FAILED third: "), "{report}");
        assert_eq!(error, "2 of 3 steps failed: second, third", "{report}");
    }

    #[test]
    fn the_tests_and_the_steps_before_them_run_in_turn() {
        let position = STEPS
            .iter()
            .position(|step| step.name == TESTS)
            .expect("the suite has the test step");
        assert!(STEPS[..=position].iter().all(|step| !step.beside_tests));
        assert!(STEPS[position + 1..].iter().all(|step| step.beside_tests));
    }
}
