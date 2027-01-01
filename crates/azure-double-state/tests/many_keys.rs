//! Generated operation sequences over thousands of keys compare the store with a plain
//! `BTreeMap`. A node of the store's map holds 64 entries. Each sequence grows the store to many
//! nodes and shrinks it with mostly removals, twice, so the map splits, merges and rebalances its
//! nodes.
//!
//! Each case generates its operations from its own seed, and a failure reports that seed and the
//! step that failed. The sequences are too long to reduce, so a failure isn't shrunk. The seeds
//! are fixed unless `PROPTEST_RNG_SEED` sets another. Failures aren't saved to a file.

use std::collections::BTreeMap;

use azure_double_state::{Precondition, Snapshot, Store, Version};
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::strategy::{Union, ValueTree};
use proptest::test_runner::{RngAlgorithm, RngSeed, TestRng, TestRunner};

/// The number of distinct keys.
const KEYS: u16 = 20_000;
/// A growing phase ends when the store holds more entries than this, many full nodes of 64.
const MANY: usize = 1_000;
/// A shrinking phase ends when the store holds fewer entries than this.
const FEW: usize = 100;
/// The rounds of growing and shrinking in each sequence.
const ROUNDS: usize = 2;
/// The most operations in one phase. A phase this long fails the test, because it didn't reach
/// its limit.
const PHASE_OPS: usize = 10_000;
/// The most snapshots a sequence keeps. A later save drops the oldest, after checking it.
const SAVED: usize = 4;
const SEED: u64 = 0x5EED_0002;

#[derive(Clone, Copy, Debug)]
enum Op {
    /// Inserts the key or updates it.
    Put(u16, u32),
    /// Removes the stored key at this index in key order.
    RemoveStored(Index),
    /// Removes the key, which may be absent.
    Remove(u16),
    Get(u16),
    /// Saves a snapshot.
    Save,
    /// Restores the latest saved snapshot.
    Restore,
}

type Model = BTreeMap<String, (u32, Version)>;

fn key(number: u16) -> String {
    format!("key-{number:05}")
}

/// An operation that tends to grow the store when `grow` is set, and to shrink it otherwise. Only
/// a growing phase restores a snapshot, because a restore puts back entries that a shrinking phase
/// removed.
fn operation(grow: bool) -> impl Strategy<Value = Op> {
    let (put, remove, restore) = if grow { (140, 12, 1) } else { (8, 160, 0) };
    let mut ops = vec![
        (
            put,
            (0..KEYS, any::<u32>())
                .prop_map(|(key, value)| Op::Put(key, value))
                .boxed(),
        ),
        (remove, any::<Index>().prop_map(Op::RemoveStored).boxed()),
        (8, (0..KEYS).prop_map(Op::Remove).boxed()),
        (16, (0..KEYS).prop_map(Op::Get).boxed()),
        (2, Just(Op::Save).boxed()),
    ];
    if restore > 0 {
        ops.push((restore, Just(Op::Restore).boxed()));
    }
    Union::new_weighted(ops)
}

type Entry<'a> = (&'a str, u32, Version);

/// Describes the first entry where `snapshot` and `model` differ, in key order.
fn first_difference(snapshot: &Snapshot<u32>, model: &Model) -> Option<String> {
    let mut actual = snapshot
        .iter()
        .map(|(key, entry)| (key, *entry.value, entry.version));
    let mut wanted = model
        .iter()
        .map(|(key, &(value, version))| (key.as_str(), value, version));
    loop {
        let (found, expected): (Option<Entry<'_>>, Option<Entry<'_>>) =
            (actual.next(), wanted.next());
        if found.is_none() && expected.is_none() {
            return None;
        }
        if found != expected {
            return Some(format!(
                "the store has {found:?} where the BTreeMap has {expected:?}"
            ));
        }
    }
}

/// The store, the `BTreeMap` it must match, and the snapshots of both that a sequence saved.
struct Run {
    store: Store<u32>,
    model: Model,
    saved: Vec<(Snapshot<u32>, Model)>,
    next: u64,
    step: usize,
}

impl Run {
    /// Applies `op` to the store and the `BTreeMap`, and checks that they still agree.
    fn apply(&mut self, op: Op) {
        let Self {
            store,
            model,
            saved,
            next,
            step,
        } = self;
        match op {
            Op::Put(number, value) => {
                let key = key(number);
                let version = store.put(&key, value, Precondition::None);
                assert_eq!(version, Ok(Version::new(*next)), "step {step}: {op:?}");
                model.insert(key, (value, Version::new(*next)));
                *next += 1;
            }
            Op::RemoveStored(index) => {
                if let Some(key) = model.keys().nth(index.index(model.len().max(1))).cloned() {
                    assert_eq!(
                        store.delete(&key, Precondition::None),
                        Ok(true),
                        "step {step}: {op:?} of {key}"
                    );
                    model.remove(&key);
                }
            }
            Op::Remove(number) => {
                let key = key(number);
                let removed = model.remove(&key).is_some();
                assert_eq!(
                    store.delete(&key, Precondition::None),
                    Ok(removed),
                    "step {step}: {op:?}"
                );
            }
            Op::Get(number) => {
                let key = key(number);
                let entry = store.get(&key).map(|entry| (*entry.value, entry.version));
                assert_eq!(entry, model.get(&key).copied(), "step {step}: {op:?}");
            }
            Op::Save => {
                if saved.len() == SAVED {
                    let (snapshot, model) = saved.remove(0);
                    let difference = first_difference(&snapshot, &model);
                    assert_eq!(difference, None, "step {step}: the oldest saved snapshot");
                }
                saved.push((store.snapshot(), model.clone()));
            }
            Op::Restore => {
                if let Some((snapshot, contents)) = saved.last() {
                    assert_eq!(store.restore(snapshot), Ok(()), "step {step}: {op:?}");
                    model.clone_from(contents);
                }
            }
        }
        let current = store.snapshot();
        assert_eq!(current.len(), model.len(), "step {step}: {op:?}");
        assert_eq!(
            first_difference(&current, model),
            None,
            "step {step}: {op:?}"
        );
        *step += 1;
    }

    /// Applies operations drawn from `operation` until `done` holds.
    fn phase(&mut self, runner: &mut TestRunner, grow: bool, done: impl Fn(usize) -> bool) {
        let operation = operation(grow);
        for _ in 0..PHASE_OPS {
            if done(self.model.len()) {
                return;
            }
            let op = operation
                .new_tree(runner)
                .expect("the operation strategy rejects no value")
                .current();
            self.apply(op);
        }
        panic!(
            "a {} phase didn't reach its limit in {PHASE_OPS} operations; it ended with {} entries",
            if grow { "growing" } else { "shrinking" },
            self.model.len()
        );
    }
}

/// Runs the sequence that `seed` generates, so the same seed always gives the same sequence.
fn run(seed: u64) {
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&seed.to_le_bytes());
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &bytes);
    let mut runner = TestRunner::new_with_rng(ProptestConfig::default(), rng);
    let mut run = Run {
        store: Store::new(),
        model: Model::new(),
        saved: Vec::new(),
        next: 1,
        step: 0,
    };
    for _ in 0..ROUNDS {
        run.phase(&mut runner, true, |len| len > MANY);
        run.phase(&mut runner, false, |len| len < FEW);
    }
    for (snapshot, model) in &run.saved {
        assert_eq!(first_difference(snapshot, model), None, "a saved snapshot");
    }
}

fn config() -> ProptestConfig {
    let default = ProptestConfig::default();
    let rng_seed = match default.rng_seed {
        RngSeed::Random => RngSeed::Fixed(SEED),
        seed @ RngSeed::Fixed(_) => seed,
    };
    ProptestConfig {
        cases: 4,
        rng_seed,
        failure_persistence: None,
        max_shrink_iters: 0,
        ..default
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn store_matches_a_btreemap_over_thousands_of_keys(seed in any::<u64>()) {
        run(seed);
    }
}
