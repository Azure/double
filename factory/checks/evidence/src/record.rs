//! The parts of a run's record that its evidence comes from, read the way the runner reads them.

use serde::Deserialize;
use std::{fs, io, path::Path};

/// A run's record, as `runs/<run-id>/record/<version>.json` keeps it.
#[derive(Debug, Deserialize)]
pub(crate) struct Record {
    pub(crate) run: String,
    pub(crate) status: Status,
    /// The step the run is at.
    pub(crate) current: String,
    /// The step attempt a running run had started, if any.
    pub(crate) pending: Option<Pending>,
    /// Why a blocked run stopped.
    pub(crate) blocked: Option<Block>,
    /// Each runner command that started, resumed, or changed the run, in the order it ran.
    #[serde(default)]
    pub(crate) invocations: Vec<Invocation>,
    /// Each action taken after the run ended.
    #[serde(default)]
    pub(crate) actions: Vec<Followup>,
}

/// Where the runner left a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Status {
    Running,
    Blocked,
    Complete,
}

/// A step attempt that started and hasn't finished.
#[derive(Debug, Deserialize)]
pub(crate) struct Pending {
    pub(crate) step: String,
}

/// The step a blocked run stopped at, why, and what lets it continue.
#[derive(Debug, Deserialize)]
pub(crate) struct Block {
    pub(crate) step: String,
    pub(crate) cause: Cause,
    pub(crate) resume_when: String,
}

/// Why a run stopped, as the record spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Cause {
    MissingInput,
    Spending,
    Attempts,
    UnknownOutcome,
    FailureTransition,
    MissingChecks,
    /// A check program is now a different file from the one the run pinned.
    CheckBinaryChanged,
}

impl Cause {
    /// The cause's name in the record.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::MissingInput => "missing-input",
            Self::Spending => "spending",
            Self::Attempts => "attempts",
            Self::UnknownOutcome => "unknown-outcome",
            Self::FailureTransition => "failure-transition",
            Self::MissingChecks => "missing-checks",
            Self::CheckBinaryChanged => "check-binary-changed",
        }
    }
}

/// A runner command as the record keeps it: its arguments, when it ran, and what it changed.
#[derive(Debug, Deserialize)]
pub(crate) struct Invocation {
    pub(crate) command: Vec<String>,
    #[serde(default)]
    pub(crate) at: Option<String>,
    #[serde(default)]
    pub(crate) changed: Option<Change>,
}

/// What a `supply`, `authorize`, `settle`, `revalidate`, or `pin` command changed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Change {
    /// The input's latest version before and after.
    Input {
        name: String,
        #[serde(default)]
        from: Option<u32>,
        to: u32,
    },
    /// The authorized spending before and after.
    Budget { from: u64, to: u64 },
    /// Interrupted work ended without dispatch: its step, the attempt it used, and the units
    /// charged.
    Settled {
        step: String,
        attempt: u32,
        spent: u64,
    },
    /// Each passing step checked again, and the steps a failed check sent back to pending.
    Revalidate {
        steps: Vec<Recheck>,
        #[serde(default)]
        reset: Vec<String>,
    },
    /// Each check program pinned to the file found now.
    Pin { checks: Vec<Repin> },
}

/// A passing step checked again: the attempt, the check program it ran, whether it still
/// passed, and where a failed check sent the run.
#[derive(Debug, Deserialize)]
pub(crate) struct Recheck {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    pub(crate) check: Check,
    pub(crate) passed: bool,
    /// The step's failure transition, or `blocked`.
    #[serde(default)]
    pub(crate) next: Option<String>,
}

/// A check program's pin after `runner pin`.
#[derive(Debug, Deserialize)]
pub(crate) struct Repin {
    pub(crate) to: Check,
}

/// A check program: its name in the workflow, the file the runner found for it, and that
/// file's SHA-256.
#[derive(Debug, Deserialize)]
pub(crate) struct Check {
    pub(crate) program: String,
    pub(crate) path: String,
    pub(crate) sha256: String,
}

/// An action taken after the run ended, with the commit it produced.
#[derive(Debug, Deserialize)]
pub(crate) struct Followup {
    pub(crate) by: String,
    pub(crate) action: String,
    pub(crate) reason: String,
    /// The commit's full ID.
    pub(crate) commit: String,
    /// The state the run had ended in when the action was recorded.
    pub(crate) after: Ending,
}

/// The state a run ended in, as a reviewer reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Ending {
    Completed,
    Failed,
    StoppedOverBudget,
    Blocked,
    Interrupted,
}

/// Reads the newest version of run `run`'s record in `state`, the version with the largest
/// number among the files named `<version>.json`, and returns that number with the record.
pub(crate) fn load(state: &Path, run: &str) -> Result<(u64, Record), String> {
    if run.is_empty() || !run.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(format!(
            "run ID `{run}` must use only ASCII letters, digits, or hyphens"
        ));
    }
    let dir = state.join("runs").join(run).join("record");
    let unreadable = |error: io::Error| {
        format!(
            "cannot read the record of run `{run}` in {}: {error}",
            dir.display()
        )
    };
    let mut latest = None;
    for entry in fs::read_dir(&dir).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        if !entry.file_type().map_err(unreadable)?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let version = name.to_str().and_then(|name| name.strip_suffix(".json"));
        latest = latest.max(version.and_then(|version| version.parse::<u64>().ok()));
    }
    let Some(version) = latest else {
        return Err(format!("run `{run}` has no record in {}", dir.display()));
    };
    let path = dir.join(format!("{version}.json"));
    let text = fs::read(&path).map_err(unreadable)?;
    let record = serde_json::from_slice(&text)
        .map_err(|error| format!("{} isn't a valid run record: {error}", path.display()))?;
    Ok((version, record))
}
