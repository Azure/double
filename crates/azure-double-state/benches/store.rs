//! Times the store's operations on 1,000 entries of 1 KiB, as part of `cargo xtask bench`.
//! `--entries` sets another number of entries, above 0.
//!
//! The benchmark uses one store for the whole run. Each sample loads every entry into it, then
//! times one put, one get, a snapshot, a restore after one write, and a reset. Outside the
//! timed intervals, it checks the result of each: the put stored its value at the version it
//! returned, the get returned the middle key's loaded value, or the value the put wrote when
//! there is one entry, the snapshot holds every entry with its value, the write before the
//! restore changed its entry, the restore brought that entry back, and the reset left no entry.
//! A failed check ends the benchmark with an error before it prints that sample's timings.
//!
//! Each timing is one `<name>\t<nanoseconds>` line on standard output, which the task
//! summarizes. The first argument that is a number, and doesn't follow `--entries`, sets the
//! sample count; `cargo bench` adds its own `--bench` argument, which is skipped. `--omit load`,
//! `--omit put`, `--omit restore`, or `--omit reset` leaves out that operation, so the check after
//! it fails. The task's tests use it to show that a failed check ends the benchmark with an
//! error.

use std::env;
use std::error::Error;
use std::hint::black_box;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use azure_double_state::{Precondition, Store, Version, Versioned};

const ENTRIES: usize = 1_000;
const VALUE_BYTES: usize = 1_024;
const DEFAULT_SAMPLES: usize = 100;
const ROWS: [&str; 5] = [
    "store: put",
    "store: get",
    "store: snapshot",
    "store: restore after one write",
    "store: reset",
];

/// The store, its keys, and the operation that `--omit` leaves out, if any.
struct Fixture<'a> {
    store: Store<Vec<u8>>,
    keys: Vec<String>,
    omitted: Option<&'a str>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let value_of = |option: &str| {
        args.windows(2)
            .find(|pair| pair[0] == option)
            .map(|pair| pair[1].as_str())
    };
    let samples = args
        .iter()
        .enumerate()
        .filter(|&(index, _)| index == 0 || args[index - 1] != "--entries")
        .find_map(|(_, arg)| arg.parse().ok())
        .unwrap_or(DEFAULT_SAMPLES);
    let entries = match args.iter().position(|arg| arg == "--entries") {
        None => ENTRIES,
        Some(index) => args
            .get(index + 1)
            .ok_or("--entries takes a number above 0")?
            .parse()?,
    };
    if entries == 0 {
        return Err("--entries takes a number above 0".into());
    }
    let fixture = Fixture {
        store: Store::new(),
        keys: (0..entries).map(key).collect(),
        omitted: value_of("--omit"),
    };
    let mut out = io::stdout().lock();
    for _ in 0..samples {
        for (name, elapsed) in ROWS.into_iter().zip(fixture.sample()?) {
            writeln!(out, "{name}\t{}", elapsed.as_nanos())?;
        }
    }
    Ok(())
}

impl Fixture<'_> {
    fn runs(&self, operation: &str) -> bool {
        self.omitted != Some(operation)
    }

    /// Takes one sample and returns the time of each operation in the order of `ROWS`.
    fn sample(&self) -> Result<[Duration; 5], Box<dyn Error>> {
        let (store, keys) = (&self.store, &self.keys);
        let loaded = vec![0; VALUE_BYTES];
        let written = vec![1; VALUE_BYTES];
        let changed = vec![2; VALUE_BYTES];
        for key in keys.iter().filter(|_| self.runs("load")) {
            store.put(key, loaded.clone(), Precondition::None)?;
        }
        let (version, put_time) = if self.runs("put") {
            let value = written.clone();
            let (put, elapsed) = time(|| store.put(&keys[0], value, Precondition::None));
            (Some(put?), elapsed)
        } else {
            (None, Duration::ZERO)
        };
        check(store.get(&keys[0]), &written, version, "the put")?;
        // What a snapshot taken after the put holds under `keys[index]`.
        let after_put = |index| if index == 0 { &written } else { &loaded };
        let middle = keys.len() / 2;
        let (read, get_time) = time(|| store.get(&keys[middle]));
        check(read, after_put(middle), None, "the get")?;
        let (snapshot, snapshot_time) = time(|| store.snapshot());
        let holds_fixture = snapshot.len() == keys.len()
            && keys.iter().enumerate().all(|(index, key)| {
                snapshot
                    .get(key)
                    .is_some_and(|entry| *entry.value == *after_put(index))
            });
        if !holds_fixture {
            return Err("the snapshot holds other entries than the store".into());
        }
        // The second entry, or the only one.
        let rewritten = 1 % keys.len();
        store.put(&keys[rewritten], changed.clone(), Precondition::None)?;
        check(
            store.get(&keys[rewritten]),
            &changed,
            None,
            "the write before the restore",
        )?;
        let (restored, restore_time) = if self.runs("restore") {
            time(|| store.restore(&snapshot))
        } else {
            (Ok(()), Duration::ZERO)
        };
        restored?;
        check(
            store.get(&keys[rewritten]),
            after_put(rewritten),
            None,
            "the restore",
        )?;
        // A live snapshot keeps the map, so reset would free no entry.
        drop(snapshot);
        let ((), reset_time) = if self.runs("reset") {
            time(|| store.reset())
        } else {
            ((), Duration::ZERO)
        };
        if !store.snapshot().is_empty() {
            return Err("the reset left entries in the store".into());
        }
        Ok([put_time, get_time, snapshot_time, restore_time, reset_time])
    }
}

/// An Azure Resource Manager resource ID, the kind of key the store holds.
fn key(index: usize) -> String {
    format!(
        "/subscriptions/00000000-0000-4000-8000-000000000000/resourceGroups/bench/providers/Microsoft.KeyVault/vaults/vault-{index}"
    )
}

/// Fails unless `operation` left `expected` in the entry it read, at `version` when one is
/// given.
fn check(
    entry: Option<Versioned<Vec<u8>>>,
    expected: &[u8],
    version: Option<Version>,
    operation: &str,
) -> Result<(), Box<dyn Error>> {
    match entry {
        Some(entry) if *entry.value != expected => {
            Err(format!("{operation} left another value in the entry").into())
        }
        Some(entry) if version.is_some_and(|version| version != entry.version) => {
            Err(format!("{operation} left another version in the entry").into())
        }
        Some(_) => Ok(()),
        None => Err(format!("{operation} left no entry").into()),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "A benchmark measures real elapsed time, which no injected clock models."
)]
fn time<T>(operation: impl FnOnce() -> T) -> (T, Duration) {
    let started = Instant::now();
    let result = black_box(operation());
    (result, started.elapsed())
}
