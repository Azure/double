//! `runner report`: one row for each run in a state directory, with how far it has come, what
//! it has spent, and a rough estimate of what is left. It only reads, never reads a path out of
//! a record, and prints no path.
//!
//! A run is a folder `runs/<id>` with a `record` folder in it, the one `runner status` opens.
//! Its dispatches are the numbered folders `runs/<id>/dispatch/<step>/<attempt>`, where a step
//! of a called workflow is `<call>/<step>`. Nothing else in the run's folder counts, so a copy of
//! the run's state kept beside the real tree, such as `state-before-restore-<time>/dispatch`, is
//! never counted twice.
use crate::{
    run::{
        clock,
        machine::{Progress, Run, check_id},
        record::{Change, Status},
    },
    validate::identifier,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// The AI credits that a dispatch's `usage.json` reports, in billionths of a credit, as
/// `totalNanoAiu`.
const NANO: u128 = 1_000_000_000;

/// How the estimate is made, printed under the table and in the JSON.
const ESTIMATE_RULE: &str = "Estimate: the steps that have not passed, times the run's mean \
AI credits and mean time per passed step. The means divide everything spent so far, retries \
and the step in progress included, and the time from the run's start to its last recorded \
activity, by the steps that have passed. A run with no passed step has no estimate.";

/// What the dispatches under a run's `dispatch` folder add up to.
#[derive(Debug, Default)]
struct Dispatches {
    attempts: usize,
    nano: u128,
    times: Vec<u64>,
}

#[derive(Debug)]
struct Row {
    service: String,
    run: String,
    status: &'static str,
    workflow: Option<String>,
    progress: Option<Progress>,
    nano: u128,
    attempts: usize,
    started: Option<u64>,
    elapsed: Option<u64>,
    notes: Vec<String>,
}

/// The estimate for a run still going.
#[derive(Debug, Clone, Copy)]
struct Estimate {
    nano: u128,
    seconds: u64,
}

/// The report for the runs under `state`, as Markdown, or as JSON when `json` is set.
pub(crate) fn report(state: &Path, json: bool) -> Result<String, String> {
    let runs = state.join("runs");
    let entries = fs::read_dir(&runs)
        .map_err(|_error| "the state directory has no readable `runs` folder".to_owned())?;
    let mut names = Vec::new();
    let mut skipped = 0_usize;
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot read the runs folder: {error}"))?;
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let name = entry.file_name().into_string().ok();
        match name {
            Some(name) if is_dir && check_id(&name).is_ok() && is_run(&runs, &name) => {
                names.push(name);
            }
            _ if is_dir => skipped += 1,
            _ => {}
        }
    }
    names.sort();
    let rows: Vec<Row> = names.iter().map(|name| row(state, name)).collect();
    Ok(if json {
        as_json(&rows, skipped)
    } else {
        as_markdown(&rows, skipped)
    })
}

/// Whether the folder of run `name` holds a `record` folder.
fn is_run(runs: &Path, name: &str) -> bool {
    fs::symlink_metadata(runs.join(name).join("record")).is_ok_and(|meta| meta.is_dir())
}

fn row(state: &Path, name: &str) -> Row {
    let dir = state.join("runs").join(name);
    let found = dispatches(&dir);
    let logged = ledger(&dir);
    let mut times = found.times.clone();
    let mut notes = Vec::new();
    let (status, workflow, progress) = match Run::read(state, name) {
        Ok(run) => {
            let mut kinds = BTreeSet::new();
            for invocation in &run.record.invocations {
                times.extend(invocation.at.as_deref().and_then(clock::instant));
                if let Some(other @ Change::Other(_)) = &invocation.changed {
                    kinds.insert(other.kind());
                }
            }
            if !kinds.is_empty() {
                let kinds: Vec<String> = kinds.into_iter().collect();
                notes.push(format!("skipped record kinds: {}", kinds.join(", ")));
            }
            let status = match run.record.status {
                Status::Running => "running",
                Status::Blocked => "blocked",
                Status::Complete => "complete",
                Status::Abandoned => "abandoned",
            };
            let progress = run.progress();
            if progress.lost {
                notes.push("the step the record names is not in the workflow".to_owned());
            }
            if progress.workflow.is_none() {
                notes.push("the workflow name is not valid".to_owned());
            }
            (status, progress.workflow.clone(), Some(progress))
        }
        Err(error) => {
            // The error quotes the input it rejected, which can hold a path, so only a fixed
            // message about the kind of failure is kept.
            let why = if error.starts_with("the run record is not valid") {
                "the record is not valid"
            } else if error.starts_with("invalid workflow") {
                "the workflow is not valid"
            } else {
                "the record cannot be read"
            };
            notes.push(why.to_owned());
            ("unreadable", None, None)
        }
    };
    let all: Vec<u64> = logged.iter().chain(&times).copied().collect();
    let started = all.iter().min().copied();
    let elapsed = started
        .zip(all.iter().max())
        .map(|(from, to)| to.saturating_sub(from));
    Row {
        service: service(name),
        run: name.to_owned(),
        status,
        workflow,
        progress,
        nano: found.nano,
        attempts: found.attempts,
        started,
        elapsed,
        notes,
    }
}

/// The service a run builds: its name without the number after it, and without the `docs`
/// workflow's suffix, so `key-vault-secrets-1-docs-2` is `key-vault-secrets`.
fn service(run: &str) -> String {
    let numbered = |text: &str| -> Option<String> {
        let (head, tail) = text.rsplit_once('-')?;
        (!tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit())).then(|| head.to_owned())
    };
    let mut name = numbered(run).unwrap_or_else(|| run.to_owned());
    if let Some(head) = name.strip_suffix("-docs") {
        name = numbered(head).unwrap_or_else(|| head.to_owned());
    }
    name
}

/// The attempts under `<run>/dispatch/<step>/<attempt>`, the credits their `usage.json` files
/// report, and when each started. A step of a called workflow is at `<call>/<step>`, with one
/// more folder for each further call. A `usage.json` that is missing, unreadable, or a link gives
/// no credits and no start.
fn dispatches(run: &Path) -> Dispatches {
    let mut found = Dispatches::default();
    for (name, step) in folders_named(&run.join("dispatch")) {
        if identifier(&name) {
            add_attempts(&step, &mut found);
        }
    }
    found
}

/// Adds the attempts of the step at `step`, and of the steps it calls, to `found`.
fn add_attempts(step: &Path, found: &mut Dispatches) {
    for (name, folder) in folders_named(step) {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) {
            // A step ID is lowercase ASCII letters, digits, and hyphens, starting with a
            // letter, so it is never mistaken for an attempt.
            if identifier(&name) {
                add_attempts(&folder, found);
            }
            continue;
        }
        found.attempts += 1;
        let usage = regular_file(&folder.join("usage.json"))
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        if let Some(usage) = usage {
            found.nano += nano(usage.get("totalNanoAiu"));
            found.times.extend(
                usage
                    .get("sessionStartTime")
                    .and_then(Value::as_str)
                    .and_then(clock::instant),
            );
        }
    }
}

/// A usage number in billionths of a credit; anything that isn't a non-negative number is 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the float is finite, not negative, and rounded before it becomes an integer"
)]
fn nano(value: Option<&Value>) -> u128 {
    let Some(value) = value else { return 0 };
    if let Some(whole) = value.as_u64() {
        return u128::from(whole);
    }
    value
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0 && *n < 1e30)
        .map_or(0, |n| n.round() as u128)
}

/// The text of the file at `path`, or `None` when it is missing, unreadable, or a link.
fn regular_file(path: &Path) -> Option<String> {
    fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file())
        .then(|| fs::read_to_string(path).ok())
        .flatten()
}

/// The `at` of each line of the run's guard ledger that has one. A linked ledger has none.
fn ledger(run: &Path) -> Vec<u64> {
    let Some(text) = regular_file(&run.join("guard-ledger.jsonl")) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .filter_map(|line| clock::instant(line.get("at")?.as_str()?))
        .collect()
}

/// The name and path of each folder directly inside `dir`, in name order. A link counts as no
/// folder, whether it is `dir` itself or an entry in it.
fn folders_named(dir: &Path) -> Vec<(String, PathBuf)> {
    if !fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir()) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .collect();
    found.sort();
    found
}

impl Row {
    /// What is left, from the means over the steps that have passed. `None` when the run is
    /// over, unreadable, or has no passed step to take a mean over.
    fn estimate(&self) -> Option<Estimate> {
        let progress = self.progress.as_ref()?;
        let passed = u128::try_from(progress.passed).ok().filter(|n| *n > 0)?;
        let left = u128::try_from(progress.total.checked_sub(progress.passed)?).ok()?;
        progress.current.as_ref()?;
        let seconds = u128::from(self.elapsed?) * left / passed;
        Some(Estimate {
            nano: self.nano * left / passed,
            seconds: u64::try_from(seconds).ok()?,
        })
    }

    /// The run is over, so nothing is left to estimate.
    fn over(&self) -> bool {
        self.progress
            .as_ref()
            .is_some_and(|progress| progress.current.is_none() && !progress.lost)
    }

    /// `[###>...] 3/7`: the passed steps, the step in progress, and the steps still to come.
    fn bar(&self) -> String {
        let Some(progress) = &self.progress else {
            return "-".to_owned();
        };
        let (total, passed) = (progress.total, progress.passed.min(progress.total));
        let current = usize::from(progress.current.is_some() && passed < total);
        format!(
            "[{}{}{}] {passed}/{total}",
            "#".repeat(passed),
            ">".repeat(current),
            ".".repeat(total - passed - current)
        )
    }

    fn estimate_text(&self) -> String {
        if self.over() {
            return "none left".to_owned();
        }
        self.estimate().map_or_else(
            || "-".to_owned(),
            |estimate| {
                format!(
                    "~{} credits, ~{}",
                    credits(estimate.nano),
                    duration(estimate.seconds)
                )
            },
        )
    }
}

/// Credits to two decimals, rounded half up, from billionths of a credit.
fn credits(nano: u128) -> String {
    let hundredths = (nano + NANO / 200) / (NANO / 100);
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

/// Credits as a number for the JSON, without the table's rounding.
#[expect(
    clippy::cast_precision_loss,
    reason = "a report of credits needs no more digits than an f64 keeps"
)]
fn credits_number(nano: u128) -> f64 {
    nano as f64 / NANO as f64
}

/// A time as its two largest units: `2d 4h`, `5h 10m`, or `42m`.
fn duration(seconds: u64) -> String {
    let (days, hours, minutes) = (
        seconds / 86_400,
        seconds % 86_400 / 3_600,
        seconds % 3_600 / 60,
    );
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    }
}

fn as_markdown(rows: &[Row], skipped: usize) -> String {
    let with_notes = rows.iter().any(|row| !row.notes.is_empty());
    let mut head = vec![
        "Service",
        "Run",
        "Status",
        "Progress",
        "Step",
        "AI credits",
        "Attempts",
        "Started (UTC)",
        "Estimate left",
    ];
    if with_notes {
        head.push("Note");
    }
    let mut table: Vec<Vec<String>> = vec![head.iter().map(|text| (*text).to_owned()).collect()];
    for row in rows {
        let step = row
            .progress
            .as_ref()
            .and_then(|progress| progress.current.clone())
            .unwrap_or_else(|| "-".to_owned());
        let mut cells = vec![
            row.service.clone(),
            row.run.clone(),
            row.status.to_owned(),
            row.bar(),
            step,
            credits(row.nano),
            row.attempts.to_string(),
            row.started.map_or_else(|| "-".to_owned(), clock::stamp),
            row.estimate_text(),
        ];
        if with_notes {
            cells.push(row.notes.join("; "));
        }
        table.push(cells.iter().map(|cell| cell.replace('|', "\\|")).collect());
    }
    let widths: Vec<usize> = (0..head.len())
        .map(|at| {
            table
                .iter()
                .map(|cells| cells[at].chars().count())
                .max()
                .unwrap_or(0)
                .max(3)
        })
        .collect();
    let line = |cells: &[String]| {
        let padded: Vec<String> = cells
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell:<width$}"))
            .collect();
        format!("| {} |", padded.join(" | "))
    };
    let mut text = String::new();
    text.push_str(&line(&table[0]));
    text.push('\n');
    let rule: Vec<String> = widths.iter().map(|width| "-".repeat(*width)).collect();
    let _ = writeln!(text, "| {} |", rule.join(" | "));
    for cells in &table[1..] {
        text.push_str(&line(cells));
        text.push('\n');
    }
    let _ = writeln!(
        text,
        "\n{} runs. Credits are the sum of `totalNanoAiu` / 1e9 in each dispatch's `usage.json`; a missing file counts as 0.",
        rows.len()
    );
    if skipped > 0 {
        let _ = writeln!(
            text,
            "{skipped} folders under `runs` have no record and are not listed."
        );
    }
    text.push_str(ESTIMATE_RULE);
    text
}

fn as_json(rows: &[Row], skipped: usize) -> String {
    let runs: Vec<Value> = rows
        .iter()
        .map(|row| {
            let progress = row.progress.as_ref();
            let estimate = row.estimate().map(|estimate| {
                json!({
                    "credits": credits_number(estimate.nano),
                    "seconds": estimate.seconds,
                })
            });
            json!({
                "service": row.service,
                "run": row.run,
                "status": row.status,
                "workflow": row.workflow,
                "steps_total": progress.map(|progress| progress.total),
                "steps_passed": progress.map(|progress| progress.passed),
                "current_step": progress.and_then(|progress| progress.current.clone()),
                "credits": credits_number(row.nano),
                "attempts": row.attempts,
                "started": row.started.map(clock::stamp),
                "elapsed_seconds": row.elapsed,
                "estimate": estimate,
                "notes": row.notes,
            })
        })
        .collect();
    let report = json!({
        "runs": runs,
        "folders_without_a_record": skipped,
        "estimate_rule": ESTIMATE_RULE,
    });
    serde_json::to_string_pretty(&report).unwrap_or_default()
}
