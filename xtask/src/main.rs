//! Development tasks for the Azure Double workspace, run as `cargo xtask <task>`.

mod lint_fixtures;
mod portal_assets;
mod run;
mod workspace_lints;

use std::env;
use std::error::Error;
use std::io::{self, Write};
use std::process::ExitCode;

const USAGE: &str = "\
Usage: cargo xtask <task>

Tasks:
  lint-fixtures  Check that Clippy reports exactly the expected lints for each
                 fixture in tests/lint-fixtures
  portal-assets  Build the static portal in portal/dist
  run            Manage one worktree's hermetic run (cargo xtask run for usage)";

fn main() -> ExitCode {
    let result = match env::args().nth(1).as_deref() {
        Some("lint-fixtures") => lint_fixtures::run(),
        Some("portal-assets") => portal_assets::run(),
        Some("run") => run::command(&env::args().skip(2).collect::<Vec<_>>()),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&*error),
    }
}

fn fail(error: &dyn Error) -> ExitCode {
    // The exit code reports the failure even when standard error is closed.
    let _ = writeln!(io::stderr(), "{error}");
    ExitCode::FAILURE
}
