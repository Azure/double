//! An executable model of the factory runner's crash, restart, retry, and spending protocol.
//!
//! The model runs a three-step workflow: a paid agent step, a command whose effect lands
//! outside the run, and a paid agent step that carries the workflow's required check.
//! [`check`] explores every interleaving of crashes, failed writes, and budget increases within
//! [`Bounds`] with `stateright`. The model checks the protocol, not the runner's code: no test
//! yet drives the real runner through the same transitions.
#![expect(
    clippy::multiple_crate_versions,
    reason = "stateright depends on two getrandom versions through rand and ahash, and serde_derive on a newer syn than its other dependents; no single version satisfies both"
)]

mod check;
mod protocol;
mod state;

pub use check::{Finding, Kind, Report, check};
pub use protocol::{Action, Outcome, Runner};
pub use state::{
    ATTEMPTS, Cause, Ghost, Left, Pending, Phase, Record, State, Status, Step, Then, World,
};

use serde::{Deserialize, Serialize};

/// A deliberate defect that shows a property can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fault {
    /// An authorization increase also sets recorded spending to zero.
    ResetsSpending,
    /// A restart repeats an interrupted command without running its verify command.
    RetriesWithoutVerifying,
    /// A failed record write is ignored and the runner keeps going.
    DispatchesAfterFailedWrite,
}

/// How far the search goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    /// Process crashes at any point outside a write.
    pub crashes: u8,
    /// Record writes that fail.
    pub failed_writes: u8,
    /// Operator increases of spending authorization, one unit each.
    pub budget_increases: u8,
    /// The spending authorizations a run can start with.
    pub initial_budgets: Vec<u8>,
}
