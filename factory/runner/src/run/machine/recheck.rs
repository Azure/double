//! `revalidate`: checks each passing result again with the check programs found now, and sends
//! a step whose check fails to repair as if its first check had failed.
use super::{
    Run,
    calls::{beside, caller},
    finish::failure_target,
    pins::Started,
    process::{checked, limit, locate, reports},
    reask::{OWN_OUTPUT, UNPROVISIONED, exit_status},
};
use crate::run::{
    digest,
    record::{Change, Check, Recheck, Repair, Revalidated, Status, add_reports},
};
use std::{collections::BTreeSet, fs};

/// A result to check again: its index, the check's arguments, the output it reads, and the
/// program that checks it.
type Planned = (usize, Vec<String>, String, Check);

impl Run {
    /// Runs the check of each step's result that the current walk ran or reused, or, for a step
    /// the walk hasn't reached, its latest result, when that result passed, or only step
    /// `only`'s, in record order, and stops at the first that fails. A failure records a repair
    /// task, makes that result failing, takes the step's failure transition, and makes every
    /// later passing result that read the rejected output, directly or through another such
    /// result, failing too, so those steps run again. Earlier steps and the budget don't change.
    /// The record keeps `command` with what it checked either way. Returns what changed and,
    /// when a check failed, where its failure transition sent the run. Nothing is recorded when
    /// a step can't be checked, or when a check program's file changed after it was read.
    pub(crate) fn revalidate(
        &mut self,
        only: Option<&str>,
        command: Vec<String>,
    ) -> Result<(Change, Option<String>), String> {
        if let Some(pending) = &self.record.pending {
            if pending.checking.is_some() {
                return Err(format!(
                    "step `{}`'s work finished and its result waits for its check; {}, then run \
                     `revalidate` again.",
                    pending.step,
                    self.awaited()
                ));
            }
            return Err(format!(
                "step `{}` is waiting for its result. Record it with `runner submit` or end it \
                 with `runner settle`, then run `revalidate` again.",
                pending.step
            ));
        }
        if let Some(id) = only {
            self.step(id)?;
        }
        // Each step at any depth that has a result: the result the current walk ran or reused,
        // or its latest result, when that result passed.
        let mut seen = BTreeSet::new();
        let chosen: Vec<usize> = (0..self.record.results.len())
            .rev()
            .filter_map(|index| {
                let step = &self.record.results[index].step;
                (only.is_none_or(|id| id == step) && seen.insert(step.clone()))
                    .then(|| self.record.walked.get(step).copied().unwrap_or(index))
            })
            .filter(|&index| self.record.results[index].passed)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if let (Some(id), true) = (only, chosen.is_empty()) {
            return Err(format!("step `{id}` has no passing result to check again"));
        }
        let planned = self.planned(&chosen)?;
        let mut steps = Vec::new();
        for (index, argv, output, check) in planned {
            let result = &self.record.results[index];
            let step = self.step(&result.step)?;
            let bytes = fs::read(self.store.path(&output)).map_err(|error| error.to_string())?;
            let ended = match self.run_check(&check, &argv, Some(&bytes), limit(step)?) {
                Started::Ran(ended) => ended,
                Started::Changed(now) => {
                    return Err(format!(
                        "check-binary-changed: the check program `{}` for step `{}` changed \
                         after `revalidate` read it: `{}` had SHA-256 {} and now has {}. \
                         Nothing was recorded; confirm the new file and run `runner pin`, then \
                         run `revalidate` again.",
                        check.program,
                        result.step,
                        check.path.display(),
                        check.sha256,
                        now.sha256,
                    ));
                }
            };
            let status = exit_status(&ended);
            let reported = reports(&ended);
            let failure = checked(&step.id, &argv, ended).1;
            if let Some(detail) = failure.as_ref().filter(|_| status == Some(UNPROVISIONED)) {
                return Err(format!(
                    "{detail}\nThe check couldn't provision its environment. Nothing was \
                     recorded; repair it, then run `revalidate` again."
                ));
            }
            let own_output = status == Some(OWN_OUTPUT);
            let next = failure
                .as_ref()
                .map(|_| beside(&result.step, failure_target(step, own_output)));
            steps.push(Recheck {
                step: result.step.clone(),
                attempt: result.attempt,
                output,
                check,
                passed: failure.is_none(),
                next: next.clone(),
            });
            add_reports(&mut self.record.results[index].reports, reported);
            if let (Some(actual), Some(next)) = (failure, next) {
                let reset = self.reject(index, &argv, actual, &next);
                let change = Change::Revalidate { steps, reset };
                self.record
                    .invocations
                    .push(super::evidence::invocation(command, Some(change.clone()))?);
                self.record.status = Status::Running;
                self.record.blocked = None;
                let from = self.record.results[index].step.clone();
                self.advance(&from, next.clone(), false, false, None, None)?;
                return Ok((change, Some(next)));
            }
        }
        let change = Change::Revalidate {
            steps,
            reset: Vec::new(),
        };
        self.invoked(command, Some(change.clone()))?;
        Ok((change, None))
    }

    /// For each of the results at `chosen`, the check's arguments, the output it reads, and the
    /// program found for it now with the file's SHA-256. Fails on the first step whose program
    /// can't be found or read, before any check runs.
    fn planned(&self, chosen: &[usize]) -> Result<Vec<Planned>, String> {
        let mut planned = Vec::new();
        for &index in chosen {
            let result = &self.record.results[index];
            let (workflow, step) = self.located(&result.step)?;
            let output = result.output.clone().ok_or_else(|| {
                format!("step `{}` passed without a retained output", result.step)
            })?;
            let argv = self.expand(
                workflow,
                step,
                step.validation.as_deref().unwrap_or_default(),
                &result.inputs,
                Some(&output),
            );
            let program = argv.first().cloned().unwrap_or_default();
            let path = locate(&program, &self.record.workdir).ok_or_else(|| {
                format!(
                    "can't find the check program `{program}` for step `{}`",
                    result.step
                )
            })?;
            let bytes = fs::read(&path)
                .map_err(|error| format!("can't read `{}`: {error}", path.display()))?;
            let sha256 = digest::sha256(&bytes);
            let check = Check {
                program,
                path,
                sha256,
            };
            self.refuse_changed(&result.step, &check)?;
            planned.push((index, argv, output, check));
        }
        Ok(planned)
    }

    /// Makes result `index` failing with a repair task, as if its check had just failed with
    /// `actual`, and every later passing result that read its output, directly or through
    /// another, pending again. Returns the steps of the results made pending, once each.
    fn reject(
        &mut self,
        index: usize,
        validation: &[String],
        actual: String,
        next: &str,
    ) -> Vec<String> {
        let result = &self.record.results[index];
        let step = self.step(&result.step).ok();
        let role = step.map_or_else(|| "Noor".to_owned(), |step| self.role(step, next));
        self.record.repairs.push(Repair {
            step: result.step.clone(),
            attempt: result.attempt,
            inputs: result.inputs.clone(),
            expected: format!("`{}` exits with status 0", validation.join(" ")),
            actual,
            artifacts: result.output.iter().cloned().collect(),
            role,
        });
        let result = &mut self.record.results[index];
        result.passed = false;
        next.clone_into(&mut result.next);
        result.revalidated = Some(Revalidated::Failed);
        let mut revoked: BTreeSet<String> = result.output.iter().cloned().collect();
        let mut callers = BTreeSet::new();
        add_callers(&result.step, &mut callers);
        let mut reset = Vec::new();
        for later in self.record.results.iter_mut().skip(index + 1) {
            // A call step's result returns an output of its workflow, so it falls with any
            // result of that workflow.
            let read = later.inputs.values().any(|cited| revoked.contains(cited));
            if read && let Some(recovery) = &later.recovery {
                revoked.insert(recovery.clone());
                later.revalidated = Some(Revalidated::Reset);
            }
            if later.passed && (read || callers.contains(&later.step)) {
                later.passed = false;
                later.revalidated = Some(Revalidated::Reset);
                revoked.extend(later.output.iter().cloned());
                add_callers(&later.step, &mut callers);
                if !reset.contains(&later.step) {
                    reset.push(later.step.clone());
                }
            }
        }
        reset
    }
}

/// Adds each call step that runs step `path`, directly or through another, to `callers`.
fn add_callers(mut path: &str, callers: &mut BTreeSet<String>) {
    while let Some(call) = caller(path) {
        callers.insert(call.to_owned());
        path = call;
    }
}
