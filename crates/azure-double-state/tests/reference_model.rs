//! Generated operation sequences compare the store with a plain-Rust reference model. A failing
//! sequence is reduced to a minimal one, and the failure prints that sequence. The seed is fixed
//! unless `PROPTEST_RNG_SEED` sets another, which reruns the generation from that seed. Failures
//! aren't saved to a file, so an earlier failure can't change which sequences a later run checks.

#[path = "support/model.rs"]
mod model;

use azure_double_state::{Precondition, Snapshot, Store, Version};
use model::{Model, Op, Outcome, execute};
use proptest::prelude::*;
use proptest::sample::select;
use proptest::strategy::Union;
use proptest::test_runner::RngSeed;
use proptest_state_machine::{ReferenceStateMachine, StateMachineTest, prop_state_machine};

const KEYS: &[&str] = &["a", "b", "c"];
const SEED: u64 = 0x5EED_0001;

/// The model, the outcome of the last operation, and what the generator needs to know.
#[derive(Clone, Debug, Default)]
struct Reference {
    model: Model,
    last: Option<Outcome>,
    saved: usize,
    issued: u64,
}

impl ReferenceStateMachine for Reference {
    type State = Self;
    type Transition = Op;

    fn init_state() -> BoxedStrategy<Self> {
        Just(Self::default()).boxed()
    }

    fn transitions(state: &Self) -> BoxedStrategy<Op> {
        let precondition = prop_oneof![
            Just(Precondition::None),
            Just(Precondition::Absent),
            Just(Precondition::Exists),
            (0..=state.issued + 1).prop_map(|number| Precondition::Matches(Version::new(number))),
        ];
        let checked_keys = (select(KEYS), select(KEYS))
            .prop_filter("the check reads a different key", |(key, other)| {
                key != other
            });
        let mut ops = vec![
            select(KEYS).prop_map(Op::Get).boxed(),
            (select(KEYS), any::<u8>(), precondition.clone())
                .prop_map(|(key, value, precondition)| Op::Put(key, value, precondition))
                .boxed(),
            (checked_keys, any::<u8>(), precondition.clone())
                .prop_map(|((key, other), value, precondition)| {
                    Op::PutChecked(key, value, precondition, other)
                })
                .boxed(),
            (select(KEYS), precondition)
                .prop_map(|(key, precondition)| Op::Delete(key, precondition))
                .boxed(),
            Just(Op::List).boxed(),
            Just(Op::Save).boxed(),
            Just(Op::Reset).boxed(),
        ];
        if state.saved > 0 {
            ops.push((0..state.saved).prop_map(Op::Restore).boxed());
        }
        Union::new(ops).boxed()
    }

    fn preconditions(state: &Self, transition: &Op) -> bool {
        !matches!(*transition, Op::Restore(index) if index >= state.saved)
    }

    fn apply(mut state: Self, transition: &Op) -> Self {
        let outcome = state.model.apply(transition);
        if let Outcome::Put(Ok(version)) | Outcome::PutChecked(Ok(version)) = outcome {
            state.issued = version.get();
        }
        if matches!(transition, Op::Save) {
            state.saved += 1;
        }
        state.last = Some(outcome);
        state
    }
}

struct System {
    store: Store<u8>,
    saved: Vec<Snapshot<u8>>,
}

struct StoreMatchesModel;

impl StateMachineTest for StoreMatchesModel {
    type SystemUnderTest = System;
    type Reference = Reference;

    fn init_test(_ref_state: &Reference) -> System {
        System {
            store: Store::new(),
            saved: Vec::new(),
        }
    }

    fn apply(mut state: System, ref_state: &Reference, transition: Op) -> System {
        let outcome = execute(&state.store, &mut state.saved, &transition);
        assert_eq!(
            Some(&outcome),
            ref_state.last.as_ref(),
            "outcome of {transition:?}"
        );
        state
    }

    fn check_invariants(state: &System, ref_state: &Reference) {
        let actual = execute(&state.store, &mut Vec::new(), &Op::List);
        assert_eq!(actual, ref_state.model.clone().apply(&Op::List), "entries");
    }

    fn teardown(state: System, ref_state: Reference) {
        // A final success exposes a skipped version even when the sequence ends in a refusal.
        let next = Op::Put(KEYS[0], 0, Precondition::None);
        let expected = Reference::apply(ref_state, &next);
        Self::apply(state, &expected, next);
    }
}

fn config() -> ProptestConfig {
    let default = ProptestConfig::default();
    let rng_seed = match default.rng_seed {
        RngSeed::Random => RngSeed::Fixed(SEED),
        seed @ RngSeed::Fixed(_) => seed,
    };
    ProptestConfig {
        cases: 1024,
        rng_seed,
        failure_persistence: None,
        ..default
    }
}

prop_state_machine! {
    #![proptest_config(config())]

    #[test]
    fn store_matches_the_reference_model(sequential 1..40 => StoreMatchesModel);
}
