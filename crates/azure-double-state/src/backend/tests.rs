//! The backend contract, run against each backend. Each generic function is what every backend
//! does, whatever keeps its entries, and takes a function that makes an empty one.

use std::sync::Arc;

use super::{Backend, Change, Entries, Memory, Revision};
use crate::{Version, Versioned};

#[test]
fn memory_get_returns_the_committed_entry() {
    get_returns_the_committed_entry(Memory::default);
}

#[test]
fn memory_commit_requires_the_current_revision() {
    commit_requires_the_current_revision(Memory::default);
}

#[test]
fn memory_sequence_is_the_newest_version() {
    sequence_is_the_newest_version(Memory::default);
}

#[test]
fn memory_snapshot_keeps_its_entries_and_sequence() {
    snapshot_keeps_its_entries_and_sequence(Memory::default);
}

#[test]
fn memory_iter_reads_the_keys_in_order() {
    iter_reads_the_keys_in_order(Memory::default);
}

fn put(sequence: u64, key: &str, value: u32) -> Change<u32> {
    Change::Put {
        key: Arc::from(key),
        entry: Versioned {
            value: Arc::new(value),
            version: Version::new(sequence),
        },
    }
}

fn delete(key: &str) -> Change<u32> {
    Change::Delete {
        key: Arc::from(key),
    }
}

/// Commits `change` over the current revision.
fn commit(backend: &impl Backend<u32>, change: Change<u32>) {
    assert!(backend.commit(&backend.snapshot(), change));
}

fn contents(revision: &Revision<u32>) -> Vec<(String, u32, u64)> {
    revision
        .entries()
        .iter()
        .map(|(key, entry)| (key.to_owned(), *entry.value, entry.version.get()))
        .collect()
}

fn entry(key: &str, value: u32, version: u64) -> (String, u32, u64) {
    (key.to_owned(), value, version)
}

fn get_returns_the_committed_entry<B: Backend<u32>>(new: impl Fn() -> B) {
    let backend = new();
    assert!(backend.get("a").is_none());
    let value = Arc::new(7);
    commit(
        &backend,
        Change::Put {
            key: Arc::from("a"),
            entry: Versioned {
                value: Arc::clone(&value),
                version: Version::new(1),
            },
        },
    );

    let found = backend.get("a").expect("the entry was committed");
    assert_eq!((*found.value, found.version), (7, Version::new(1)));
    assert!(Arc::ptr_eq(&found.value, &value));
    let revision = backend.snapshot();
    let held = revision
        .entries()
        .get("a")
        .expect("the entry was committed");
    assert!(Arc::ptr_eq(&held.value, &value));
    assert!(backend.get("b").is_none());

    commit(&backend, delete("a"));
    assert!(backend.get("a").is_none());
}

fn commit_requires_the_current_revision<B: Backend<u32>>(new: impl Fn() -> B) {
    let backend = new();
    let empty = backend.snapshot();
    commit(&backend, put(1, "a", 1));

    for change in [
        put(1, "b", 2),
        delete("a"),
        Change::Replace {
            entries: Arc::default(),
        },
    ] {
        assert!(!backend.commit(&empty, change));
        assert_eq!(contents(&backend.snapshot()), [entry("a", 1, 1)]);
        assert_eq!(backend.snapshot().sequence(), 1);
    }

    // A revision with the same entries as an earlier one is still a later revision.
    let stale = backend.snapshot();
    let kept = Arc::clone(stale.entries());
    commit(&backend, Change::Replace { entries: kept });
    assert!(!backend.commit(&stale, delete("a")));
    assert_eq!(contents(&backend.snapshot()), [entry("a", 1, 1)]);
}

fn sequence_is_the_newest_version<B: Backend<u32>>(new: impl Fn() -> B) {
    let backend = new();
    assert_eq!(backend.snapshot().sequence(), 0);
    commit(&backend, put(1, "a", 1));
    commit(&backend, put(2, "a", 2));
    assert_eq!(backend.snapshot().sequence(), 2);

    commit(&backend, delete("a"));
    assert_eq!(backend.snapshot().sequence(), 2);
    let none: Arc<Entries<u32>> = Arc::default();
    commit(&backend, Change::Replace { entries: none });
    assert_eq!(backend.snapshot().sequence(), 2);
}

fn snapshot_keeps_its_entries_and_sequence<B: Backend<u32>>(new: impl Fn() -> B) {
    let backend = new();
    commit(&backend, put(1, "a", 1));
    commit(&backend, put(2, "b", 2));
    let held = backend.snapshot();

    commit(&backend, put(3, "a", 3));
    commit(&backend, delete("b"));
    assert_eq!(contents(&held), [entry("a", 1, 1), entry("b", 2, 2)]);
    assert_eq!(held.sequence(), 2);
    assert_eq!(contents(&backend.snapshot()), [entry("a", 3, 3)]);

    // Replacing with a held revision's entries brings them back at their versions.
    let entries = Arc::clone(held.entries());
    commit(&backend, Change::Replace { entries });
    assert_eq!(contents(&backend.snapshot()), contents(&held));
    assert_eq!(backend.snapshot().sequence(), 3);
}

fn iter_reads_the_keys_in_order<B: Backend<u32>>(new: impl Fn() -> B) {
    let backend = new();
    // Enough keys to fill several nodes of a map, written out of order.
    for (sequence, index) in (1..).zip((0..500).map(|step| step * 7 % 500)) {
        commit(&backend, put(sequence, &format!("k{index:03}"), index));
    }

    let read: Vec<(String, u32)> = backend
        .snapshot()
        .entries()
        .iter()
        .map(|(key, entry)| (key.to_owned(), *entry.value))
        .collect();
    let expected: Vec<(String, u32)> = (0..500)
        .map(|index| (format!("k{index:03}"), index))
        .collect();
    assert_eq!(read, expected);
}
