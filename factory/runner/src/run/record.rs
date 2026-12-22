//! The durable run record. Each change writes a new numbered version; none is rewritten.
use super::spending::{Budget, Decision};
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

/// The runner's state for one workflow execution.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Record {
    pub(crate) run: String,
    /// The workflow definition's full text, so a later edit to the file can't change this run.
    pub(crate) workflow: String,
    /// The full text of each workflow a call step runs, directly or through another call step,
    /// by name, read when the run starts for the same reason.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) children: BTreeMap<String, String>,
    pub(crate) workdir: PathBuf,
    pub(crate) status: Status,
    pub(crate) current: String,
    /// Each workflow input's latest retained version.
    pub(crate) inputs: BTreeMap<String, u32>,
    pub(crate) budget: Budget,
    pub(crate) pending: Option<Pending>,
    pub(crate) blocked: Option<Block>,
    pub(crate) results: Vec<StepResult>,
    pub(crate) transitions: Vec<Transition>,
    /// The latest passing result each step ran or reused on the current walk from the start
    /// step, by its position in `results`. A changed input starts a new walk.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) walked: BTreeMap<String, usize>,
    pub(crate) repairs: Vec<Repair>,
    /// The commands that started the run and each that resumed it, in order.
    #[serde(default)]
    pub(crate) invocations: Vec<Invocation>,
    /// What people did after the run ended, in order. Entries are only ever added.
    #[serde(default)]
    pub(crate) actions: Vec<Followup>,
    /// The file and SHA-256 each check program is pinned to, by the name the workflow gives it.
    /// A check runs only the file it is pinned to; `runner pin` changes a pin.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) checks: BTreeMap<String, Check>,
    /// How many transitions came before the walk from the start step that the latest changed
    /// input began, once an input has changed. A route back taken before it has ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) walk: Option<usize>,
}

/// A runner command that started, resumed, or changed the run, with every argument as it was
/// given.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Invocation {
    pub(crate) command: Vec<String>,
    /// When the runner received the command, in RFC 3339 UTC form to the second. Absent in
    /// records written before the runner kept the time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) at: Option<String>,
    /// What a command other than `start` or `run` changed in the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) changed: Option<Change>,
}

/// A change made to a run from outside it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Change {
    /// `supply`: the input's latest version before and after. `from` is absent for an input
    /// that had no version, and equals `to` when the file matched the latest version.
    Input {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        to: u32,
    },
    /// `authorize`: the authorized spending before and after.
    Budget { from: u64, to: u64 },
    /// `settle`: the attempt a stopped runner left pending, and what it was charged.
    Settled {
        step: String,
        attempt: u32,
        spent: u64,
    },
    /// `submit`: the dispatched attempt it ended, and the spending it reported.
    Submitted {
        step: String,
        attempt: u32,
        spent: u64,
    },
    /// `act`: the number of the action it added, counting from 1.
    Acted { action: usize },
    /// `revalidate`: each passing step checked again, in record order, up to the first whose
    /// check failed, and the steps that went back to pending because of that failure.
    Revalidate {
        steps: Vec<Recheck>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reset: Vec<String>,
    },
    /// `pin`: each check program pinned to the file found now, with its earlier pin.
    Pin { checks: Vec<Repin> },
    /// `restore`: the earlier record version the run was restored from, and the step it goes
    /// back to. The runner has no command that writes it; another tool can. The record keeps
    /// the operator's `reason`, which the report doesn't read.
    Restore {
        record: u64,
        step: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    /// A change of a kind this runner doesn't know, such as one another tool recorded. It is kept
    /// as written so the record reads, but a command that writes the record refuses it. Its one
    /// key names the kind; this runner doesn't describe the rest.
    #[serde(untagged)]
    Other(Unknown),
}

/// The kinds of change this runner knows, as the record spells them. An object with one of
/// these keys that fails to parse as that kind is malformed, not unknown.
const KNOWN: [&str; 8] = [
    "input",
    "budget",
    "settled",
    "submitted",
    "acted",
    "revalidate",
    "pin",
    "restore",
];

/// A change with one key that isn't a known kind.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub(crate) struct Unknown(Value);

impl<'de> Deserialize<'de> for Unknown {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let one_unknown_key = value.as_object().is_some_and(|map| {
            map.len() == 1 && map.keys().all(|key| !KNOWN.contains(&key.as_str()))
        });
        if one_unknown_key {
            Ok(Self(value))
        } else {
            Err(serde::de::Error::custom(
                "a change that is malformed or of no kind",
            ))
        }
    }
}

impl Change {
    /// The kind of change, as the record spells it. The key of a change this runner doesn't know
    /// is limited to letters, digits, `-` and `_`, so a summary or a report can show it.
    pub(crate) fn kind(&self) -> String {
        let tagged = serde_json::to_value(self).unwrap_or_default();
        let key = tagged.as_object().and_then(|map| map.keys().next());
        let key: String = key
            .into_iter()
            .flat_map(|key| key.chars())
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .take(32)
            .collect();
        if key.is_empty() {
            "unknown".to_owned()
        } else {
            key
        }
    }
}

/// A check program's pin before and after `runner pin`. `from` is absent for a program that
/// had no pin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Repin {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) from: Option<Check>,
    pub(crate) to: Check,
}

/// A check program whose file found now differs from the one the run pinned.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Changed {
    pub(crate) pinned: Check,
    pub(crate) found: Check,
}

/// One passing result checked again by `revalidate`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Recheck {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    /// The retained output that was checked.
    pub(crate) output: String,
    pub(crate) check: Check,
    pub(crate) passed: bool,
    /// Where a failed check sent the run: the step's failure transition, or `blocked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) next: Option<String>,
}

/// The program a check ran: its name in the workflow, the file the runner found for it, and
/// that file's SHA-256.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Check {
    pub(crate) program: String,
    pub(crate) path: PathBuf,
    pub(crate) sha256: String,
}

/// Why a result that passed no longer counts as passing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Revalidated {
    /// `revalidate` checked the result again and the check failed.
    Failed,
    /// The result read an output whose check failed when checked again.
    Reset,
}

/// Something done after the run ended, such as a recovery or a service-specific addition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Followup {
    pub(crate) by: String,
    pub(crate) action: String,
    pub(crate) reason: String,
    /// The full ID of the commit the action produced in the run's working directory.
    pub(crate) commit: String,
    /// The full IDs of the commits of earlier actions that this action's commit replaces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) supersedes: Vec<String>,
    /// The state the run had ended in when the action was recorded.
    pub(crate) after: Ending,
}

/// The state a run ended in, as a reviewer reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Ending {
    Completed,
    /// An operator ended the run for good; it takes no more steps.
    Abandoned,
    /// A step's check failed with no way forward, or the step used all its attempts.
    Failed,
    StoppedOverBudget,
    /// Waiting for an input, a result whose outcome is unknown, or a required check.
    Blocked,
    /// The runner stopped before the run completed or was blocked, with work pending.
    Interrupted,
    /// The run was started or paused and has no work pending, so it continues when the runner
    /// is run again.
    NotFinished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Status {
    Running,
    Blocked,
    Complete,
    /// An operator ended the run for good; it takes no more steps.
    Abandoned,
}

/// An attempt that started and has no checked result yet: dispatched agent work or a command.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Pending {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    pub(crate) inputs: BTreeMap<String, String>,
    pub(crate) reserved: u64,
    /// The expanded prompt an agent step was dispatched with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) prompt: Option<String>,
    /// A finished attempt's result, kept unchecked because its check program changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) checking: Option<Checking>,
    /// The commit the working directory's `HEAD` named when an agent attempt began. Absent for
    /// a command step, outside a Git repository, and in records written before the runner kept
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) head: Option<String>,
    /// The attempt answers an ask for the list its previous attempt left out, so its check
    /// can't ask again. Kept with the pending work so that a stopped process doesn't reset it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) answers: bool,
}

/// The retained output and reported spending of an attempt whose check waits for `runner pin`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Checking {
    pub(crate) output: String,
    pub(crate) spent: u64,
    /// What a check that couldn't finish reported, kept for the attempt's result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) reports: Vec<String>,
}

impl Pending {
    /// The reports kept with this work, followed by the new ones among `new`.
    pub(crate) fn reports_with(&self, new: Vec<String>) -> Vec<String> {
        let mut kept = self
            .checking
            .as_ref()
            .map(|checking| checking.reports.clone())
            .unwrap_or_default();
        add_reports(&mut kept, new);
        kept
    }
}

/// Appends to `kept` each report in `new` that it doesn't have yet.
pub(crate) fn add_reports(kept: &mut Vec<String>, new: Vec<String>) {
    for report in new {
        if !kept.contains(&report) {
            kept.push(report);
        }
    }
}

/// One checked attempt. `inputs` maps each input to the retained file the attempt read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct StepResult {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    pub(crate) inputs: BTreeMap<String, String>,
    pub(crate) output: Option<String>,
    /// Separately checked questions from a failed result, not an accepted step output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) recovery: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) prompt: Option<String>,
    /// The file the attempt's dispatch program reported giving the agent in place of a prompt
    /// too long for a command line: cited like `prompt` when it lies under the state directory,
    /// and as the program reported it otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) prompt_file: Option<String>,
    pub(crate) validation: Vec<String>,
    pub(crate) passed: bool,
    pub(crate) next: String,
    pub(crate) spent: u64,
    /// The attempt ended because its process stopped, not because its check failed. It is
    /// numbered and charged, but it doesn't count toward the step's attempt limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) interrupted: bool,
    /// The step's work was committed, and the attempt's check failed only because the output
    /// left out a list that describes that work, so the step was asked once more for the list.
    /// It is numbered and charged, but it doesn't count toward the step's attempt limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) asked_again: bool,
    /// The `head` of the attempt's pending work, kept so that a later attempt on the same
    /// inputs can tell whether the step has committed work since it first began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) head: Option<String>,
    /// The commit the step was asked to describe, set with `asked_again`, so that the step
    /// isn't asked about that commit again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) asked_about: Option<String>,
    /// What the step's check reported for the pull request, whether it passed or failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) reports: Vec<String>,
    /// Set when `revalidate` rejected this result or an output it read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) revalidated: Option<Revalidated>,
    /// Set when the result took a `route_back` branch, or answered one and went on or returned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) route: Option<Route>,
}

impl StepResult {
    pub(crate) fn route_input(&self) -> Option<&str> {
        if self.passed {
            self.output.as_deref()
        } else if self.revalidated.is_none() {
            self.recovery.as_deref()
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Transition {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) passed: bool,
    pub(crate) reused: bool,
    /// Set when the transition took a `route_back` branch, went on to the next step it asked, or
    /// returned to the step that took it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) route: Option<Route>,
}

/// How a transition takes part in a route back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Route {
    /// The step asked an earlier step for what it needs.
    Back,
    /// The earlier step answered and the run goes on to the next step the asking step asked, in
    /// workflow order, before it returns.
    Next,
    /// The earlier step answered and the run returns to the step that asked.
    Return,
}

/// Why the run can't take its next step, and what lets the same run continue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Block {
    pub(crate) step: String,
    pub(crate) cause: Cause,
    pub(crate) resume_when: String,
    pub(crate) role: Option<String>,
    pub(crate) decision: Option<Decision>,
    /// For `check-binary-changed`, the pinned file and the file found now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) check: Option<Box<Changed>>,
    /// For a branch that holds the run, the block from the step's checked output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) hold: Option<Hold>,
}

/// The block a step's checked output records when a branch holds the run, kept as the output
/// wrote it, with only the whitespace between its tokens taken out so that it prints on one
/// line: why the run stops, the input whose new version resumes it, if any, what clears the
/// cause, and every other field, such as the items that need a decision. Its numbers keep every
/// digit the output wrote, also past what a 64-bit integer or a double holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Hold(Box<RawValue>);

impl Hold {
    /// Reads the block `text`, one JSON value, or says why it can't hold the run.
    pub(crate) fn read(text: &str) -> Result<Self, String> {
        let block: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        Self::check(&block)?;
        let compact = RawValue::from_string(compact(text));
        compact.map(Self).map_err(|error| error.to_string())
    }

    /// Says why `block` can't hold the run: it isn't an object, or its `cause` or `clears` isn't
    /// a string, or its `input` is neither absent, null, nor a string.
    pub(crate) fn check(block: &Value) -> Result<(), String> {
        let object = block
            .as_object()
            .ok_or_else(|| format!("`{block}` isn't an object"))?;
        for (field, optional) in [("cause", false), ("input", true), ("clears", false)] {
            match object.get(field) {
                Some(Value::String(_)) => {}
                None | Some(Value::Null) if optional => {}
                None => return Err(format!("missing field `{field}`")),
                Some(other) => return Err(format!("`{field}` is `{other}`, not a string")),
            }
        }
        Ok(())
    }

    /// The workflow input whose new version resumes the run, when the block names one.
    pub(crate) fn input(&self) -> Option<String> {
        let block: Value = serde_json::from_str(self.0.get()).ok()?;
        block.get("input")?.as_str().map(str::to_owned)
    }
}

/// `text`, one JSON value, without the whitespace between its tokens. Whitespace inside a string
/// stays.
fn compact(text: &str) -> String {
    let (mut kept, mut quoted, mut escaped) = (String::with_capacity(text.len()), false, false);
    for c in text.chars() {
        if quoted {
            kept.push(c);
            (quoted, escaped) = (escaped || c != '"', !escaped && c == '\\');
        } else if !matches!(c, ' ' | '\t' | '\n' | '\r') {
            kept.push(c);
            quoted = c == '"';
        }
    }
    kept
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    /// A check or command couldn't provision the environment it needs, so it judged nothing.
    Environment,
}

/// Work for the role that can fix a failed check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Repair {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    pub(crate) inputs: BTreeMap<String, String>,
    pub(crate) expected: String,
    pub(crate) actual: String,
    pub(crate) artifacts: Vec<String>,
    pub(crate) role: String,
}

/// One run's directory, `runs/<run-id>` under the state directory.
#[derive(Debug)]
pub(crate) struct Store {
    state: PathBuf,
    run: String,
}

impl Store {
    /// Creates the run's directory. The folder may already exist, such as with an operator's
    /// notes, as long as it holds none of the names the runner writes. A run with a record
    /// version is an error; a directory that a stopped `start` left without one is taken over,
    /// so the run ID can be used again. Otherwise creating `record` claims the run, so only one
    /// start succeeds.
    pub(crate) fn create(state: &Path, run: &str) -> Result<Self, String> {
        let store = Self::at(state, run)?;
        let dir = store.dir();
        match fs::symlink_metadata(dir.join("record")) {
            Ok(meta) if meta.is_dir() => {
                if store.latest()? > 0 {
                    return Err(format!("run `{run}` already exists"));
                }
                // A stopped start may have kept inputs, but nothing else.
                refuse_reserved(&dir, run, &["steps", "recoveries", "dispatch"])?;
                return Ok(store);
            }
            Ok(_) => return Err(holds(run, "record")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot read the run directory: {error}")),
        }
        fs::create_dir_all(&dir)
            .map_err(|error| format!("cannot create the run directory: {error}"))?;
        refuse_unclaimed(&dir, run)?;
        match fs::create_dir(dir.join("record")) {
            Ok(()) => Ok(store),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(format!("run `{run}` already exists"))
            }
            Err(error) => Err(format!("cannot create the run directory: {error}")),
        }
    }

    pub(crate) fn open(state: &Path, run: &str) -> Result<Self, String> {
        let store = Self::at(state, run)?;
        if !store.dir().join("record").is_dir() {
            return Err(format!("run `{run}` does not exist"));
        }
        Ok(store)
    }

    fn at(state: &Path, run: &str) -> Result<Self, String> {
        let state = std::path::absolute(state).map_err(|error| error.to_string())?;
        Ok(Self {
            state,
            run: run.to_owned(),
        })
    }

    fn dir(&self) -> PathBuf {
        self.state.join("runs").join(&self.run)
    }

    /// The location of a retained file cited relative to the state directory.
    pub(crate) fn path(&self, cited: &str) -> PathBuf {
        self.state.join(cited)
    }

    /// The newest record version, or 0 when there is none. Only files are versions; any other
    /// entry with a version's name is ignored here, and `save` reports it if it blocks a write.
    fn latest(&self) -> Result<u64, String> {
        let unreadable = |error: io::Error| format!("cannot read the run record: {error}");
        let mut latest = 0;
        for entry in fs::read_dir(self.dir().join("record")).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            if !entry.file_type().map_err(unreadable)?.is_file() {
                continue;
            }
            let name = entry.file_name();
            let version = name.to_str().and_then(|name| name.strip_suffix(".json"));
            if let Some(version) = version.and_then(|version| version.parse::<u64>().ok()) {
                latest = latest.max(version);
            }
        }
        Ok(latest)
    }

    /// Reads the newest version of the record.
    pub(crate) fn load(&self) -> Result<(u64, Record), String> {
        let latest = self.latest()?;
        if latest == 0 {
            return Err(format!(
                "run `{}` has no record yet; run `start` again",
                self.run
            ));
        }
        let text = fs::read(self.version(latest))
            .map_err(|error| format!("cannot read the run record: {error}"))?;
        let record = serde_json::from_slice(&text)
            .map_err(|error| format!("the run record is not valid: {error}"))?;
        Ok((latest, record))
    }

    fn version(&self, version: u64) -> PathBuf {
        self.dir().join("record").join(format!("{version}.json"))
    }

    /// Writes `version` only if no other writer created it first. The file is complete and
    /// synced under a temporary name, then linked to its final name, which fails if it exists.
    pub(crate) fn save(&self, version: u64, record: &Record) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(record).map_err(|error| error.to_string())?;
        let written =
            synced(&self.dir().join("record"), &version.to_string(), &text).and_then(|temporary| {
                let linked = fs::hard_link(&temporary, self.version(version));
                let _ = fs::remove_file(&temporary);
                linked
            });
        match written {
            Ok(()) => Ok(()),
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(self.version(version)).is_ok_and(|m| m.is_file()) =>
            {
                Err(
                    "the run record changed while this command ran; read it again before retrying"
                        .into(),
                )
            }
            Err(error) => Err(format!(
                "cannot write the run record `record/{version}.json`: {error}"
            )),
        }
    }

    /// Keeps a step output at `runs/<run-id>/steps/<step>/<number>` and returns that cited
    /// location. Like an input version, the output takes the first free number from `first` on,
    /// so a kept output is never replaced. A number already holding the same bytes is reused; a
    /// number holding other bytes belongs to another `submit` for the step or to a command that
    /// stopped before writing its record.
    pub(crate) fn keep_output(
        &self,
        step: &str,
        first: u32,
        bytes: &[u8],
    ) -> Result<String, String> {
        let cited = format!("runs/{}/steps/{step}", self.run);
        let number = claim(&self.path(&cited), first, bytes)
            .map_err(|error| format!("cannot retain an output of step `{step}`: {error}"))?;
        Ok(format!("{cited}/{number}"))
    }

    /// Keeps a recovery request under its result number without replacing a concurrent request.
    pub(crate) fn keep_recovery(
        &self,
        step: &str,
        result: usize,
        bytes: &[u8],
    ) -> Result<String, String> {
        let cited = self.cite(&format!("recoveries/{step}/{result}"));
        let number = claim(&self.path(&cited), 1, bytes).map_err(|error| {
            format!("cannot retain a recovery request of step `{step}`: {error}")
        })?;
        Ok(format!("{cited}/{number}"))
    }

    /// The citation, relative to the state directory, of a file under the run's directory.
    pub(crate) fn cite(&self, relative: &str) -> String {
        format!("runs/{}/{relative}", self.run)
    }

    /// The citation of `path` when it lies under the state directory, in the form `cite`
    /// gives; `None` when it lies elsewhere.
    pub(crate) fn citation(&self, path: &Path) -> Option<String> {
        let parts = path
            .strip_prefix(&self.state)
            .ok()?
            .components()
            .map(|part| match part {
                std::path::Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        (!parts.is_empty()).then(|| parts.join("/"))
    }

    /// Writes a file at `runs/<run-id>/<relative>`, replacing any file there, and returns that
    /// cited location. It is for a file that a later dispatch of the same step writes again,
    /// such as a dispatch's prompt; step outputs use [`Store::keep_output`] and are never
    /// replaced.
    pub(crate) fn retain(&self, relative: &str, bytes: &[u8]) -> Result<String, String> {
        let cited = self.cite(relative);
        let path = self.path(&cited);
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let stem = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        fs::create_dir_all(dir)
            .and_then(|()| synced(dir, &stem, bytes))
            .and_then(|temporary| fs::rename(&temporary, &path))
            .map_err(|error| format!("cannot retain `{cited}`: {error}"))?;
        Ok(cited)
    }

    /// Keeps `bytes` as input `name` at `runs/<run-id>/inputs/<name>/<version>` and returns the
    /// version. Like a record version, the file is linked to its final name only if that name
    /// is free, so a kept file is never replaced. A version already holding the same bytes is
    /// reused; a version holding other bytes belongs to another writer or to a command that
    /// stopped before writing its record, so the next free version is used.
    pub(crate) fn retain_input(&self, name: &str, first: u32, bytes: &[u8]) -> Result<u32, String> {
        let dir = self.dir().join("inputs").join(name);
        claim(&dir, first, bytes).map_err(|error| format!("cannot retain input `{name}`: {error}"))
    }
}

/// Links `bytes` to the first free numbered file in `dir` from `first` on, or to a file that
/// already holds the same bytes, and returns its number. The file is complete and synced under
/// a temporary name before it's linked, and linking fails if the name exists, so no file is
/// ever replaced.
fn claim(dir: &Path, first: u32, bytes: &[u8]) -> Result<u32, String> {
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let temporary = synced(dir, &first.to_string(), bytes).map_err(|error| error.to_string())?;
    let claimed = link_first_free(dir, &temporary, first, bytes);
    let _ = fs::remove_file(&temporary);
    claimed
}

fn link_first_free(dir: &Path, temporary: &Path, first: u32, bytes: &[u8]) -> Result<u32, String> {
    let mut number = first;
    loop {
        let path = dir.join(number.to_string());
        match fs::hard_link(temporary, &path) {
            Ok(()) => return Ok(number),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let regular = fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file());
                if regular && fs::read(&path).is_ok_and(|kept| kept == bytes) {
                    return Ok(number);
                }
                number = number
                    .checked_add(1)
                    .ok_or_else(|| "no number is free".to_owned())?;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

/// Writes `bytes` to a new file in `dir` that no existing name shares, and syncs it. The name
/// starts with `stem`. A leftover from a stopped process, even one with this process's ID, is
/// never opened: it may be another name for a kept file.
fn synced(dir: &Path, stem: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let path = dir.join(format!(
            "{stem}.{}.{}.tmp",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        if let Err(error) = written {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
}

/// Fails if the run folder holds a name in `names` that the runner writes. A link counts
/// whether or not its target exists.
fn refuse_reserved(dir: &Path, run: &str, names: &[&str]) -> Result<(), String> {
    match names
        .iter()
        .find(|name| fs::symlink_metadata(dir.join(name)).is_ok())
    {
        Some(name) => Err(holds(run, name)),
        None => Ok(()),
    }
}

/// The checks before this start claims the run by creating `record`. A `record` that appears
/// meanwhile means another start claimed the run first, and the names found are its own.
fn refuse_unclaimed(dir: &Path, run: &str) -> Result<(), String> {
    refuse_reserved(dir, run, &["steps", "recoveries", "inputs", "dispatch"]).map_err(|error| {
        match fs::symlink_metadata(dir.join("record")) {
            Ok(meta) if meta.is_dir() => format!("run `{run}` already exists"),
            _ => error,
        }
    })
}

fn holds(run: &str, name: &str) -> String {
    format!(
        "the folder of run `{run}` already holds `{name}`, which the runner writes; move it \
         before starting the run"
    )
}

#[cfg(test)]
mod tests {
    use super::{claim, refuse_unclaimed};
    use std::{fs, path::PathBuf, process};

    /// A directory under the system temporary directory, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test harness owns its environment, arguments, and scratch directories"
        )]
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("runner-record-{test}-{}", process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A temporary name left by a stopped process is a second name for a kept file; a process
    /// with the same ID must not write through it.
    #[test]
    fn claim_never_writes_through_a_leftover_temporary_name() {
        let scratch = Scratch::new("leftover");
        let dir = &scratch.0;
        fs::write(dir.join("1"), b"kept").unwrap();
        fs::hard_link(dir.join("1"), dir.join(format!("1.{}.tmp", process::id()))).unwrap();

        let number = claim(dir, 1, b"other").unwrap();

        assert_eq!(fs::read(dir.join("1")).unwrap(), b"kept");
        assert_eq!(
            (number, fs::read(dir.join("2")).unwrap()),
            (2, b"other".to_vec())
        );
    }

    /// A symbolic link whose target holds the same bytes is not a kept file: its target can
    /// change later.
    #[cfg(unix)]
    #[test]
    fn claim_does_not_reuse_a_symbolic_link() {
        let scratch = Scratch::new("link");
        let dir = scratch.0.join("kept");
        fs::create_dir_all(&dir).unwrap();
        fs::write(scratch.0.join("target"), b"same").unwrap();
        std::os::unix::fs::symlink("../target", dir.join("1")).unwrap();

        let number = claim(&dir, 1, b"same").unwrap();

        assert_eq!(number, 2);
        assert!(fs::symlink_metadata(dir.join("2")).unwrap().is_file());
    }

    /// A start that finds `inputs` and a `record` claimed in the meantime lost a race to another
    /// start, and says the run exists rather than blaming the folder.
    #[test]
    fn a_start_that_lost_the_race_reports_the_run_exists() {
        let scratch = Scratch::new("race");
        let dir = &scratch.0;
        fs::create_dir_all(dir.join("inputs")).unwrap();
        fs::create_dir_all(dir.join("record")).unwrap();

        let error = refuse_unclaimed(dir, "r").unwrap_err();

        assert_eq!(error, "run `r` already exists");
    }
}
