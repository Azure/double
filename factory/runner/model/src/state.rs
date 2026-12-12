//! The run record the model writes, the world outside it, and where the runner process is.
use serde::Serialize;

/// Attempts each step may use on the same inputs.
pub const ATTEMPTS: u8 = 2;

/// The workflow's three steps, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// A paid agent step.
    Draft,
    /// A command whose effect lands outside the run; a verify command recovers it.
    Apply,
    /// A paid agent step that carries the workflow's required check.
    Review,
}

impl Step {
    /// Every step, in workflow order.
    pub const ALL: [Self; 3] = [Self::Draft, Self::Apply, Self::Review];

    /// Budget units one attempt reserves. Agent steps cost a unit; the command costs nothing.
    #[must_use]
    pub const fn cost(self) -> u8 {
        match self {
            Self::Apply => 0,
            Self::Draft | Self::Review => 1,
        }
    }

    /// The step a passing attempt moves to, or `None` when it completes the run.
    #[must_use]
    pub const fn after(self) -> Option<Self> {
        match self {
            Self::Draft => Some(Self::Apply),
            Self::Apply => Some(Self::Review),
            Self::Review => None,
        }
    }

    /// The step's ID in a workflow definition.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Apply => "apply",
            Self::Review => "review",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// Whether the run can take its next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// The run can continue.
    Running,
    /// The run waits for the named cause to be resolved.
    Blocked(Cause),
    /// Every step passed and the required check passed.
    Complete,
}

/// Why a run is blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cause {
    /// The step used all its attempts.
    Attempts,
    /// The remaining budget doesn't cover the step.
    Spending,
    /// An interrupted command may or may not have taken effect.
    UnknownOutcome,
    /// The run reached completion without a passing required check.
    MissingChecks,
}

/// An attempt that started and has no checked result yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Pending {
    /// The step being attempted.
    pub step: Step,
    /// The attempt's number, starting at 1.
    pub attempt: u8,
    /// The budget held for the attempt.
    pub reserved: u8,
}

/// The durable run record, reduced to what the protocol decides on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Record {
    /// Whether the run can continue.
    pub status: Status,
    /// The step to take next; `None` once the run is complete.
    pub current: Option<Step>,
    /// The attempt in progress.
    pub pending: Option<Pending>,
    /// Recorded attempts per step, including interrupted ones. Numbers the next attempt.
    pub tries: [u8; 3],
    /// Attempts per step that ended with a checked result. Only these count toward the limit,
    /// so an interrupted attempt runs again; the budget and the bounded crashes end reruns.
    pub checked: [u8; 3],
    /// Whether each step has a passing result.
    pub passed: [bool; 3],
    /// Total authorized spending.
    pub authorized: u8,
    /// Recorded spending, including possible charges from interrupted work.
    pub spent: u8,
    /// Budget held for the attempt in progress.
    pub reserved: u8,
}

impl Record {
    /// A new run at the first step with `authorized` budget units.
    #[must_use]
    pub const fn new(authorized: u8) -> Self {
        Self {
            status: Status::Running,
            current: Some(Step::Draft),
            pending: None,
            tries: [0; 3],
            checked: [0; 3],
            passed: [false; 3],
            authorized,
            spent: 0,
            reserved: 0,
        }
    }

    /// Recorded attempts for `step`.
    #[must_use]
    pub const fn tries(&self, step: Step) -> u8 {
        self.tries[step.index()]
    }

    /// Attempts of `step` that ended with a checked result.
    #[must_use]
    pub const fn checked(&self, step: Step) -> u8 {
        self.checked[step.index()]
    }

    /// Whether `step` has a passing result.
    #[must_use]
    pub const fn passed(&self, step: Step) -> bool {
        self.passed[step.index()]
    }

    pub(crate) const fn remaining(&self) -> u8 {
        self.authorized
            .saturating_sub(self.spent)
            .saturating_sub(self.reserved)
    }

    /// Records the next attempt of `step` and holds its cost.
    pub(crate) fn reserve(mut self, step: Step) -> Self {
        let attempt = self.tries(step) + 1;
        let reserved = step.cost();
        self.reserved += reserved;
        self.pending = Some(Pending {
            step,
            attempt,
            reserved,
        });
        self
    }

    /// Ends the pending attempt without a usable result: the possible charge counts as spent and
    /// the attempt is numbered, but it doesn't count toward the step's attempt limit.
    pub(crate) fn interrupted(mut self) -> Self {
        if let Some(pending) = self.settle(None) {
            self.tries[pending.step.index()] += 1;
        }
        self
    }

    /// Records the pending attempt's checked result and moves on or retries.
    pub(crate) fn finish(mut self, passed: bool, spent: u8) -> Self {
        let Some(pending) = self.settle(Some(spent)) else {
            return self;
        };
        let step = pending.step;
        self.tries[step.index()] += 1;
        self.checked[step.index()] += 1;
        if !passed {
            return self;
        }
        self.passed[step.index()] = true;
        self.current = step.after();
        if self.current.is_none() {
            self.status = if self.passed(Step::Review) {
                Status::Complete
            } else {
                Status::Blocked(Cause::MissingChecks)
            };
        }
        self
    }

    /// Ends the pending attempt with its outcome unknown and holds the run for diagnosis.
    pub(crate) fn unknown(mut self) -> Self {
        self.settle(None);
        self.block(Cause::UnknownOutcome)
    }

    pub(crate) const fn block(mut self, cause: Cause) -> Self {
        self.status = Status::Blocked(cause);
        self
    }

    /// Adds one unit of authorization and lifts a spending block.
    pub(crate) fn authorize(mut self) -> Self {
        self.authorized += 1;
        if self.status == Status::Blocked(Cause::Spending) {
            self.status = Status::Running;
        }
        self
    }

    /// Releases the pending reservation, recording `spent`, or the whole reservation when the
    /// charge is unknown.
    fn settle(&mut self, spent: Option<u8>) -> Option<Pending> {
        let pending = self.pending.take()?;
        self.reserved -= pending.reserved;
        self.spent += spent.unwrap_or(pending.reserved);
        Some(pending)
    }
}

/// Effects outside the run record: provider charges and the command's side effect.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
pub struct World {
    /// Every charge the provider made.
    pub charged: u8,
    /// The dispatched attempt whose result is not yet recorded, with its charge.
    pub in_flight: Option<(Step, u8, u8)>,
    /// How many times the command took effect.
    pub effects: u8,
    /// The command ran and no check has established its outcome since.
    pub unresolved: bool,
}

impl World {
    /// Charges for the dispatched attempt whose result is not yet recorded.
    #[must_use]
    pub fn unsettled(self) -> u8 {
        self.in_flight.map_or(0, |(.., charge)| charge)
    }
}

/// What the runner does after a write succeeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Then {
    /// Decide the next action from the record.
    Continue,
    /// Run the side-effecting command.
    Execute,
    /// Hand out a work order for the agent step.
    Order(Step),
    /// Stop the process.
    Exit,
}

/// Where the runner process is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// No runner process is running.
    Down,
    /// A record write is in progress. `retains` marks a write that first retains an output.
    Writing {
        /// The record being written.
        record: Record,
        /// What follows a successful write.
        then: Then,
        /// Whether an output is retained before the record.
        retains: bool,
    },
    /// The command's reservation is recorded and the command is about to run.
    Executing,
    /// A restart found the command pending and is about to run its verify command.
    Verifying,
    /// A work order is handed out and not yet sent to the provider.
    Ordered(Step),
    /// The provider charged for the work and its result is not yet back.
    Charged(Step),
}

/// The remaining budget of injected faults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Left {
    /// Process crashes outside a write.
    pub crashes: u8,
    /// Record writes that fail.
    pub failed_writes: u8,
    /// Operator increases of spending authorization.
    pub budget_increases: u8,
}

/// Events the properties check that leave no trace in the record or the world.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Ghost {
    /// The provider was paid for work whose reservation wasn't in the durable record.
    pub unrecorded_dispatch: bool,
    /// The command ran again while an earlier run's outcome was unestablished.
    pub repeated_unknown: bool,
}

/// One state of the run, its runner process, and the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct State {
    /// The newest durable record.
    pub disk: Record,
    /// The running process's view of the record; equal to `disk` while no process runs.
    pub memory: Record,
    /// Where the runner process is.
    pub phase: Phase,
    /// Effects outside the record.
    pub world: World,
    /// Faults the search may still inject.
    pub left: Left,
    /// Events for the properties.
    pub ghost: Ghost,
}
