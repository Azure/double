//! How far a run has come, in the steps of its workflow: what `runner report` shows.
use super::Run;
use crate::run::record::Status;
use crate::validate::identifier;

/// A run's place in its workflow.
#[derive(Debug)]
pub(crate) struct Progress {
    /// The steps the run takes, not those on a branch it doesn't take.
    pub(crate) total: usize,
    /// The steps whose latest counted result passed.
    pub(crate) passed: usize,
    /// The step the run is at, as `CALL/STEP` inside a called workflow, or `None` once it is
    /// complete or abandoned.
    pub(crate) current: Option<String>,
    /// The run is unfinished, but the step the record names is not in the run's workflows.
    pub(crate) lost: bool,
    /// The workflow's name, when it is a valid identifier.
    pub(crate) workflow: Option<String>,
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
        let named = match self.record.status {
            Status::Complete | Status::Abandoned => None,
            Status::Running | Status::Blocked => Some(
                self.record
                    .pending
                    .as_ref()
                    .map_or(&self.record.current, |pending| &pending.step),
            ),
        };
        // The record's text is shown only when it is a path of valid ids that the run's workflows
        // declare.
        let current = named
            .filter(|path| path.split('/').all(identifier) && self.located(path).is_ok())
            .cloned();
        let lost = named.is_some() && current.is_none();
        let passed = if self.record.status == Status::Complete {
            total
        } else {
            passed
        };
        Progress {
            total,
            passed,
            current,
            lost,
            workflow: identifier(&self.workflow.name).then(|| self.workflow.name.clone()),
        }
    }

    /// The steps the run takes. The run's path is what the record says it chose: the step it is
    /// at, each step with a result, and each step the current walk's transitions went to. From a
    /// step whose latest passing result is recorded, the path follows that result's `next`,
    /// which is the branch it took; from any other step it follows the success transition. Once
    /// `supply` has restarted the walk, a step follows the route it took in the current walk, or
    /// its success transition if it has not run or been reused since. A branch the record doesn't
    /// show was taken is not counted, and neither is a target that only an earlier walk chose.
    fn steps_taken(&self) -> usize {
        let record = &self.record;
        let mut seen: Vec<&str> = Vec::new();
        let mut todo: Vec<&str> = vec![self.workflow.start.as_str(), record.current.as_str()];
        if let Some(pending) = &record.pending {
            todo.push(pending.step.as_str());
        }
        todo.extend(record.results.iter().map(|result| result.step.as_str()));
        todo.extend(self.walked().iter().map(|moved| moved.to.as_str()));
        while let Some(id) = todo.pop() {
            let Some(step) = self.workflow.steps.iter().find(|step| step.id == id) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            // After `supply` restarts the walk, a step's route is the one it took in this walk. A
            // step that has not run or been reused since has no route yet, so it takes its
            // success transition, not the route of a result from before the restart.
            let chosen = if record.walk.is_some() {
                self.walked()
                    .iter()
                    .rev()
                    .find(|moved| moved.from == id && moved.passed && moved.route.is_none())
                    .map(|moved| moved.to.as_str())
            } else {
                record
                    .results
                    .iter()
                    .rev()
                    .find(|result| {
                        result.step == id
                            && result.passed
                            && !result.interrupted
                            && !result.asked_again
                    })
                    .map(|result| result.next.as_str())
            };
            if let Some(next) = chosen.or(step.transitions.success.as_deref()) {
                todo.push(next);
            }
        }
        seen.len().max(1)
    }
}
