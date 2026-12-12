//! The runner's protocol as transitions: how it decides from a loaded record, writes before
//! acting, recovers interrupted work, and what crashes, failed writes, and the operator can do.
use crate::{
    Bounds, Fault,
    state::{ATTEMPTS, Cause, Ghost, Left, Phase, Record, State, Status, Step, Then, World},
};
use serde::Serialize;
use stateright::{Model, Property};

/// What a verify command reports about an interrupted command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// The command's effect is present. Possible only after it ran.
    TookEffect,
    /// The command's effect is absent. Possible only when it never ran.
    NotApplied,
    /// The verify command can't tell.
    Unknown,
}

/// One step of the runner, the provider, the world, or the operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    /// A runner process starts and loads the durable record.
    Restart,
    /// The running process stops at once.
    Crash,
    /// The pending write becomes durable.
    WriteOk,
    /// The pending write fails.
    WriteFails,
    /// The side-effecting command runs and takes effect.
    Execute,
    /// The verify command reports on an interrupted command.
    Verify(Outcome),
    /// The work order goes to the provider, which charges for it.
    Dispatch,
    /// The provider's result comes back and is submitted.
    Respond {
        /// Whether the result passes the step's validation.
        passed: bool,
    },
    /// The operator adds one unit of spending authorization.
    Authorize,
}

/// The runner protocol, possibly with deliberate faults, as a `stateright` model.
#[derive(Debug, Clone)]
pub struct Runner {
    bounds: Bounds,
    faults: Vec<Fault>,
}

impl Runner {
    /// A runner searched within `bounds` that has `faults`.
    #[must_use]
    pub fn new(bounds: Bounds, faults: Vec<Fault>) -> Self {
        Self { bounds, faults }
    }

    fn has(&self, fault: Fault) -> bool {
        self.faults.contains(&fault)
    }

    /// A new run with `authorized` budget units and no runner process.
    #[must_use]
    pub fn initial(&self, authorized: u8) -> State {
        let record = Record::new(authorized);
        State {
            disk: record,
            memory: record,
            phase: Phase::Down,
            world: World::default(),
            left: Left {
                crashes: self.bounds.crashes,
                failed_writes: self.bounds.failed_writes,
                budget_increases: self.bounds.budget_increases,
            },
            ghost: Ghost::default(),
        }
    }

    /// What the runner does with a loaded record. Every change is written before the action
    /// it allows.
    fn decide(&self, record: Record) -> Phase {
        let write = |record, then| Phase::Writing {
            record,
            then,
            retains: false,
        };
        if record.status != Status::Running {
            return Phase::Down;
        }
        if let Some(pending) = record.pending {
            let blind = self.has(Fault::RetriesWithoutVerifying);
            return if pending.step == Step::Apply && !blind {
                Phase::Verifying
            } else {
                write(record.interrupted(), Then::Continue)
            };
        }
        let Some(step) = record.current else {
            return Phase::Down;
        };
        if record.checked(step) >= ATTEMPTS {
            return write(record.block(Cause::Attempts), Then::Exit);
        }
        if step.cost() > record.remaining() {
            return write(record.block(Cause::Spending), Then::Exit);
        }
        let then = if step == Step::Apply {
            Then::Execute
        } else {
            Then::Order(step)
        };
        write(record.reserve(step), then)
    }

    fn enter(&self, state: &mut State, then: Then) {
        state.phase = match then {
            Then::Continue => self.decide(state.memory),
            Then::Execute => Phase::Executing,
            Then::Order(step) => Phase::Ordered(step),
            Then::Exit => Phase::Down,
        };
        if state.phase == Phase::Down {
            state.memory = state.disk;
        }
    }

    /// Applies `action` without regard to the fault bounds, or returns `None` when the action
    /// isn't possible in `state`.
    #[must_use]
    pub fn apply(&self, state: &State, action: Action) -> Option<State> {
        let mut next = *state;
        let writing = |record, then, retains| Phase::Writing {
            record,
            then,
            retains,
        };
        match (action, state.phase) {
            (Action::Restart, Phase::Down) if state.disk.status == Status::Running => {
                next.memory = state.disk;
                next.phase = self.decide(next.memory);
            }
            (Action::Authorize, Phase::Down) => {
                next.left.budget_increases = next.left.budget_increases.saturating_sub(1);
                let mut record = state.disk.authorize();
                if self.has(Fault::ResetsSpending) {
                    record.spent = 0;
                }
                next.phase = writing(record, Then::Exit, false);
            }
            (Action::Crash, phase) if !matches!(phase, Phase::Down | Phase::Writing { .. }) => {
                next.left.crashes = next.left.crashes.saturating_sub(1);
                next.phase = Phase::Down;
                next.memory = state.disk;
            }
            (
                Action::WriteOk,
                Phase::Writing {
                    record,
                    then,
                    retains,
                },
            ) => {
                next.disk = record;
                next.memory = record;
                let pending = record.pending.map(|p| (p.step, p.attempt));
                if next
                    .world
                    .in_flight
                    .map(|(step, attempt, _)| (step, attempt))
                    != pending
                {
                    next.world.in_flight = None;
                }
                if retains {
                    next.world.unresolved = false;
                }
                self.enter(&mut next, then);
            }
            (Action::WriteFails, Phase::Writing { record, then, .. }) => {
                next.left.failed_writes = next.left.failed_writes.saturating_sub(1);
                if self.has(Fault::DispatchesAfterFailedWrite) {
                    next.memory = record;
                    self.enter(&mut next, then);
                } else {
                    next.phase = Phase::Down;
                    next.memory = state.disk;
                }
            }
            (Action::Execute, Phase::Executing) => {
                next.world.effects += 1;
                next.ghost.repeated_unknown |= state.world.unresolved;
                next.world.unresolved = true;
                next.phase = writing(state.memory.finish(true, 0), Then::Continue, true);
            }
            (Action::Verify(outcome), Phase::Verifying) => {
                let applied = state.world.effects > 0;
                next.phase = match outcome {
                    Outcome::TookEffect if applied => {
                        next.world.unresolved = false;
                        writing(state.memory.finish(true, 0), Then::Continue, true)
                    }
                    Outcome::NotApplied if !applied => {
                        next.world.unresolved = false;
                        writing(state.memory.interrupted(), Then::Continue, false)
                    }
                    Outcome::Unknown => writing(state.memory.unknown(), Then::Exit, false),
                    Outcome::TookEffect | Outcome::NotApplied => return None,
                };
            }
            (Action::Dispatch, Phase::Ordered(step)) => {
                let pending = state.memory.pending?;
                next.world.charged += step.cost();
                next.world.in_flight = Some((step, pending.attempt, step.cost()));
                next.ghost.unrecorded_dispatch |= state.disk.pending != Some(pending);
                next.phase = Phase::Charged(step);
            }
            (Action::Respond { passed }, Phase::Charged(step)) => {
                let record = state.memory.finish(passed, step.cost());
                next.phase = writing(record, Then::Exit, true);
            }
            _ => return None,
        }
        Some(next)
    }

    /// The actions the search explores from `state`, within the fault bounds.
    pub fn enabled(state: &State, actions: &mut Vec<Action>) {
        match state.phase {
            Phase::Down => {
                if state.disk.status == Status::Running {
                    actions.push(Action::Restart);
                }
                if state.left.budget_increases > 0 && state.disk.status != Status::Complete {
                    actions.push(Action::Authorize);
                }
                return;
            }
            Phase::Writing { .. } => {
                actions.push(Action::WriteOk);
                if state.left.failed_writes > 0 {
                    actions.push(Action::WriteFails);
                }
                return;
            }
            Phase::Executing => actions.push(Action::Execute),
            Phase::Verifying => actions.extend(
                [Outcome::TookEffect, Outcome::NotApplied, Outcome::Unknown].map(Action::Verify),
            ),
            Phase::Ordered(_) => actions.push(Action::Dispatch),
            Phase::Charged(_) => {
                actions.extend([true, false].map(|passed| Action::Respond { passed }));
            }
        }
        if state.left.crashes > 0 {
            actions.push(Action::Crash);
        }
    }
}

impl Model for Runner {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        let budgets = &self.bounds.initial_budgets;
        budgets.iter().map(|&budget| self.initial(budget)).collect()
    }

    fn actions(&self, state: &State, actions: &mut Vec<Action>) {
        Self::enabled(state, actions);
    }

    fn next_state(&self, last_state: &State, action: Action) -> Option<State> {
        self.apply(last_state, action)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        crate::check::properties()
    }
}
