//! Lists the open pull requests in `Azure/double` that are ready for a maintainer's review.
//!
//! The command reads the signed-in GitHub login and the open pull requests through GitHub CLI,
//! and prints one compact JSON array. It only reads: it starts no agent, posts nothing, and
//! keeps no state.
//!
//! `pr-dispatch --waiting` prints the pull requests that wait for a person, and
//! `pr-dispatch --triage-report WAITING SORTED CONFIRMED` renders the review-triage report from
//! three files without calling GitHub.
mod gh;
#[path = "../../prompts/src/maintainer.rs"]
#[expect(
    dead_code,
    reason = "the step contract is for the tools that check a review"
)]
mod maintainer;
mod report;
mod select;
mod waiting;

use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const USAGE: &str = "usage: pr-dispatch [--waiting | --triage-report WAITING SORTED CONFIRMED]";

const FIELDS: &str = "author,headRefOid,isDraft,number,statusCheckRollup";

fn main() -> ExitCode {
    let arguments = arguments();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        [] => dispatch(),
        ["--waiting"] => waiting().map(|list| (list, Vec::new())),
        ["--triage-report", waiting, sorted, confirmed] => {
            report(waiting, sorted, confirmed).map(|report| (report, Vec::new()))
        }
        _ => return say(&mut io::stderr().lock(), USAGE, 2),
    };
    let (queue, warnings) = match result {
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

/// The pull requests that wait for a person, as compact JSON.
fn waiting() -> Result<String, String> {
    let limit = select::PULL_LIMIT.to_string();
    let repository = format!("github.com/{}", gh::REPOSITORY);
    let pulls: Vec<waiting::Pull> = gh::json(&[
        "pr",
        "list",
        "--repo",
        &repository,
        "--state",
        "open",
        "--limit",
        &limit,
        "--json",
        waiting::FIELDS,
    ])?;
    // A full page can hide a pull request that waits, so the list is refused, not shortened.
    if pulls.len() >= select::PULL_LIMIT {
        return Err(format!(
            "{limit} or more pull requests are open, so the list may be incomplete."
        ));
    }
    let list = waiting::select(gh::REPOSITORY, pulls, can_write, maintainers)?;
    serde_json::to_string(&list).map_err(|error| error.to_string())
}

/// The logins with write access to the repository.
fn maintainers() -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Collaborator {
        login: String,
    }
    let path = format!(
        "repos/{}/collaborators?permission=push&per_page=100",
        gh::REPOSITORY
    );
    let found: Vec<Collaborator> = gh::json(&["api", &path, "--hostname", "github.com"])?;
    if found.len() >= 100 {
        return Err(
            "100 or more collaborators can push, so the list may be incomplete.".to_owned(),
        );
    }
    Ok(found.into_iter().map(|one| one.login).collect())
}

/// Whether `login` has write access to the repository.
fn can_write(login: &str) -> Result<bool, String> {
    let path = format!("repos/{}/collaborators/{login}/permission", gh::REPOSITORY);
    let access: serde_json::Value = gh::json(&["api", &path, "--hostname", "github.com"])?;
    // GitHub reports the `maintain` role as `write` here.
    Ok(matches!(
        access["permission"].as_str(),
        Some("admin" | "maintain" | "write")
    ))
}

/// The review-triage report, as compact JSON.
fn report(waiting: &str, sorted: &str, confirmed: &str) -> Result<String, String> {
    let read = |path: &str| -> Result<serde_json::Value, String> {
        let bytes =
            fs::read(Path::new(path)).map_err(|error| format!("cannot read {path}: {error}"))?;
        serde_json::from_slice(&bytes).map_err(|error| format!("{path} isn't JSON: {error}"))
    };
    report::render(&read(waiting)?, &read(sorted)?, &read(confirmed)?)
        .map(|report| report.to_string())
}

/// The arguments after the program's name. One that isn't UTF-8 matches no command.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn arguments() -> Vec<String> {
    env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect()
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
