//! Cumulative authorized spending, with reservations for work that has started but not settled.
use serde::{Deserialize, Serialize};

/// The run's budget in the workflow's budget units. Nothing resets `spent`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Budget {
    pub(crate) authorized: u64,
    pub(crate) spent: u64,
    pub(crate) reserved: u64,
}

/// The operator decision a step needs before it can start: more spending authorization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Decision {
    pub(crate) needed: u64,
    pub(crate) remaining: u64,
}

impl Budget {
    /// What remains after recorded spending and outstanding reservations.
    pub(crate) fn remaining(self) -> u64 {
        self.authorized
            .saturating_sub(self.spent)
            .saturating_sub(self.reserved)
    }

    /// Reserves a step's authorized spending, or names the decision that would allow it.
    pub(crate) fn reserve(&mut self, needed: u64) -> Result<(), Decision> {
        let remaining = self.remaining();
        if needed > remaining {
            return Err(Decision { needed, remaining });
        }
        self.reserved += needed;
        Ok(())
    }

    /// Releases a reservation and records what the work actually spent.
    pub(crate) fn settle(&mut self, reserved: u64, spent: u64) {
        self.reserved = self.reserved.saturating_sub(reserved);
        self.spent = self.spent.saturating_add(spent);
    }

    /// Adds authorization. Recorded spending and reservations are unchanged.
    pub(crate) fn authorize(&mut self, amount: u64) -> Result<(), String> {
        self.authorized = self
            .authorized
            .checked_add(amount)
            .ok_or("the authorized spending would exceed 2^64 - 1")?;
        Ok(())
    }
}
