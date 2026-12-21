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

    /// The steps the run takes: from the start and from every step that has a result, along each
    /// step's success transition. A branch that leaves for another step is a path the run takes
    /// only once that step has a result, and then the branching step's success isn't followed.
    fn steps_taken(&self) -> usize {
        let ran = |id: &str| self.record.results.iter().any(|result| result.step == id);
        let mut seen: Vec<&str> = Vec::new();
        let mut todo: Vec<&str> = vec![self.workflow.start.as_str()];
        todo.extend(
            self.workflow
                .steps
                .iter()
                .filter(|step| ran(&step.id))
                .map(|step| step.id.as_str()),
        );
        while let Some(id) = todo.pop() {
            let Some(step) = self.workflow.steps.iter().find(|step| step.id == id) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let left = step
                .transitions
                .branches
                .iter()
                .any(|branch| branch.route_back.is_none() && ran(&branch.to));
            if let (false, Some(next)) = (left, step.transitions.success.as_deref()) {
                todo.push(next);
            }
        }
        seen.len().max(1)
    }
}
