//! Repair tasks for the step about to be dispatched: which tasks it receives, whether it must
//! run again to act on them, and how they appear in its work order and prompt.
use super::Run;
use crate::{
    run::record::{Repair, Revalidated},
    schema::workflow::{Kind, Step},
};
use serde_json::{Value, json};
use std::fmt::Write as _;

impl Run {
    /// The repair tasks addressed to step `id`, oldest first: those from its own failed
    /// attempts, and those from each step whose failure transition leads to it.
    fn repairs_for(&self, id: &str) -> Vec<&Repair> {
        self.record
            .repairs
            .iter()
            .filter(|repair| {
                repair.step == id
                    || self
                        .step(&repair.step)
                        .is_ok_and(|failing| failing.transitions.failure.as_deref() == Some(id))
            })
            .collect()
    }

    /// Whether dispatched step `step` was reached by another step's failure since it last
    /// passed. Such a step runs again to act on the repair task even when its inputs are
    /// unchanged, instead of reusing the output the failing check rejected. Its own failed or
    /// interrupted attempts in between leave the repair task open. A result that `revalidate`
    /// reset only because it read a rejected output is no failure and leads nowhere.
    pub(super) fn repairing(&self, step: &Step) -> bool {
        if step.kind == Some(Kind::Command) {
            return false;
        }
        self.record
            .results
            .iter()
            .rev()
            .find(|result| {
                (result.step == step.id && result.passed)
                    || (result.step != step.id
                        && !result.passed
                        && result.next == step.id
                        && result.revalidated != Some(Revalidated::Reset))
            })
            .is_some_and(|result| result.step != step.id)
    }

    /// The repair tasks for step `id` as the work order lists them, with artifact locations.
    pub(super) fn repair_orders(&self, id: &str) -> Value {
        self.repairs_for(id)
            .into_iter()
            .map(|repair| {
                json!({
                    "step": repair.step,
                    "attempt": repair.attempt,
                    "expected": repair.expected,
                    "actual": repair.actual,
                    "artifacts": self.artifacts(repair),
                    "role": repair.role,
                })
            })
            .collect()
    }

    /// The prompt section that tells the agent what each earlier check expected and what
    /// happened instead. Empty when step `id` has no repair tasks.
    pub(super) fn repair_section(&self, id: &str) -> String {
        let repairs = self.repairs_for(id);
        if repairs.is_empty() {
            return String::new();
        }
        let mut text = String::from(
            "\n\n## Earlier attempts failed their checks\n\n\
             Fix what each repair task names before you return a result.\n",
        );
        for repair in repairs {
            let fence = "`".repeat(longest_backtick_run(&repair.actual).max(2) + 1);
            let artifacts = self.artifacts(repair).join(", ");
            let artifacts = if artifacts.is_empty() {
                "none".to_owned()
            } else {
                artifacts
            };
            // Writing to a String can't fail.
            let _ = write!(
                text,
                "\n### Step `{}`, attempt {}\n\n- Expected: {}\n- Artifacts: {artifacts}\n\
                 - Actual:\n\n{fence}text\n{}\n{fence}\n",
                repair.step,
                repair.attempt,
                repair.expected,
                repair.actual.trim_end(),
            );
        }
        text
    }

    fn artifacts(&self, repair: &Repair) -> Vec<String> {
        repair
            .artifacts
            .iter()
            .map(|cited| self.store.path(cited).display().to_string())
            .collect()
    }
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}
