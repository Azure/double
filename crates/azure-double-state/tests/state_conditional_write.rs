//! Conditional writes: a write whose precondition fails returns an error and leaves the store
//! unchanged.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use azure_double_state::{
    ForeignSnapshot, Precondition, PreconditionFailed, PutRefused, Snapshot, Store, Version,
};

fn entries(snapshot: &Snapshot<&'static str>) -> Vec<(String, &'static str, Version)> {
    snapshot
        .iter()
        .map(|(key, entry)| (key.to_owned(), *entry.value, entry.version))
        .collect()
}

fn read(store: &Store<&'static str>, key: &str) -> Option<(&'static str, Version)> {
    store.get(key).map(|entry| (*entry.value, entry.version))
}

#[test]
fn stale_version_fails_and_leaves_state_unchanged() {
    let store = Store::new();
    let first = store.put("account", "first", Precondition::None).unwrap();
    let second = store
        .put("account", "second", Precondition::Matches(first))
        .unwrap();
    let last = store.put("other", "other", Precondition::None).unwrap();
    let before = entries(&store.snapshot());

    let stale_put = store.put("account", "stale", Precondition::Matches(first));
    let stale_delete = store.delete("account", Precondition::Matches(first));

    let failed = Err(PreconditionFailed {
        current: Some(second),
    });
    assert_eq!(stale_put, failed);
    assert_eq!(stale_delete, failed.map(|_| true));
    assert_eq!(entries(&store.snapshot()), before);
    let next = store.put("account", "next", Precondition::Matches(second));
    assert_eq!(next, Ok(Version::new(last.get() + 1)));
}

#[test]
fn matching_version_writes_and_issues_a_new_version() {
    let store = Store::new();
    let first = store.put("account", "first", Precondition::None).unwrap();

    let second = store
        .put("account", "second", Precondition::Matches(first))
        .unwrap();
    assert!(second > first);
    assert_eq!(read(&store, "account"), Some(("second", second)));

    assert_eq!(
        store.delete("account", Precondition::Matches(second)),
        Ok(true)
    );
    assert_eq!(read(&store, "account"), None);
}

#[test]
fn absent_precondition_fails_when_the_entry_exists() {
    let store = Store::new();
    let created = store
        .put("account", "created", Precondition::Absent)
        .unwrap();

    let again = store.put("account", "again", Precondition::Absent);

    assert_eq!(
        again,
        Err(PreconditionFailed {
            current: Some(created)
        })
    );
    assert_eq!(read(&store, "account"), Some(("created", created)));
}

#[test]
fn exists_and_matches_fail_when_the_entry_is_absent() {
    let store = Store::new();
    let failed = PreconditionFailed { current: None };

    assert_eq!(
        store.put("account", "value", Precondition::Exists),
        Err(failed)
    );
    assert_eq!(
        store.put("account", "value", Precondition::Matches(Version::new(1))),
        Err(failed)
    );
    assert_eq!(store.delete("account", Precondition::Exists), Err(failed));
    assert!(store.snapshot().is_empty());
    assert_eq!(store.delete("account", Precondition::None), Ok(false));
}

#[test]
fn version_discarded_by_a_restore_never_matches_a_later_write() {
    let store = Store::new();
    let saved = store.put("account", "saved", Precondition::None).unwrap();
    let snapshot = store.snapshot();
    let discarded = store
        .put("account", "discarded", Precondition::Matches(saved))
        .unwrap();

    store.restore(&snapshot).unwrap();
    assert_eq!(read(&store, "account"), Some(("saved", saved)));
    let rewritten = store
        .put("account", "rewritten", Precondition::None)
        .unwrap();

    assert_ne!(rewritten, discarded);
    let stale = store.put("account", "stale", Precondition::Matches(discarded));
    assert_eq!(
        stale,
        Err(PreconditionFailed {
            current: Some(rewritten)
        })
    );

    store.reset();
    let recreated = store
        .put("account", "recreated", Precondition::None)
        .unwrap();
    assert!(recreated > rewritten);
}

#[test]
fn saved_version_matches_immediately_after_restore() {
    let store = Store::new();
    let saved = store.put("account", "saved", Precondition::None).unwrap();
    let snapshot = store.snapshot();
    let discarded = store
        .put("account", "discarded", Precondition::Matches(saved))
        .unwrap();

    store.restore(&snapshot).unwrap();

    assert_eq!(
        store.put("account", "late", Precondition::Matches(discarded)),
        Err(PreconditionFailed {
            current: Some(saved)
        })
    );
    assert_eq!(
        store.put("account", "kept", Precondition::Matches(saved)),
        Ok(Version::new(discarded.get() + 1))
    );
}

#[test]
fn store_rejects_a_snapshot_of_another_store() {
    let source = Store::new();
    let first = source.put("account", "first", Precondition::None).unwrap();
    source
        .put("account", "second", Precondition::Matches(first))
        .unwrap();
    let foreign = source.snapshot();
    let store = Store::new();
    let kept = store.put("account", "kept", Precondition::None).unwrap();
    let before = entries(&store.snapshot());

    assert_eq!(store.restore(&foreign), Err(ForeignSnapshot));

    assert_eq!(entries(&store.snapshot()), before);
    assert_eq!(
        store.put("account", "next", Precondition::Matches(kept)),
        Ok(Version::new(kept.get() + 1))
    );
}

#[test]
fn concurrent_writers_with_one_version_have_one_winner() {
    let store = Store::new();
    let base = store.put("account", 0, Precondition::None).unwrap();
    let start = AtomicBool::new(false);

    let results: Vec<_> = thread::scope(|scope| {
        let writers: Vec<_> = (1..=8)
            .map(|writer| {
                let (store, start) = (&store, &start);
                scope.spawn(move || {
                    while !start.load(Ordering::Acquire) {
                        std::hint::spin_loop();
                    }
                    store.put("account", writer, Precondition::Matches(base))
                })
            })
            .collect();
        start.store(true, Ordering::Release);
        writers
            .into_iter()
            .map(|writer| writer.join().unwrap())
            .collect()
    });

    let winners: Vec<_> = results.iter().copied().filter_map(Result::ok).collect();
    assert_eq!(winners.len(), 1, "{results:?}");
    let failed = PreconditionFailed {
        current: Some(winners[0]),
    };
    assert!(
        results
            .iter()
            .copied()
            .filter_map(Result::err)
            .all(|error| error == failed)
    );
    assert_eq!(
        store.get("account").map(|entry| entry.version),
        Some(winners[0])
    );
}

/// A check that refuses the entries a write would replace stores nothing and uses no version.
#[test]
fn a_refused_check_stores_nothing() {
    let store = Store::new();
    let first = store.put("a", "first", Precondition::None).unwrap();
    let before = entries(&store.snapshot());

    let refused = store.put_checked("b", "second", Precondition::Absent, |current| match current
        .get("a")
    {
        Some(entry) => Err(*entry.value),
        None => Ok(()),
    });

    assert_eq!(refused, Err(PutRefused::Check("first")));
    assert_eq!(entries(&store.snapshot()), before);
    let next = store.put("c", "third", Precondition::None);
    assert_eq!(next, Ok(Version::new(first.get() + 1)));
}

/// The precondition is checked first, and a check that passes stores the value like a put.
#[test]
fn a_checked_put_keeps_the_precondition() {
    let store = Store::new();
    let first = store.put("a", "first", Precondition::None).unwrap();
    let stale = store.put_checked::<()>("a", "stale", Precondition::Absent, |_| {
        panic!("the check ran despite a failed precondition")
    });
    assert_eq!(
        stale,
        Err(PutRefused::Precondition(PreconditionFailed {
            current: Some(first)
        }))
    );

    let stored = store
        .put_checked("a", "second", Precondition::Matches(first), |current| {
            assert_eq!(current.get("a").map(|entry| *entry.value), Some("first"));
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(read(&store, "a"), Some(("second", stored)));
}

/// Enough entries that the map has many nodes: each snapshot keeps its entries, in key order,
/// while later writes and deletes change the store.
#[test]
fn snapshots_of_many_entries_keep_their_order_and_contents() {
    const COUNT: usize = 1_000;
    let store = Store::new();
    let mut model = BTreeMap::new();
    let mut saved = Vec::new();
    // 7 and COUNT have no common factor, so the steps visit every key out of order.
    let keys: Vec<String> = (0..COUNT)
        .map(|step| format!("key-{:04}", step * 7 % COUNT))
        .collect();

    let expected = |model: &BTreeMap<String, (&'static str, Version)>| {
        model
            .iter()
            .map(|(key, &(value, version))| (key.clone(), value, version))
            .collect::<Vec<_>>()
    };
    let save = |model: &BTreeMap<_, _>| (store.snapshot(), expected(model));

    for key in &keys {
        let version = store.put(key, "first", Precondition::Absent).unwrap();
        model.insert(key.clone(), ("first", version));
    }
    saved.push(save(&model));
    for key in keys.iter().step_by(2) {
        let version = store.put(key, "second", Precondition::Exists).unwrap();
        model.insert(key.clone(), ("second", version));
    }
    saved.push(save(&model));
    for key in keys.iter().step_by(3) {
        assert_eq!(store.delete(key, Precondition::Exists), Ok(true));
        model.remove(key);
    }
    saved.push(save(&model));

    for (snapshot, contents) in &saved {
        assert_eq!(snapshot.len(), contents.len());
        assert_eq!(&entries(snapshot), contents);
        for (key, value, version) in contents {
            let entry = snapshot.get(key).expect("the snapshot keeps the entry");
            assert_eq!((*entry.value, entry.version), (*value, *version));
        }
    }
    for key in &keys {
        assert_eq!(read(&store, key), model.get(key).copied());
    }
    let (first, contents) = &saved[0];
    store.restore(first).unwrap();
    assert_eq!(&entries(&store.snapshot()), contents);
}

/// Writers to different keys whose checks refuse any other key: the check runs again on the
/// state each retry replaces, so exactly one writer stores its entry.
#[test]
fn concurrent_checked_writers_to_different_keys_have_one_winner() {
    let store = Store::new();
    let start = AtomicBool::new(false);
    let keys = ["a", "b", "c", "d", "e", "f", "g", "h"];

    let results: Vec<_> = thread::scope(|scope| {
        let writers: Vec<_> = keys
            .iter()
            .map(|key| {
                let (store, start) = (&store, &start);
                scope.spawn(move || {
                    while !start.load(Ordering::Acquire) {
                        std::hint::spin_loop();
                    }
                    store.put_checked(key, *key, Precondition::Absent, |current| {
                        match current.iter().next() {
                            Some((other, _)) => Err(other.to_owned()),
                            None => Ok(()),
                        }
                    })
                })
            })
            .collect();
        start.store(true, Ordering::Release);
        writers
            .into_iter()
            .map(|writer| writer.join().unwrap())
            .collect()
    });

    let snapshot = store.snapshot();
    assert_eq!(snapshot.len(), 1, "{results:?}");
    let (winner, _) = snapshot.iter().next().unwrap();
    for (key, result) in keys.iter().zip(&results) {
        if *key == winner {
            assert!(result.is_ok(), "{results:?}");
        } else {
            assert_eq!(result, &Err(PutRefused::Check(winner.to_owned())));
        }
    }
}
