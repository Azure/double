//! Runs every workspace check in a fixed order, as `cargo xtask ci`.
//!
//! `STEPS` is the standard CI suite. The continuous integration workflow runs
//! this task, so a new check becomes part of continuous integration by joining
//! `STEPS`.
//!
//! `cargo xtask lint` runs the steps of `STEPS` marked `lint`, in the same order.
//! Those steps check the code, the documentation comments, and the dependencies
//! without building the executable or running a test, so they report sooner
//! than the whole suite.
//!
//! Every step runs even when an earlier step fails, so one run reports every
//! failing check. Each step inherits the terminal, so its own diagnostics,
//! such as the name of a failing lint, appear in the output. Warnings fail
//! every Cargo command because each step runs with `CARGO_BUILD_WARNINGS=deny`.

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::{Command, ExitCode};

use crate::{cargo, content, workspace_root};

/// One check, run as `cargo` with its arguments from the workspace root.
#[derive(Debug)]
struct Step {
    name: &'static str,
    args: &'static [&'static str],
    /// Whether `cargo xtask lint` runs the step.
    lint: bool,
}

const STEPS: [Step; 11] = [
    Step {
        name: "fmt",
        args: &["fmt", "--all", "--", "--check"],
        lint: true,
    },
    Step {
        name: "build",
        args: &["build", "--workspace", "--locked"],
        lint: false,
    },
    Step {
        name: "test",
        args: &["test", "--workspace", "--locked"],
        lint: false,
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
    },
    Step {
        name: "doc",
        args: &["doc", "--workspace", "--no-deps", "--locked"],
        lint: true,
    },
    Step {
        name: "lint-fixtures",
        args: &["xtask", "lint-fixtures"],
        lint: true,
    },
    Step {
        name: "lint-map",
        args: &["xtask", "lint-map"],
        lint: true,
    },
    Step {
        name: "content",
        args: &["xtask", "lint-content"],
        lint: true,
    },
    Step {
        name: "deny",
        args: &["xtask", "deny"],
        lint: true,
    },
    Step {
        name: "portal-assets",
        args: &["xtask", "portal-assets", "--check"],
        lint: false,
    },
    Step {
        name: "notices",
        args: &["xtask", "notices", "--check"],
        lint: false,
    },
];

/// Runs every check and prints each step's name and result.
///
/// # Errors
///
/// Returns an error that names each failed step.
pub fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    match (args.next(), args.next(), args.next()) {
        (None, None, None) => run_steps(&STEPS, &mut io::stdout()).map(|()| ExitCode::SUCCESS),
        (Some(flag), Some(runtime), None) if flag == "--runtime" => {
            crate::run::acceptance(runtime.to_str().ok_or("expected --runtime podman")?)
        }
        _ => Err("Usage: cargo xtask ci [--runtime podman]".into()),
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

fn command(step: &Step) -> Command {
    let mut command = Command::new(cargo());
    command
        .args(step.args)
        .env("CARGO_BUILD_WARNINGS", "deny")
        .current_dir(workspace_root());
    command
}

fn run_steps<'a>(
    steps: impl IntoIterator<Item = &'a Step>,
    report: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let mut failed = Vec::new();
    let mut count = 0;
    for step in steps {
        count += 1;
        writeln!(report, "==> {}: cargo {}", step.name, step.args.join(" "))?;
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
        writeln!(report, "all {count} steps passed")?;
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
            },
            Step {
                name: "version",
                args: &["--version"],
                lint: false,
            },
            Step {
                name: "unknown-command",
                args: &["no-such-command"],
                lint: false,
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
    fn passing_steps_succeed() {
        let steps = [Step {
            name: "version",
            args: &["--version"],
            lint: false,
        }];
        let mut report = Vec::new();

        run_steps(&steps, &mut report).unwrap();

        let report = String::from_utf8(report).unwrap();
        assert!(report.contains("==> version: cargo --version"), "{report}");
        assert!(report.contains("ok version"), "{report}");
    }
}
