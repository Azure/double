//! Starting a run and changing its inputs. Each change is a new version of the run record.
use super::record::{Record, Store};
use crate::schema::{workflow::Workflow, yaml};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// A loaded run: the store, the record's version, and the workflow it was started with.
#[derive(Debug)]
pub(crate) struct Run {
    store: Store,
    version: u64,
    pub(crate) record: Record,
    workflow: Workflow,
}

impl Run {
    pub(crate) fn open(state: &Path, id: &str) -> Result<Self, String> {
        let store = Store::open(state, id)?;
        let (version, record) = store.load()?;
        let workflow = parse(&record.workflow)?;
        Ok(Self {
            store,
            version,
            record,
            workflow,
        })
    }

    /// Starts a run from a valid workflow. The state directory must be outside every Git
    /// working tree, so the run never writes into the repository.
    pub(crate) fn start(
        state: &Path,
        id: &str,
        definition: &Path,
        inputs: &[(String, PathBuf)],
    ) -> Result<Self, String> {
        crate::validate::validate(definition).map_err(|findings| findings.join("\n"))?;
        if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || id.is_empty() {
            return Err(format!(
                "run ID `{id}` must use only ASCII letters, digits, or hyphens"
            ));
        }
        let absolute = std::path::absolute(state).map_err(|error| error.to_string())?;
        if let Some(tree) = absolute.ancestors().find(|dir| dir.join(".git").exists()) {
            return Err(format!(
                "the state directory is inside the Git working tree `{}`; keep run records outside the repository",
                tree.display()
            ));
        }
        let text = fs::read_to_string(definition).map_err(|error| error.to_string())?;
        let workflow = parse(&text)?;
        let mut run = Self {
            store: Store::create(state, id)?,
            version: 0,
            record: Record {
                run: id.to_owned(),
                workflow: text,
                current: workflow.start.clone(),
                inputs: BTreeMap::new(),
            },
            workflow,
        };
        for (name, file) in inputs {
            run.retain_input(name, file)?;
        }
        run.save()?;
        Ok(run)
    }

    fn save(&mut self) -> Result<(), String> {
        self.store.save(self.version + 1, &self.record)?;
        self.version += 1;
        Ok(())
    }

    /// Supplies or changes a workflow input. A change writes a new record version.
    pub(crate) fn supply(&mut self, name: &str, file: &Path) -> Result<bool, String> {
        if !self.retain_input(name, file)? {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Retains a new version of an input when its contents differ from the latest version.
    fn retain_input(&mut self, name: &str, file: &Path) -> Result<bool, String> {
        if !self.workflow.inputs.iter().any(|input| input == name) {
            return Err(format!(
                "`{name}` is not an input of workflow `{}`",
                self.workflow.name
            ));
        }
        let bytes =
            fs::read(file).map_err(|error| format!("cannot read input `{name}`: {error}"))?;
        let latest = self.record.inputs.get(name).copied();
        if let Some(version) = latest {
            let cited = format!("runs/{}/inputs/{name}/{version}", self.record.run);
            if fs::read(self.store.path(&cited)).is_ok_and(|retained| retained == bytes) {
                return Ok(false);
            }
        }
        let version = latest.map_or(1, |version| version + 1);
        self.store
            .retain(&format!("inputs/{name}/{version}"), &bytes)?;
        self.record.inputs.insert(name.to_owned(), version);
        Ok(true)
    }
}

fn parse(text: &str) -> Result<Workflow, String> {
    yaml::parse(text)
        .and_then(|value| serde_json::from_value(value).map_err(|error| error.to_string()))
        .map_err(|error| format!("invalid workflow: {error}"))
}
