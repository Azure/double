use crate::{Result, feedback::Source, git};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub(crate) struct Record {
    pub repo: PathBuf,
    pub base: String,
    pub source: Source,
    pub layers: BTreeMap<String, Layer>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Layer {
    pub parent: String,
    pub scope: String,
    pub pr: Option<u64>,
    pub published: Option<String>,
    pub handoff: Option<Handoff>,
    pub opening: Option<(String, String)>,
    pub check: Option<(String, Vec<String>)>,
    pub feedback: BTreeMap<String, Observation>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Handoff {
    pub base: String,
    pub head: String,
    pub lease: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Observation {
    pub revision: u64,
    pub item: Value,
    pub observed_head: String,
    pub decision: Option<Decision>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Decision {
    pub head: String,
    pub outcome: String,
    pub reason: String,
}

impl Record {
    pub(crate) fn save(&self, dir: &Path) -> Result<()> {
        let staging = dir.join("delivery.next");
        let mut file = File::create_new(&staging)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(staging, dir.join("delivery.json"))?;
        Ok(())
    }

    pub(crate) fn chain<'a>(&'a self, mut name: &'a str) -> Result<Vec<String>> {
        let mut result = Vec::new();
        loop {
            let layer = self.layers.get(name).ok_or("unknown layer")?;
            result.push(name.to_owned());
            if layer.parent == self.base {
                break;
            }
            name = &layer.parent;
        }
        result.reverse();
        Ok(result)
    }

    pub(crate) fn poll(&mut self, dir: &Path, name: &str) -> Result<()> {
        let chain = self.chain(name)?;
        let mut sources = BTreeMap::new();
        for ancestor in chain {
            if let Some(pr) = self.layers[&ancestor].pr {
                sources.insert(ancestor, self.source.items(pr)?);
            }
        }
        for key in self.layers.keys().cloned().collect::<Vec<_>>() {
            let ancestors = self.chain(&key)?;
            let layer = self.layers.get_mut(&key).ok_or("unknown layer")?;
            let changed: Vec<_> = ancestors
                .iter()
                .filter_map(|a| sources.get(a))
                .flatten()
                .filter(|(id, item)| {
                    layer
                        .feedback
                        .get(*id)
                        .is_none_or(|entry| entry.item != **item)
                })
                .collect();
            if changed.is_empty() {
                continue;
            }
            let sha = head(&dir.join(&key), &key)?;
            for (id, item) in changed {
                let revision = layer.feedback.get(id).map_or(1, |entry| entry.revision + 1);
                layer.feedback.insert(
                    id.clone(),
                    Observation {
                        revision,
                        item: item.clone(),
                        observed_head: sha.clone(),
                        decision: None,
                    },
                );
            }
        }
        self.save(dir)
    }
}

pub(crate) fn head(tree: &Path, branch: &str) -> Result<String> {
    if git(tree, &["symbolic-ref", "--short", "HEAD"])? != branch {
        return Err("worktree branch changed".into());
    }
    git(tree, &["rev-parse", "HEAD"])
}
