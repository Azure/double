//! Lists the open pull requests in `Azure/double` that are ready for a maintainer's review.
//!
//! The command reads the signed-in GitHub login and the open pull requests through GitHub CLI,
//! and prints one compact JSON array. It only reads: it starts no agent, posts nothing, and
//! keeps no state.
mod gh;
mod select;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

const USAGE: &str = "usage: pr-dispatch";

const FIELDS: &str = "author,headRefOid,isDraft,number,statusCheckRollup";

fn main() -> ExitCode {
    if has_arguments() {
        return say(&mut io::stderr().lock(), USAGE, 2);
    }
    let (queue, warnings) = match dispatch() {
        Ok(result) => result,
        Err(error) => return say(&mut io::stderr().lock(), &error, 1),
    };
    let mut err = io::stderr().lock();
    for warning in &warnings {
        // A warning that can't be written is dropped, so the queue still reaches its reader.
        let _ = writeln!(err, "{warning}");
    }
    match writeln!(io::stdout().lock(), "{queue}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => say(&mut err, &format!("cannot write the queue: {error}"), 1),
    }
}

/// Writes `line` and returns `code`, or 1 when the line can't be written.
fn say(out: &mut impl Write, line: &str, code: u8) -> ExitCode {
    match writeln!(out, "{line}") {
        Ok(()) => ExitCode::from(code),
        Err(_) => ExitCode::FAILURE,
    }
}

/// Reads the login and the open pull requests, and returns the queue as compact JSON with the
/// warnings about candidates it may be missing.
fn dispatch() -> Result<(String, Vec<String>), String> {
    let login = gh::login()?;
    let limit = select::PULL_LIMIT.to_string();
    let repository = format!("github.com/{}", gh::REPOSITORY);
    let pulls: Vec<select::Pull> = gh::json(&[
        "pr",
        "list",
        "--repo",
        &repository,
        "--state",
        "open",
        "--limit",
        &limit,
        "--json",
        FIELDS,
    ])?;
    let selection = select::queue(&pulls, &login);
    let queue = serde_json::to_string(&selection.queue).map_err(|error| error.to_string())?;
    Ok((queue, selection.warnings))
}

/// Whether the command line has any argument after the program's name.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn has_arguments() -> bool {
    env::args_os().len() > 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn a_program_that_cant_start_is_an_error() {
        let absent = env::temp_dir()
            .join(format!("pr-dispatch-{}-absent", std::process::id()))
            .join("gh");
        assert!(!absent.exists());
        let error = gh::call(&absent, &gh::LOGIN).unwrap_err();
        assert!(error.starts_with("cannot run GitHub CLI: "), "{error}");
    }
}
