//! The properties the model must keep, the states it must reach, and the search report.
use crate::{
    Bounds,
    protocol::{Action, Runner},
    state::{ATTEMPTS, Cause, Phase, State, Status, Step, Then},
};
use serde::Serialize;
use stateright::{Checker, Expectation, Model, Property};

/// Whether a property must hold in every state or be reached in some state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Holds in every reachable state.
    Invariant,
    /// Holds in at least one reachable state.
    Reachable,
}

/// One property's result.
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    /// The property's name.
    pub name: &'static str,
    /// Whether the property must always hold or be reached.
    pub kind: Kind,
    /// For an invariant, no counterexample exists; for a reachable state, an example exists.
    pub holds: bool,
    /// The actions leading to the counterexample or example, from the initial state. The search
    /// keeps the last match it finds, so the path is valid but not always the shortest.
    pub path: Vec<Action>,
    /// The run's initial budget on that path.
    pub initial_budget: Option<u8>,
}

/// What the search covered and found.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// The fault and budget bounds.
    pub bounds: Bounds,
    /// Steps in the modeled workflow.
    pub steps: usize,
    /// Steps with an effect outside the run.
    pub side_effecting_steps: usize,
    /// Attempts each step may use.
    pub attempts: u8,
    /// Distinct states explored.
    pub states: usize,
    /// States generated, including repeats.
    pub generated: usize,
    /// The longest path explored.
    pub max_depth: usize,
    /// Each property's result.
    pub properties: Vec<Finding>,
}

/// Searches every state of the runner within `bounds`.
#[must_use]
pub fn check(bounds: &Bounds) -> Report {
    let runner = Runner::new(bounds.clone());
    let properties = runner.properties();
    let checker = runner.checker().spawn_bfs().join();
    let properties = properties
        .iter()
        .map(|property| {
            let path = checker.discovery(property.name);
            let kind = match property.expectation {
                Expectation::Always | Expectation::Eventually => Kind::Invariant,
                Expectation::Sometimes => Kind::Reachable,
            };
            Finding {
                name: property.name,
                kind,
                holds: path.is_some() == (kind == Kind::Reachable),
                initial_budget: path.as_ref().and_then(|path| {
                    path.clone()
                        .into_states()
                        .first()
                        .map(|s| s.disk.authorized)
                }),
                path: path.map(stateright::Path::into_actions).unwrap_or_default(),
            }
        })
        .collect();
    Report {
        bounds: bounds.clone(),
        steps: Step::ALL.len(),
        side_effecting_steps: 1,
        attempts: ATTEMPTS,
        states: checker.unique_state_count(),
        generated: checker.state_count(),
        max_depth: checker.max_depth(),
        properties,
    }
}

pub(crate) fn properties() -> Vec<Property<Runner>> {
    vec![
        Property::always("charges-within-authorization", |_, state: &State| {
            let settled = state.world.charged - state.world.unsettled().min(state.disk.reserved);
            settled + state.disk.reserved <= state.disk.authorized
        }),
        Property::always("complete-requires-checks", |_, state: &State| {
            state.disk.status != Status::Complete || state.disk.passed(Step::Review)
        }),
        Property::always("spending-never-reset", |_, state: &State| {
            state.world.charged - state.world.unsettled() <= state.disk.spent
        }),
        Property::always("failed-write-blocks-dispatch", |_, state: &State| {
            !state.ghost.unrecorded_dispatch
        }),
        Property::always("unknown-outcome-not-repeated", |_, state: &State| {
            !state.ghost.repeated_unknown
        }),
        Property::sometimes("crash-after-charge", |_, state: &State| {
            state.phase == Phase::Down
                && state.world.unsettled() > 0
                && state.disk.pending.is_some()
        }),
        Property::sometimes("unknown-outcome", |_, state: &State| {
            state.disk.status == Status::Blocked(Cause::UnknownOutcome)
        }),
        Property::sometimes("spending-block", |_, state: &State| {
            state.disk.status == Status::Blocked(Cause::Spending)
        }),
        Property::sometimes("complete", |_, state: &State| {
            state.disk.status == Status::Complete
        }),
        Property::sometimes("spent-to-authorization", |_, state: &State| {
            let settled = state.world.charged - state.world.unsettled().min(state.disk.reserved);
            state.disk.authorized > 0 && settled + state.disk.reserved == state.disk.authorized
        }),
        Property::sometimes("required-check-fails", |_, state: &State| {
            matches!(state.phase, Phase::Writing { record, retains: true, .. }
                if record.checked(Step::Review) > state.disk.checked(Step::Review)
                    && !record.passed(Step::Review))
        }),
        Property::sometimes("authorize-after-charge", |_, state: &State| {
            matches!(state.phase, Phase::Writing { record, .. }
                if record.authorized > state.disk.authorized)
                && state.disk.spent > 0
        }),
        Property::sometimes("write-before-dispatch-fails", |_, state: &State| {
            matches!(
                state.phase,
                Phase::Writing {
                    then: Then::Order(_),
                    ..
                }
            ) && state.left.failed_writes > 0
        }),
        Property::sometimes("interrupted-command-verified", |_, state: &State| {
            state.phase == Phase::Verifying && state.world.unresolved
        }),
        Property::sometimes("rerun-past-attempts", |_, state: &State| {
            state
                .disk
                .pending
                .is_some_and(|pending| pending.attempt > ATTEMPTS)
        }),
    ]
}
