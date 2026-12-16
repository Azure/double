//! Times the store's operations on 1,000 entries of 1 KiB, the size the state-store design
//! records its budgets for, as part of `cargo xtask bench`.
//!
//! Each sample reloads every entry, then times one put, one get, a snapshot, a restore after
//! one write, and a reset. Each timing is one `<name>\t<nanoseconds>` line on standard output,
//! which the task summarizes. The first argument that is a number sets the sample count;
//! `cargo bench` adds its own `--bench` argument, which is skipped.

use std::env;
use std::error::Error;
use std::hint::black_box;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use azure_double_state::{Precondition, Store};

const ENTRIES: usize = 1_000;
const VALUE_BYTES: usize = 1_024;
const DEFAULT_SAMPLES: usize = 100;

fn main() -> Result<(), Box<dyn Error>> {
    let samples = env::args()
        .skip(1)
        .find_map(|arg| arg.parse().ok())
        .unwrap_or(DEFAULT_SAMPLES);
    let keys: Vec<String> = (0..ENTRIES).map(key).collect();
    let store = Store::new();
    let mut out = io::stdout().lock();
    for _ in 0..samples {
        load(&store, &keys)?;
        let value = vec![1; VALUE_BYTES];
        let (put, elapsed) = time(|| store.put(&keys[0], value, Precondition::None));
        put?;
        writeln!(out, "store: put\t{}", elapsed.as_nanos())?;
        let (_, elapsed) = time(|| store.get(&keys[ENTRIES / 2]));
        writeln!(out, "store: get\t{}", elapsed.as_nanos())?;
        let (snapshot, elapsed) = time(|| store.snapshot());
        writeln!(out, "store: snapshot\t{}", elapsed.as_nanos())?;
        store.put(&keys[1], vec![2; VALUE_BYTES], Precondition::None)?;
        let (restored, elapsed) = time(|| store.restore(&snapshot));
        restored?;
        writeln!(
            out,
            "store: restore after one write\t{}",
            elapsed.as_nanos()
        )?;
        // A live snapshot keeps the map, so reset would free no entry.
        drop(snapshot);
        let ((), elapsed) = time(|| store.reset());
        writeln!(out, "store: reset\t{}", elapsed.as_nanos())?;
    }
    Ok(())
}

/// An Azure Resource Manager resource ID, the kind of key the store holds.
fn key(index: usize) -> String {
    format!(
        "/subscriptions/00000000-0000-4000-8000-000000000000/resourceGroups/bench/providers/Microsoft.KeyVault/vaults/vault-{index}"
    )
}

fn load(store: &Store<Vec<u8>>, keys: &[String]) -> Result<(), Box<dyn Error>> {
    for key in keys {
        store.put(key, vec![0; VALUE_BYTES], Precondition::None)?;
    }
    Ok(())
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
