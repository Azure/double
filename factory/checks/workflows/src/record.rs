//! The parts of the runner's run record that the check reads from `runner status`.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The run ID every case uses.
pub(crate) const RUN: &str = "fixture";

#[derive(Debug, Deserialize)]
pub(crate) struct Record {
    pub(crate) status: String,
    pub(crate) current: String,
    /// Each workflow input's latest retained version.
    pub(crate) inputs: BTreeMap<String, u32>,
    pub(crate) budget: Budget,
    pub(crate) pending: Option<Pending>,
    pub(crate) results: Vec<StepResult>,
    pub(crate) transitions: Vec<Transition>,
    pub(crate) repairs: Vec<Repair>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Budget {
    pub(crate) authorized: u64,
    pub(crate) spent: u64,
    pub(crate) reserved: u64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Pending {
    pub(crate) step: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StepResult {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    pub(crate) inputs: BTreeMap<String, String>,
    pub(crate) output: Option<String>,
    pub(crate) passed: bool,
    pub(crate) spent: u64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Transition {
    from: String,
    to: String,
    passed: bool,
    pub(crate) reused: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Repair {
    step: String,
    attempt: u32,
    role: String,
}

/// A paid result the runner reused instead of running its step again.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Reuse {
    pub(crate) step: String,
    pub(crate) attempt: u32,
    pub(crate) spent: u64,
}

impl Transition {
    /// `from -> to`, followed by `(failed)` when the step's check failed and `(reused)` when
    /// the runner reused an earlier result.
    pub(crate) fn notation(&self) -> String {
        let failed = if self.passed { "" } else { " (failed)" };
        let reused = if self.reused { " (reused)" } else { "" };
        format!("{} -> {}{failed}{reused}", self.from, self.to)
    }

    pub(crate) fn from(&self) -> &str {
        &self.from
    }
}

impl Repair {
    /// `step#attempt -> role`.
    pub(crate) fn notation(&self) -> String {
        format!("{}#{} -> {}", self.step, self.attempt, self.role)
    }
}

impl Record {
    /// The retained files `step` reads now, by input name: a workflow input's latest version,
    /// or another step's latest passing output. The names come from the step's earlier
    /// results, so a step with no result resolves to `None`.
    pub(crate) fn resolve(&self, step: &str) -> Option<BTreeMap<String, String>> {
        let names = &self
            .results
            .iter()
            .find(|result| result.step == step)?
            .inputs;
        let mut inputs = BTreeMap::new();
        for name in names.keys() {
            let cited = match self.inputs.get(name) {
                Some(version) => format!("runs/{RUN}/inputs/{name}/{version}"),
                None => self
                    .results
                    .iter()
                    .rev()
                    .find(|result| &result.step == name && result.passed)?
                    .output
                    .clone()?,
            };
            inputs.insert(name.clone(), cited);
        }
        Some(inputs)
    }

    /// The attempt number the runner gives the next attempt at `step`: one more than the
    /// attempts on the inputs the step reads now.
    pub(crate) fn next_attempt(&self, step: &str) -> usize {
        let inputs = self.resolve(step);
        1 + self
            .results
            .iter()
            .filter(|result| result.step == step && Some(&result.inputs) == inputs.as_ref())
            .count()
    }

    /// The passing result of `step` that matches the inputs the step reads now.
    pub(crate) fn reused(&self, step: &str) -> Option<Reuse> {
        let inputs = self.resolve(step)?;
        let result = self
            .results
            .iter()
            .rev()
            .find(|result| result.step == step && result.passed && result.inputs == inputs)?;
        Some(Reuse {
            step: result.step.clone(),
            attempt: result.attempt,
            spent: result.spent,
        })
    }
}
