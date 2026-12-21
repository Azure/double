//! From contract 18, every non-merge commit of the build credits each co-author it names in a
//! `Co-authored-by` line in the message's final trailer block. Git reads a trailer only from the last paragraph of a message, so a blank
//! line between two such lines hides the first from `git interpret-trailers --parse`, from
//! `git log --format=%(trailers)`, and from every host that credits co-authors.
use crate::{Defect, defect, late};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// The first contract that checks the build's commit messages.
pub(crate) const FROM: u8 = 18;

const KEY: &str = "co-authored-by";

/// A `commit-trailers-split` defect for each non-merge commit from `base` to `commit` whose
/// message names a co-author in a `Co-authored-by` line that Git doesn't parse as a trailer.
pub(crate) fn check(build: &Value, root: &Path) -> Vec<Defect> {
    let (base, commit) = (text(build, "base"), text(build, "commit"));
    if !late::commit_id(base) || !late::commit_id(commit) {
        return Vec::new();
    }
    let range = format!("{base}..{commit}");
    let Ok(listed) = late::git(root, &["rev-list", "--no-merges", &range]) else {
        return Vec::new();
    };
    let mut defects = Vec::new();
    for id in String::from_utf8_lossy(&listed).lines() {
        let Ok(message) = late::git(root, &["log", "-1", "--format=%B", id]) else {
            continue;
        };
        let message = String::from_utf8_lossy(&message).into_owned();
        let written = credits(&message);
        let Some(parsed) = parse(root, &message).map(|trailers| credits(&trailers)) else {
            continue;
        };
        let missing: Vec<_> = written.difference(&parsed).map(String::as_str).collect();
        if !missing.is_empty() {
            defects.push(defect(
                "commit-trailers-split",
                format!(
                    "{}: Git doesn't read a `Co-authored-by` trailer for {}; write every \
                     `Co-authored-by` line as one block at the end of the message, after a \
                     blank line, with no blank line inside the block",
                    id.get(..12).unwrap_or(id),
                    missing.join(", ")
                ),
            ));
        }
    }
    defects
}

fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value[key].as_str().unwrap_or_default()
}

/// The trimmed values of the `Co-authored-by` lines in `text`, with any folded continuation lines
/// joined as Git joins them. The key matches in any case, with spaces before its colon.
fn credits(text: &str) -> BTreeSet<String> {
    let mut values = BTreeSet::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        if let Some(value) = current.as_mut()
            && line.starts_with([' ', '\t'])
            && !line.trim().is_empty()
        {
            value.push(' ');
            value.push_str(line.trim());
            continue;
        }
        values.extend(current.take());
        current = line
            .split_once(':')
            .filter(|(key, _)| key.trim_end().eq_ignore_ascii_case(KEY))
            .map(|(_, value)| value.trim().to_owned());
    }
    values.extend(current);
    values.retain(|value| !value.is_empty());
    values
}

/// The trailers Git parses from `message`, or `None` when Git can't run.
fn parse(root: &Path, message: &str) -> Option<String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["interpret-trailers", "--parse"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(message.as_bytes()).ok()?;
    let output = child.wait_with_output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}
