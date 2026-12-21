//! Reviews the change between two commits for contribution rules. It lists changed files that
//! set rules for agents or contributors, which a maintainer approves, and names each package
//! whose code changed without a test update or a documentation update. It checks that the
//! updates are present, not that they're correct: the reviewer reads them.
//!
//! With `--since <previously reviewed head>`, it reports a re-review. The earlier branch change,
//! from its merge base with base to the earlier head, is applied to head's merge base with base.
//! A file is in the fix when head differs from that result at the path, or applying the change
//! conflicts there, and a conflicted path doesn't count as a test or
//! documentation update. Changes that came from base through a rebase or a merge are in head's merge
//! base, so they never count, and the position of each changed line does. Test and documentation
//! completeness is judged on the fix's files alone. Rule files are the exception: they list
//! every rule file the branch changes from its merge base, because a maintainer approves the whole
//! pull request in every round.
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

const USAGE: &str =
    "usage: contribution-review --base <revision> --head <revision> [--since <revision>]";

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((base, head, since)) = options(&args) else {
        return say(&mut io::stderr().lock(), USAGE, 2);
    };
    let (text, complete) = match review(base, head, since) {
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

/// Reads `--base` and `--head`, each exactly once, and `--since` at most once.
fn options(args: &[String]) -> Option<(&str, &str, Option<&str>)> {
    let mut base = None;
    let mut head = None;
    let mut since = None;
    for pair in args.chunks(2) {
        let [flag, value] = pair else { return None };
        let slot = match flag.as_str() {
            "--base" => &mut base,
            "--head" => &mut head,
            "--since" => &mut since,
            _ => return None,
        };
        if slot.replace(value.as_str()).is_some() {
            return None;
        }
    }
    Some((base?, head?, since))
}

/// Compares head with the point where it left base, so changes made on base after that point
/// aren't counted, and returns the report and whether every code change is complete.
///
/// With `since`, the earlier reviewed head, it reports only the fix: the files whose change by
/// the branch differs between `since` and head, each measured from its own merge base with base.
fn review(base: &str, head: &str, since: Option<&str>) -> Result<(String, bool), String> {
    let base = Revision {
        name: base.to_owned(),
        commit: git::commit(base)?,
    };
    let head = Revision {
        name: head.to_owned(),
        commit: git::commit(head)?,
    };
    let since = since
        .map(|name| {
            Ok::<_, String>(Revision {
                name: name.to_owned(),
                commit: git::commit(name)?,
            })
        })
        .transpose()?;
    let from = git::merge_base(&base.commit, &head.commit)?;
    let mut packages: BTreeSet<String> = classify::packages(&git::files(&head.commit)?);
    packages.extend(classify::packages(&git::files(&from)?));
    let changes = git::changes(&from, &head.commit)?;
    let review = match &since {
        None => Review::new(&changes, &packages),
        Some(since) => {
            let old_from = git::merge_base(&base.commit, &since.commit)?;
            packages.extend(classify::packages(&git::files(&since.commit)?));
            packages.extend(classify::packages(&git::files(&old_from)?));
            let fix = git::fix_changes(&old_from, &since.commit, &from, &head.commit)?;
            Review::new(&fix, &packages).with_rules_of(&changes)
        }
    };
    Ok((
        review.render(&base, &head, &from, since.as_ref()),
        review.complete(),
    ))
}
