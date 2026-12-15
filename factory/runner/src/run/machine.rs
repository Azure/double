//! Starting a run and changing its inputs. Each change is a new version of the run record.
use super::record::{Record, Store};
use crate::schema::{workflow::Workflow, yaml};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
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
        let text = fs::read_to_string(definition)
            .map_err(|error| format!("cannot read the workflow: {error}"))?;
        let folder = definition.parent().unwrap_or_else(|| Path::new("."));
        crate::validate::validate_text(&text, folder).map_err(|findings| findings.join("\n"))?;
        if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || id.is_empty() {
            return Err(format!(
                "run ID `{id}` must use only ASCII letters, digits, or hyphens"
            ));
        }
        let resolved = resolve(state)?;
        if let Some(tree) = resolved.ancestors().find(|dir| dir.join(".git").exists()) {
            return Err(format!(
                "the state directory is inside the Git working tree `{}`; keep run records outside the repository",
                tree.display()
            ));
        }
        let workflow = parse(&text)?;
        // Every input is checked and read before the run directory exists, so a mistake in
        // the command line leaves nothing behind.
        let supplied = inputs
            .iter()
            .map(|(name, file)| Ok((name, read_input(&workflow, name, file)?)))
            .collect::<Result<Vec<_>, String>>()?;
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
        for (name, bytes) in supplied {
            run.retain_input(name, &bytes)?;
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
        let bytes = read_input(&self.workflow, name, file)?;
        if !self.retain_input(name, &bytes)? {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Retains a new version of an input when its contents differ from the latest version.
    fn retain_input(&mut self, name: &str, bytes: &[u8]) -> Result<bool, String> {
        let latest = self.record.inputs.get(name).copied();
        if let Some(version) = latest {
            let cited = format!("runs/{}/inputs/{name}/{version}", self.record.run);
            if fs::read(self.store.path(&cited)).is_ok_and(|retained| retained == bytes) {
                return Ok(false);
            }
        }
        let first = latest.map_or(1, |version| version + 1);
        let version = self.store.retain_input(name, first, bytes)?;
        self.record.inputs.insert(name.to_owned(), version);
        Ok(true)
    }
}

/// Reads an input file after checking that the workflow defines the input.
fn read_input(workflow: &Workflow, name: &str, file: &Path) -> Result<Vec<u8>, String> {
    if !workflow.inputs.iter().any(|input| input == name) {
        return Err(format!(
            "`{name}` is not an input of workflow `{}`",
            workflow.name
        ));
    }
    fs::read(file).map_err(|error| format!("cannot read input `{name}`: {error}"))
}

/// Makes `path` absolute and resolves `..` and symbolic links in the part of it that exists.
/// The part that doesn't exist yet can't contain a link, so it is resolved by its names.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Prefix(_) | Component::RootDir => resolved.push(component),
            Component::Normal(name) => {
                resolved.push(name);
                if let Ok(real) = fs::canonicalize(&resolved) {
                    resolved = real;
                }
            }
        }
    }
    Ok(resolved)
}

fn parse(text: &str) -> Result<Workflow, String> {
    yaml::parse(text)
        .and_then(|value| serde_json::from_value(value).map_err(|error| error.to_string()))
        .map_err(|error| format!("invalid workflow: {error}"))
}
