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
    /// Creates the run's directory. A run with a record version is an error; a directory that
    /// a stopped `start` left without one is taken over, so the run ID can be used again.
    pub(crate) fn create(state: &Path, run: &str) -> Result<Self, String> {
        let store = Self::at(state, run)?;
        fs::create_dir_all(store.dir().join("record"))
            .map_err(|error| format!("cannot create the run directory: {error}"))?;
        if store.latest()? > 0 {
            return Err(format!("run `{run}` already exists"));
        }
        Ok(store)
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

    /// The citation, relative to the state directory, of a file under the run's directory.
    pub(crate) fn cite(&self, relative: &str) -> String {
        format!("runs/{}/{relative}", self.run)
    }

    /// Writes a file at `runs/<run-id>/<relative>`, replacing any file there, and returns that
    /// cited location. It is for a file that a later dispatch of the same step writes again,
    /// such as a dispatch's prompt; step outputs use [`Store::keep_output`] and are never
    /// replaced.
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
    let temporary = dir.join(format!("{first}.{}.tmp", process::id()));
    let written = fs::create_dir_all(dir).and_then(|()| synced(&temporary, bytes));
    let claimed = written.map_err(|error| error.to_string()).and_then(|()| {
        let mut number = first;
        loop {
            let path = dir.join(number.to_string());
            match fs::hard_link(&temporary, &path) {
                Ok(()) => return Ok(number),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    if fs::read(&path).is_ok_and(|kept| kept == bytes) {
                        return Ok(number);
                    }
                    number = number
                        .checked_add(1)
                        .ok_or_else(|| "no number is free".to_owned())?;
                }
                Err(error) => return Err(error.to_string()),
            }
        }
    });
    let _ = fs::remove_file(&temporary);
    claimed
}

fn synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}
