//! Development tasks for the Azure Double workspace, run as `cargo xtask <task>`.

mod ai_scan;
mod artifact_check;
mod ci;
mod deny;
mod guide_check;
mod lint_fixtures;
mod notices;
mod package;
mod portal_assets;
mod release;
mod run;
mod workspace_lints;

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::{ExitCode, Output};

const USAGE: &str = "\
Usage: cargo xtask <task>

Tasks:
  ai-scan        Run AI-Scan on every portal page in each theme; needs Node.js,
                 the portal's npm packages, and PORTAL_BROWSER
  artifact-check Install the release in a clean Azure Linux 4 container with
                 Podman and check the CLI and each listener.
                 --dir <directory>
  ci             Run every check that continuous integration runs, in order,
                 and name each step that fails
  deny           Check dependency licenses, bans, sources, and advisories
                 against deny.toml and print the advisory database commit.
                 --manifest-path <Cargo.toml> checks another manifest
  guide-check    Run each command in docs/getting-started.md, or in the given
                 guide, on a fresh Azure Linux 4 machine with Podman, and check
                 its output against the guide
  lint-fixtures  Check that Clippy reports exactly the expected lints for each
                 fixture in tests/lint-fixtures
  notices        Write THIRD-PARTY-NOTICES.txt and portal/dist/notices.txt
                 from the portal's notices and the dependency graph.
                 --check fails when either committed file is stale
  package        Build the release installer, archive, and SHA256SUMS in
                 target/package, or in --out-dir <directory>
  portal-assets  Build the static portal in portal/dist
  run            Manage one worktree's hermetic run (cargo xtask run for usage)";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let task = args.next();
    let result = match task.as_ref().and_then(|task| task.to_str()) {
        Some("ai-scan") => ai_scan::run(),
        Some("artifact-check") => artifact_check::run(args),
        Some("ci") => ci::run(),
        Some("deny") => deny::run(args),
        Some("guide-check") => guide_check::run(args),
        Some("lint-fixtures") => lint_fixtures::run(),
        Some("notices") => notices::run(args),
        Some("package") => package::run(args),
        Some("portal-assets") => portal_assets::run(),
        Some("run") => args
            .map(OsString::into_string)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|arg| format!("argument is not UTF-8: {}", arg.display()).into())
            .and_then(|args| run::command(&args)),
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

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the xtask crate sits in the workspace root")
}

fn cargo() -> OsString {
    env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// Returns the standard output of a command that succeeded, or an error with
/// its status and standard error.
fn succeeded(output: Output, command: &str) -> Result<String, Box<dyn Error>> {
    if output.status.success() {
        Ok(String::from_utf8(output.stdout)?)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("{command} failed with {}:\n{stderr}", output.status).into())
    }
}
