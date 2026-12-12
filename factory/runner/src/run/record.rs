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
}

/// One checked attempt. `inputs` maps each input to the retained file the attempt read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct StepResult {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    pub(crate) inputs: BTreeMap<String, String>,
    pub(crate) output: Option<String>,
    pub(crate) validation: Vec<String>,
    pub(crate) passed: bool,
    pub(crate) next: String,
    pub(crate) spent: u64,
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

    /// Retains a step output at `runs/<run-id>/<relative>` and returns that cited location. A
    /// command step interrupted after this write runs again as the same attempt and replaces the
    /// file, which no record version cites yet.
    pub(crate) fn retain(&self, relative: &str, bytes: &[u8]) -> Result<String, String> {
        let cited = format!("runs/{}/{relative}", self.run);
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
        let temporary = dir.join(format!("{first}.{}.tmp", process::id()));
        let failed = |error: io::Error| format!("cannot retain input `{name}`: {error}");
        let written = fs::create_dir_all(&dir).and_then(|()| synced(&temporary, bytes));
        let claimed = written.map_err(failed).and_then(|()| {
            let mut version = first;
            loop {
                match fs::hard_link(&temporary, dir.join(version.to_string())) {
                    Ok(()) => return Ok(version),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        if fs::read(dir.join(version.to_string())).is_ok_and(|kept| kept == bytes) {
                            return Ok(version);
                        }
                        version = version
                            .checked_add(1)
                            .ok_or_else(|| format!("input `{name}` has no free version"))?;
                    }
                    Err(error) => return Err(failed(error)),
                }
            }
        });
        let _ = fs::remove_file(&temporary);
        claimed
    }
}

fn synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}
