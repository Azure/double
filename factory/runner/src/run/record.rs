//! The durable run record. Each change writes a new numbered version; none is rewritten.
use super::spending::{Budget, Decision};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process,
};

/// The runner's state for one workflow execution.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Record {
    pub(crate) run: String,
    /// The workflow definition's full text, so a later edit to the file can't change this run.
    pub(crate) workflow: String,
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
}

/// A runner command that started, resumed, or changed the run, with every argument as it was
/// given.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Invocation {
    pub(crate) command: Vec<String>,
    /// When the runner received the command, in RFC 3339 UTC form. Absent in records written
    /// before the runner kept the time.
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
    /// `revalidate`: each passing step checked again, in record order, up to the first whose
    /// check failed, and the steps that went back to pending because of that failure.
    Revalidate {
        steps: Vec<Recheck>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reset: Vec<String>,
    },
    /// `pin`: each check program pinned to the file found now, with its earlier pin.
    Pin { checks: Vec<Repin> },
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
    /// The state the run had ended in when the action was recorded.
    pub(crate) after: Ending,
}

/// The state a run ended in, as a reviewer reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Ending {
    Completed,
    /// A step's check failed with no way forward, or the step used all its attempts.
    Failed,
    StoppedOverBudget,
    /// Waiting for an input, a result whose outcome is unknown, or a required check.
    Blocked,
    /// The runner stopped before the run completed or was blocked.
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Status {
    Running,
    Blocked,
    Complete,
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
}

/// The retained output and reported spending of an attempt whose check waits for `runner pin`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Checking {
    pub(crate) output: String,
    pub(crate) spent: u64,
}

/// One checked attempt. `inputs` maps each input to the retained file the attempt read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct StepResult {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    pub(crate) inputs: BTreeMap<String, String>,
    pub(crate) output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) prompt: Option<String>,
    pub(crate) validation: Vec<String>,
    pub(crate) passed: bool,
    pub(crate) next: String,
    pub(crate) spent: u64,
    /// The attempt ended because its process stopped, not because its check failed. It is
    /// numbered and charged, but it doesn't count toward the step's attempt limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) interrupted: bool,
    /// Set when `revalidate` turned this passing result into a failing one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) revalidated: Option<Revalidated>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Transition {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) passed: bool,
    pub(crate) reused: bool,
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
    /// Creates the run's record. The run's folder may already exist, such as with an
    /// operator's notes, as long as it holds none of the names the runner writes. Creating
    /// `record` is the step that claims the run, so only one start succeeds.
    pub(crate) fn create(state: &Path, run: &str) -> Result<Self, String> {
        let store = Self::at(state, run)?;
        let dir = store.dir();
        fs::create_dir_all(&dir)
            .map_err(|error| format!("cannot create the run directory: {error}"))?;
        if dir.join("record").exists() {
            return Err(format!("run `{run}` already exists"));
        }
        if let Some(name) = ["steps", "inputs", "dispatch"]
            .into_iter()
            .find(|name| dir.join(name).exists())
        {
            return Err(format!(
                "the folder of run `{run}` already holds `{name}`, which the runner writes; move it before starting the run"
            ));
        }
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

    /// Reads the newest version of the record. Only files are versions; any other entry with a
    /// version's name is ignored here, and `save` reports it if it blocks a write.
    pub(crate) fn load(&self) -> Result<(u64, Record), String> {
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
        let text = fs::read(self.version(latest)).map_err(unreadable)?;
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
        let temporary = self
            .dir()
            .join("record")
            .join(format!("{version}.{}.tmp", process::id()));
        let written = synced(&temporary, &text)
            .and_then(|()| fs::hard_link(&temporary, self.version(version)));
        let _ = fs::remove_file(&temporary);
        match written {
            Ok(()) => Ok(()),
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && self.version(version).is_file() =>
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

    /// The citation, relative to the state directory, of a file under the run's directory.
    pub(crate) fn cite(&self, relative: &str) -> String {
        format!("runs/{}/{relative}", self.run)
    }

    /// Retains a file at `runs/<run-id>/<relative>` and returns that cited location.
    pub(crate) fn retain(&self, relative: &str, bytes: &[u8]) -> Result<String, String> {
        let cited = self.cite(relative);
        let path = self.path(&cited);
        let temporary = path.with_extension(format!("{}.tmp", process::id()));
        path.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| synced(&temporary, bytes))
            .and_then(|()| fs::rename(&temporary, &path))
            .map_err(|error| format!("cannot retain `{cited}`: {error}"))?;
        Ok(cited)
    }
}

fn synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}
