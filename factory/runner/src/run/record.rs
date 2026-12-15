//! The durable run record. Each change writes a new numbered version; none is rewritten.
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
    pub(crate) current: String,
    /// Each workflow input's latest retained version.
    pub(crate) inputs: BTreeMap<String, u32>,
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

    /// The newest record version, or 0 when there is none.
    fn latest(&self) -> Result<u64, String> {
        let unreadable = |error: io::Error| format!("cannot read the run record: {error}");
        let mut latest = 0;
        for entry in fs::read_dir(self.dir().join("record")).map_err(unreadable)? {
            let name = entry.map_err(unreadable)?.file_name();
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
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(
                "the run record changed while this command ran; read it again before retrying"
                    .into(),
            ),
            Err(error) => Err(format!("cannot write the run record: {error}")),
        }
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
