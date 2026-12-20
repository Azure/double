//! A plain-Rust reference model of the state store, and the operations both run.

use std::collections::BTreeMap;

use azure_double_state::{Precondition, PreconditionFailed, PutRefused, Snapshot, Store, Version};

/// One operation on a store. A restore names a saved snapshot by the order of its save.
#[derive(Clone, Debug)]
pub enum Op {
    Get(&'static str),
    Put(&'static str, u8, Precondition),
    /// Refuse the write with the last key's version if that key is present.
    PutChecked(&'static str, u8, Precondition, &'static str),
    Delete(&'static str, Precondition),
    List,
    Save,
    Restore(usize),
    Reset,
}

/// What an operation returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Got(Option<(u8, Version)>),
    Put(Result<Version, PreconditionFailed>),
    PutChecked(Result<Version, PutRefused<Version>>),
    Deleted(Result<bool, PreconditionFailed>),
    Listed(Vec<(String, u8, Version)>),
    /// The keys, values, and versions in the snapshot a save took.
    Saved(Vec<(String, u8, Version)>),
    Done,
}

type Entries = BTreeMap<&'static str, (u8, Version)>;

/// The expected behavior: one map, a list of saved maps, and a count of issued versions.
#[derive(Clone, Debug, Default)]
pub struct Model {
    entries: Entries,
    saved: Vec<Entries>,
    issued: u64,
}

impl Model {
    pub fn apply(&mut self, op: &Op) -> Outcome {
        match *op {
            Op::Get(key) => Outcome::Got(self.entries.get(key).copied()),
            Op::Put(key, value, precondition) => Outcome::Put(
                self.check(key, precondition)
                    .map(|()| self.write(key, value)),
            ),
            Op::PutChecked(key, value, precondition, other) => {
                let result = match (self.check(key, precondition), self.entries.get(other)) {
                    (Err(failed), _) => Err(PutRefused::Precondition(failed)),
                    (Ok(()), Some(&(_, version))) => Err(PutRefused::Check(version)),
                    (Ok(()), None) => Ok(self.write(key, value)),
                };
                Outcome::PutChecked(result)
            }
            Op::Delete(key, precondition) => Outcome::Deleted(
                self.check(key, precondition)
                    .map(|()| self.entries.remove(key).is_some()),
            ),
            Op::List => Outcome::Listed(self.listing()),
            Op::Save => {
                self.saved.push(self.entries.clone());
                Outcome::Saved(self.listing())
            }
            Op::Restore(index) => {
                self.entries = self.saved[index].clone();
                Outcome::Done
            }
            Op::Reset => {
                self.entries.clear();
                Outcome::Done
            }
        }
    }

    fn write(&mut self, key: &'static str, value: u8) -> Version {
        self.issued += 1;
        let version = Version::new(self.issued);
        self.entries.insert(key, (value, version));
        version
    }

    fn listing(&self) -> Vec<(String, u8, Version)> {
        self.entries
            .iter()
            .map(|(key, &(value, version))| ((*key).to_owned(), value, version))
            .collect()
    }

    fn check(&self, key: &str, precondition: Precondition) -> Result<(), PreconditionFailed> {
        let current = self.entries.get(key).map(|&(_, version)| version);
        let holds = match precondition {
            Precondition::None => true,
            Precondition::Absent => current.is_none(),
            Precondition::Exists => current.is_some(),
            Precondition::Matches(expected) => current == Some(expected),
        };
        if holds {
            Ok(())
        } else {
            Err(PreconditionFailed { current })
        }
    }
}

/// Runs `op` on the store. `saved` holds the snapshots that `Op::Save` takes, in order.
pub fn execute(store: &Store<u8>, saved: &mut Vec<Snapshot<u8>>, op: &Op) -> Outcome {
    match *op {
        Op::Get(key) => Outcome::Got(store.get(key).map(|entry| (*entry.value, entry.version))),
        Op::Put(key, value, precondition) => Outcome::Put(store.put(key, value, precondition)),
        Op::PutChecked(key, value, precondition, other) => {
            Outcome::PutChecked(store.put_checked(key, value, precondition, |snapshot| {
                match snapshot.get(other) {
                    Some(entry) => Err(entry.version),
                    None => Ok(()),
                }
            }))
        }
        Op::Delete(key, precondition) => Outcome::Deleted(store.delete(key, precondition)),
        Op::List => Outcome::Listed(listing(&store.snapshot())),
        Op::Save => {
            let snapshot = store.snapshot();
            let outcome = Outcome::Saved(listing(&snapshot));
            saved.push(snapshot);
            outcome
        }
        Op::Restore(index) => {
            store
                .restore(&saved[index])
                .expect("the store took every saved snapshot");
            Outcome::Done
        }
        Op::Reset => {
            store.reset();
            Outcome::Done
        }
    }
}

/// The keys, values, and versions in `snapshot`, in key order.
fn listing(snapshot: &Snapshot<u8>) -> Vec<(String, u8, Version)> {
    snapshot
        .iter()
        .map(|(key, entry)| (key.to_owned(), *entry.value, entry.version))
        .collect()
}
