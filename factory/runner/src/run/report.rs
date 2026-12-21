//! What a dispatch program reported on standard output, which the runner saves as `stdout.log`
//! beside the work order: the spending it measured, whether it started the work, the file it
//! gave the agent in place of a prompt too long for a command line, and why the agent said it
//! was blocked.
use serde_json::Value;
use std::{fs, path::Path};

/// What the dispatch program reported on standard output.
#[derive(Default)]
pub(crate) struct Report {
    /// The last whole-number `spent`; `None` when it reported none.
    pub(crate) spent: Option<u64>,
    /// The last `spending`, when it is a whole number: what the work had spent so far when the
    /// program last said; `None` when it reported none or withdrew it with `null`.
    pub(crate) spending: Option<u64>,
    /// The last `started`.
    pub(crate) started: Option<bool>,
    /// The `reason` on the line that reported `started`.
    pub(crate) reason: Option<String>,
    /// The last text `prompt`: the file the program gave the agent instead of the prompt.
    pub(crate) prompt: Option<String>,
    /// The last text `blocked`: why the agent said it can't do the work, which may name an input.
    pub(crate) blocked: Option<String>,
}

impl Report {
    /// Whether the program said it never started the work and reported no spending. A program
    /// that reports spending did start something, so its attempt counts.
    pub(crate) fn unstarted(&self) -> bool {
        self.started == Some(false) && self.spent.or(self.spending).unwrap_or(0) == 0
    }

    /// Whether the program reported starting the work: it said so, or it reported spending,
    /// which only started work has.
    pub(crate) fn began(&self) -> bool {
        self.started == Some(true) || self.spent.is_some() || self.spending.is_some()
    }
}

/// The program's report: for each field, the last standard output line that is a JSON object
/// with that field.
pub(crate) fn reported(stdout: &Path) -> Report {
    let Ok(text) = fs::read_to_string(stdout) else {
        return Report::default();
    };
    let lines: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .collect();
    let started = lines
        .iter()
        .rev()
        .find(|line| line.get("started").is_some());
    Report {
        spent: lines
            .iter()
            .rev()
            .find_map(|line| line.get("spent")?.as_u64()),
        spending: lines
            .iter()
            .rev()
            .find_map(|line| line.get("spending"))
            .and_then(Value::as_u64),
        started: started.and_then(|line| line["started"].as_bool()),
        reason: started.and_then(|line| line["reason"].as_str().map(str::to_owned)),
        prompt: lines
            .iter()
            .rev()
            .find_map(|line| line.get("prompt")?.as_str().map(str::to_owned)),
        blocked: lines
            .iter()
            .rev()
            .find_map(|line| line.get("blocked")?.as_str().map(str::to_owned)),
    }
}
