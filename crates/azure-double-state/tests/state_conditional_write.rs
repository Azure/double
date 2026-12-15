//! Conditional writes: a write whose precondition fails returns an error and leaves the store
//! unchanged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use azure_double_state::{
    ForeignSnapshot, Precondition, PreconditionFailed, Snapshot, Store, Version,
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
