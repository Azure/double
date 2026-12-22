//! How far a run has come, in the steps of its workflow: what `runner report` shows.
use super::Run;
use crate::run::record::Status;

/// A run's place in its workflow.
#[derive(Debug)]
pub(crate) struct Progress {
    /// The steps the run takes, not those on a branch it doesn't take.
    pub(crate) total: usize,
    /// The steps whose latest counted result passed.
    pub(crate) passed: usize,
    /// The step the run is at, or `None` once it is complete or abandoned.
    pub(crate) current: Option<String>,
    /// The workflow's name.
    pub(crate) workflow: String,
}

impl Run {
    /// The run's progress. A complete run has every step it took passed. Otherwise a step has
    /// passed when its latest result passes and was not turned
    /// into a failure by `revalidate`. An attempt that a stopped process interrupted, or that
    /// was asked again for its list, says nothing about the step, so it doesn't count.
    pub(crate) fn progress(&self) -> Progress {
        let passed = self
            .workflow
            .steps
            .iter()
            .filter(|step| {
                self.record
                    .results
                    .iter()
                    .rev()
                    .find(|result| {
                        result.step == step.id && !result.interrupted && !result.asked_again
                    })
                    .is_some_and(|result| result.passed && result.revalidated.is_none())
            })
            .count();
        let total = self.steps_taken();
        let current = match self.record.status {
            Status::Complete | Status::Abandoned => None,
            Status::Running | Status::Blocked => Some(
                self.record
                    .pending
                    .as_ref()
                    .map_or(&self.record.current, |pending| &pending.step)
                    .clone(),
            ),
        };
        let passed = if self.record.status == Status::Complete {
            total
        } else {
            passed
        };
        Progress {
            total,
            passed,
            current,
            workflow: self.workflow.name.clone(),
        }
    }

    /// The steps the run takes. The run's path is what the record says it chose: the step it is
    /// at, each step with a result, and each step a result or a transition went to. From a step
    /// whose latest passing result is recorded, the path follows that result's `next`, which is
    /// the branch it took; from any other step it follows the success transition. A branch the
    /// record doesn't show was taken is not counted.
    fn steps_taken(&self) -> usize {
        let record = &self.record;
        let mut seen: Vec<&str> = Vec::new();
        let mut todo: Vec<&str> = vec![self.workflow.start.as_str(), record.current.as_str()];
        if let Some(pending) = &record.pending {
            todo.push(pending.step.as_str());
        }
        for result in &record.results {
            todo.push(result.step.as_str());
            todo.push(result.next.as_str());
        }
        todo.extend(record.transitions.iter().map(|moved| moved.to.as_str()));
        while let Some(id) = todo.pop() {
            let Some(step) = self.workflow.steps.iter().find(|step| step.id == id) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let chosen = record
                .results
                .iter()
                .rev()
                .find(|result| {
                    result.step == id && result.passed && !result.interrupted && !result.asked_again
                })
                .map(|result| result.next.as_str());
            if let Some(next) = chosen.or(step.transitions.success.as_deref()) {
                todo.push(next);
            }
        }
        seen.len().max(1)
    }
}
