//! Reviews the change between two commits for contribution rules. It lists changed files that
//! set rules for agents or contributors, which a maintainer approves, and names each package
//! whose code changed without a test update or a documentation update. It checks that the
//! updates are present, not that they're correct: the reviewer reads them.
mod classify;
mod git;
mod report;

use report::{Review, Revision};
use std::{
    collections::BTreeSet,
    env,
    io::{self, Write},
    process::ExitCode,
};

const USAGE: &str = "usage: contribution-review --base <revision> --head <revision>";

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((base, head)) = options(&args) else {
        return say(&mut io::stderr().lock(), USAGE, 2);
    };
    let (text, complete) = match review(base, head) {
        Ok(review) => review,
        Err(error) => return say(&mut io::stderr().lock(), &error, 1),
    };
    let code = u8::from(!complete);
    match write!(io::stdout().lock(), "{text}") {
        Ok(()) => ExitCode::from(code),
        Err(error) => say(&mut io::stderr().lock(), &error.to_string(), 1),
    }
}

/// Writes `line` and returns `code`, or 1 when the line can't be written.
fn say(out: &mut impl Write, line: &str, code: u8) -> ExitCode {
    match writeln!(out, "{line}") {
        Ok(()) => ExitCode::from(code),
        Err(_) => ExitCode::FAILURE,
    }
}

/// Reads `--base` and `--head`, each exactly once.
fn options(args: &[String]) -> Option<(&str, &str)> {
    let mut base = None;
    let mut head = None;
    for pair in args.chunks(2) {
        let [flag, value] = pair else { return None };
        let slot = match flag.as_str() {
            "--base" => &mut base,
            "--head" => &mut head,
            _ => return None,
        };
        if slot.replace(value.as_str()).is_some() {
            return None;
        }
    }
    Some((base?, head?))
}

/// Compares head with the point where it left base, so changes made on base after that point
/// aren't counted, and returns the report and whether every code change is complete.
fn review(base: &str, head: &str) -> Result<(String, bool), String> {
    let base = Revision {
        name: base.to_owned(),
        commit: git::commit(base)?,
    };
    let head = Revision {
        name: head.to_owned(),
        commit: git::commit(head)?,
    };
    let from = git::merge_base(&base.commit, &head.commit)?;
    let changes = git::changes(&from, &head.commit)?;
    let mut packages: BTreeSet<String> = classify::packages(&git::files(&head.commit)?);
    packages.extend(classify::packages(&git::files(&from)?));
    let review = Review::new(&changes, &packages);
    Ok((review.render(&base, &head, &from), review.complete()))
}
