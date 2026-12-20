//! Concurrent operations under thread schedules that `shuttle` explores. Each test records when
//! every operation starts and returns, then checks that the recorded history is linearizable
//! against the reference model: some order of the operations, consistent with their start and
//! return times, gives every recorded outcome. A save records the keys, values, and versions in
//! the snapshot it took, so a snapshot that disagrees with the model fails the check.
//!
//! Each test runs a series of schedules from a fixed seed, and `SHUTTLE_RANDOM_SEED` sets
//! another seed, which reruns a whole different series. A failure prints the one schedule that
//! failed. Setting `LINEARIZABILITY_SCHEDULE` to that schedule replays exactly it, once, in
//! place of the series. Each test has its own schedules, so name the failing test when you
//! replay one.

#[path = "support/model.rs"]
mod model;

use std::sync::Arc;

use azure_double_state::{Precondition, Snapshot, Store, Version};
use model::{Model, Op, Outcome, execute};
use shuttle::scheduler::PctScheduler;
use shuttle::sync::atomic::{AtomicU64, Ordering};
use shuttle::{Config, Runner, thread};

const ITERATIONS: usize = 2000;
const PCT_DEPTH: usize = 3;
const SEED: u64 = 0x5EED_0002;

/// Names the variable that holds one failing schedule to replay in place of the series.
const SCHEDULE: &str = "LINEARIZABILITY_SCHEDULE";

#[derive(Debug)]
struct Event {
    started: u64,
    returned: u64,
    op: Op,
    outcome: Outcome,
}

/// Searches for an order of `pending` that the model accepts, taking first only an operation
/// that started before every other pending operation returned.
fn linearizable(model: &Model, pending: &[&Event]) -> bool {
    let Some(first_return) = pending.iter().map(|event| event.returned).min() else {
        return true;
    };
    pending.iter().enumerate().any(|(index, event)| {
        if event.started > first_return {
            return false;
        }
        let mut next = model.clone();
        if next.apply(&event.op) != event.outcome {
            return false;
        }
        let mut rest = pending.to_vec();
        rest.remove(index);
        linearizable(&next, &rest)
    })
}

/// Runs `op` and records the clock before it starts and after it returns.
fn observe(clock: &AtomicU64, store: &Store<u8>, saved: &mut Vec<Snapshot<u8>>, op: Op) -> Event {
    let started = clock.fetch_add(1, Ordering::SeqCst);
    let outcome = execute(store, saved, &op);
    let returned = clock.fetch_add(1, Ordering::SeqCst);
    Event {
        started,
        returned,
        op,
        outcome,
    }
}

/// Runs `setup` alone, then each program on its own thread, then a final listing.
fn run(setup: &[Op], programs: &[&[Op]]) {
    let store = Arc::new(Store::with_yield_point(thread::yield_now));
    let mut model = Model::default();
    let mut saved = Vec::new();
    for op in setup {
        assert_eq!(
            execute(&store, &mut saved, op),
            model.apply(op),
            "setup {op:?}"
        );
    }
    // Each thread restores from its own copy of the setup's snapshots, and the model keeps one
    // list for every thread. They agree because a program restores only snapshots the setup
    // saved, which have the same index in every copy and in the model. A snapshot saved on a
    // thread gets a different index in its copy than in the model, so no program restores one.
    assert!(
        programs
            .iter()
            .flat_map(|program| program.iter())
            .all(|op| !matches!(*op, Op::Restore(index) if index >= saved.len())),
        "a program restores a snapshot that the setup didn't save"
    );
    let clock = Arc::new(AtomicU64::new(0));
    let threads: Vec<_> = programs
        .iter()
        .map(|program| {
            let (store, clock, mut saved) = (Arc::clone(&store), Arc::clone(&clock), saved.clone());
            let program = program.to_vec();
            thread::spawn(move || {
                program
                    .into_iter()
                    .map(|op| observe(&clock, &store, &mut saved, op))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let mut history: Vec<_> = threads
        .into_iter()
        .flat_map(|thread| thread.join().expect("a program thread panicked"))
        .collect();
    history.push(observe(&clock, &store, &mut saved, Op::List));
    let pending: Vec<_> = history.iter().collect();
    assert!(
        linearizable(&model, &pending),
        "history is not linearizable: {history:#?}"
    );
}

/// Runs the random and the PCT series of schedules, or replays only the schedule that
/// `LINEARIZABILITY_SCHEDULE` holds.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn check(setup: &'static [Op], programs: &'static [&'static [Op]]) {
    if let Ok(schedule) = std::env::var(SCHEDULE) {
        shuttle::replay(move || run(setup, programs), schedule.trim());
        return;
    }
    shuttle::check_random_with_seed(move || run(setup, programs), SEED, ITERATIONS);
    let pct = PctScheduler::new_from_seed(SEED, PCT_DEPTH, ITERATIONS);
    Runner::new(pct, Config::new()).run(move || run(setup, programs));
}

const FIRST: Version = Version::new(1);

#[test]
fn conditional_writes_on_one_version_are_linearizable() {
    check(
        &[Op::Put("a", 1, Precondition::None)],
        &[
            &[
                Op::Put("a", 2, Precondition::Matches(FIRST)),
                Op::Get("a"),
                Op::PutChecked("a", 5, Precondition::Absent, "b"),
            ],
            &[
                Op::Put("a", 3, Precondition::Matches(FIRST)),
                Op::Delete("a", Precondition::Exists),
            ],
            &[Op::List, Op::Put("b", 4, Precondition::Absent)],
        ],
    );
}

#[test]
fn unconditional_writes_to_different_keys_are_linearizable() {
    check(
        &[],
        &[
            &[
                Op::Put("a", 1, Precondition::None),
                Op::Put("b", 2, Precondition::None),
            ],
            &[
                Op::Put("c", 3, Precondition::None),
                Op::Delete("a", Precondition::None),
            ],
            &[Op::Get("b"), Op::List],
        ],
    );
}

#[test]
fn restore_and_reset_during_writes_are_linearizable() {
    check(
        &[Op::Put("a", 1, Precondition::None), Op::Save],
        &[
            &[
                Op::Put("a", 2, Precondition::Matches(FIRST)),
                Op::Put("b", 5, Precondition::Absent),
            ],
            &[Op::Restore(0), Op::Get("b")],
            &[Op::Reset, Op::Save, Op::List],
        ],
    );
}
