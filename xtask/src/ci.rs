//! Runs every workspace check in a fixed order, as `cargo xtask ci`.
//!
//! `STEPS` is the standard CI suite. The continuous integration workflow runs
//! this task, so a new check becomes part of continuous integration by joining
//! `STEPS`.
//!
//! `cargo xtask lint` runs the steps of the `lint` group, in the same order.
//! Those steps check the code, the documentation comments, and the dependencies
//! without building the executable or running a test, so they report sooner
//! than the whole suite.
//!
//! `cargo xtask ci --groups <names>` runs the steps of the named groups, `tests`, `factory`,
//! `lint` and `portal`, in `STEPS` order, and a plain run runs every group. The workflow gives each
//! job the groups it runs, so no two jobs run the same step.
//!
//! The `factory-test` step tests the packages whose names match [`FACTORY`], and the `test` step
//! tests every other package of the workspace, so a new package's tests run without a change here.
//!
//! The tests of the isolated run check its containers and cleanup, not the
//! workspace, so they set `DOUBLE_TEST_CI_STEPS` to a comma-separated list of
//! step names for `cargo xtask ci --runtime podman`. The isolated run checks
//! the names and passes them to the acceptance container as
//! `cargo xtask ci --steps`, which runs only those steps, in `STEPS` order.
//! Plain `cargo xtask ci` ignores the variable and runs every step.
//!
//! Every step runs even when an earlier step fails, so one run reports every
//! failing check. Each step inherits the terminal, so its own diagnostics,
//! such as the name of a failing lint, appear in the output. Warnings fail
//! every Cargo command because each step runs with `CARGO_BUILD_WARNINGS=deny`.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::{Command, ExitCode};

use crate::{cargo, content, workspace_root};

/// What a step checks. `cargo xtask ci --groups` runs the steps of the groups it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    /// Builds, runs the tests outside the factory and checks generated files.
    Tests,
    /// Runs the factory's tests.
    Factory,
    /// Checks formatting, lints, documentation and dependencies, without building an
    /// executable or running a test. `cargo xtask lint` runs this group.
    Lint,
    /// Builds the portal, which needs Node.js and the portal's locked packages.
    Portal,
}

impl Group {
    const ALL: [Self; 4] = [Self::Tests, Self::Factory, Self::Lint, Self::Portal];

    const fn name(self) -> &'static str {
        match self {
            Self::Tests => "tests",
            Self::Factory => "factory",
            Self::Lint => "lint",
            Self::Portal => "portal",
        }
    }
}

/// One check, run as `cargo` with its arguments from the workspace root.
#[derive(Debug)]
struct Step {
    name: &'static str,
    args: &'static [&'static str],
    group: Group,
}

/// The packages that the `factory-test` step tests and the `test` step leaves out.
const FACTORY: &str = "factory-*";

const STEPS: [Step; 13] = [
    Step {
        name: "fmt",
        args: &["fmt", "--all", "--", "--check"],
        group: Group::Lint,
    },
    Step {
        name: "build",
        args: &["build", "--workspace", "--locked"],
        group: Group::Tests,
    },
    Step {
        name: "test",
        args: &["test", "--workspace", "--exclude", FACTORY, "--locked"],
        group: Group::Tests,
    },
    Step {
        name: "factory-test",
        args: &["test", "--package", FACTORY, "--locked"],
        group: Group::Factory,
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
        group: Group::Lint,
    },
    Step {
        name: "doc",
        args: &["doc", "--workspace", "--no-deps", "--locked"],
        group: Group::Lint,
    },
    Step {
        name: "lint-fixtures",
        args: &["xtask", "lint-fixtures"],
        group: Group::Lint,
    },
    Step {
        name: "lint-map",
        args: &["xtask", "lint-map"],
        group: Group::Lint,
    },
    Step {
        name: "content",
        args: &["xtask", "lint-content"],
        group: Group::Lint,
    },
    Step {
        name: "coverage",
        args: &["xtask", "coverage", "--check"],
        group: Group::Lint,
    },
    Step {
        name: "deny",
        args: &["xtask", "deny"],
        group: Group::Lint,
    },
    Step {
        name: "portal-assets",
        args: &["xtask", "portal-assets", "--check"],
        group: Group::Portal,
    },
    Step {
        name: "notices",
        args: &["xtask", "notices", "--check"],
        group: Group::Tests,
    },
];

/// The environment variable that names the steps an isolated run's test runs.
pub(crate) const STEPS_VARIABLE: &str = "DOUBLE_TEST_CI_STEPS";

/// The argument that passes the selected steps to the acceptance container.
pub(crate) const STEPS_ARGUMENT: &str = "--steps";

/// The argument that runs only the steps of the named groups, such as `tests,portal`.
const GROUPS_ARGUMENT: &str = "--groups";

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
        (Some(flag), Some(names), None) if flag == GROUPS_ARGUMENT => {
            let names = names.to_str().ok_or_else(|| {
                format!("{GROUPS_ARGUMENT} takes group names, and its value isn't Unicode")
            })?;
            let groups = grouped(names)?;
            let steps = STEPS.iter().filter(|step| groups.contains(&step.group));
            let mut report = io::stdout();
            writeln!(
                report,
                "Runs {} of {} steps.",
                steps.clone().count(),
                STEPS.len()
            )?;
            run_steps(steps, &mut report).map(|()| ExitCode::SUCCESS)
        }
        (Some(flag), Some(runtime), None) if flag == "--runtime" => {
            crate::run::acceptance(runtime.to_str().ok_or("expected --runtime podman")?)
        }
        _ => Err(
            "Usage: cargo xtask ci [--runtime podman | --steps <names> | --groups <names>]".into(),
        ),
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
        (None, None) => run_steps(
            STEPS.iter().filter(|step| step.group == Group::Lint),
            &mut io::stdout(),
        ),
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

/// The groups that a comma-separated list of group names selects.
///
/// # Errors
///
/// Returns an error for an empty list or a name that isn't a group.
fn grouped(requested: &str) -> Result<Vec<Group>, Box<dyn Error>> {
    requested
        .split(',')
        .map(str::trim)
        .map(|name| {
            Group::ALL
                .into_iter()
                .find(|group| group.name() == name)
                .ok_or_else(|| {
                    let known: Vec<&str> = Group::ALL.into_iter().map(Group::name).collect();
                    format!(
                        "{GROUPS_ARGUMENT} takes group names separated by commas, from {}; not '{name}'",
                        known.join(", ")
                    )
                    .into()
                })
        })
        .collect()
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

/// A step's Cargo gets this task's environment without the variables that `cargo run` set to
/// describe this package. Cargo reruns a build script that reads them when they change, so a
/// step would rebuild this task's running executable, which Windows can't replace.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling passes its own environment on to the Cargo it runs"
)]
fn command(step: &Step) -> Command {
    let mut command = Command::new(cargo());
    command
        .args(step.args)
        .env("CARGO_BUILD_WARNINGS", "deny")
        .current_dir(workspace_root());
    for (name, _) in env::vars_os() {
        if name.to_str().is_some_and(|name| {
            name.starts_with("CARGO_MANIFEST_") || name.starts_with("CARGO_PKG_")
        }) {
            command.env_remove(name);
        }
    }
    command
}

/// The arguments as a person types them in a shell, with quotes around a pattern so that the
/// shell doesn't expand it.
fn shown(args: &[&str]) -> String {
    args.iter()
        .map(|arg| {
            if arg.contains('*') {
                format!("'{arg}'")
            } else {
                (*arg).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn run_steps<'a>(
    steps: impl IntoIterator<Item = &'a Step>,
    report: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let mut failed = Vec::new();
    let mut count = 0;
    for step in steps {
        count += 1;
        writeln!(report, "==> {}: cargo {}", step.name, shown(step.args))?;
        report.flush()?;
        match command(step).status() {
            Ok(status) if status.success() => writeln!(report, "ok {}", step.name)?,
            Ok(status) => {
                writeln!(report, "FAILED {}: {status}", step.name)?;
                failed.push(step.name);
            }
            Err(error) => {
                writeln!(report, "FAILED {}: {error}", step.name)?;
                failed.push(step.name);
            }
        }
    }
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

    use super::*;
    use crate::scratch::Scratch;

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

    /// The test's own environment describes this package, as a task's does under `cargo run`.
    #[test]
    fn a_step_leaves_a_build_from_a_shell_fresh() {
        let package = Scratch::new("xtask-ci", "fresh");
        std::fs::create_dir(package.path("src")).unwrap();
        for (file, text) in [
            (
                "Cargo.toml",
                "[package]\nname = \"fixture\"\nedition = \"2024\"\n\n[workspace]\n",
            ),
            (
                "build.rs",
                "fn main() {\n    println!(\"cargo:rerun-if-env-changed=CARGO_MANIFEST_DIR\");\n    println!(\"cargo:rerun-if-env-changed=CARGO_PKG_NAME\");\n}\n",
            ),
            ("src/lib.rs", ""),
        ] {
            std::fs::write(package.path(file), text).unwrap();
        }
        let build = Step {
            name: "build",
            args: &["build", "--offline", "--verbose"],
            group: Group::Tests,
        };
        let output = |mut command: Command| {
            let output = command
                .current_dir(&package.0)
                .env("CARGO_TARGET_DIR", package.path("target"))
                .output()
                .unwrap();
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(output.status.success(), "{text}");
            text
        };
        let mut shell = Command::new(cargo());
        shell
            .args(build.args)
            .env_remove("CARGO_MANIFEST_DIR")
            .env_remove("CARGO_PKG_NAME");
        output(shell);

        let report = output(command(&build));

        assert!(report.contains("Fresh fixture"), "{report}");
    }

    /// Cargo's `--package` and `--exclude` with one pattern are opposites, so every package's
    /// tests run in exactly one of the two steps.
    #[test]
    fn the_two_test_steps_split_the_workspace_by_one_pattern() {
        let args = |name| STEPS.iter().find(|step| step.name == name).unwrap().args;

        assert_eq!(
            args("test"),
            ["test", "--workspace", "--exclude", FACTORY, "--locked"]
        );
        assert_eq!(
            args("factory-test"),
            ["test", "--package", FACTORY, "--locked"]
        );
    }

    #[test]
    fn a_printed_command_quotes_a_pattern() {
        assert_eq!(
            shown(&["test", "--package", FACTORY, "--locked"]),
            "test --package 'factory-*' --locked"
        );
    }

    #[test]
    fn every_step_runs_and_each_failed_step_is_named() {
        let steps = [
            Step {
                name: "rejected-option",
                args: &["--no-such-option"],
                group: Group::Tests,
            },
            Step {
                name: "version",
                args: &["--version"],
                group: Group::Tests,
            },
            Step {
                name: "unknown-command",
                args: &["no-such-command"],
                group: Group::Tests,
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
                    "DOUBLE_TEST_CI_STEPS takes step names separated by commas, from fmt, build, test, factory-test, clippy, doc, lint-fixtures, lint-map, content, coverage, deny, portal-assets, notices; not '{unknown}'"
                )
            );
        }
    }

    #[test]
    fn one_passing_step_is_reported_in_the_singular() {
        let steps = [Step {
            name: "version",
            args: &["--version"],
            group: Group::Tests,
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
            group: Group::Tests,
        }];
        let mut report = Vec::new();

        run_steps(&steps, &mut report).unwrap();

        let report = String::from_utf8(report).unwrap();
        assert!(report.contains("==> version: cargo --version"), "{report}");
        assert!(report.contains("ok version"), "{report}");
    }
}
