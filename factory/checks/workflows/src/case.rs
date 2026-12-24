//! Fixture case files: the run to start, the actions to take, and what each action must show.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One case. Paths are relative to the fixtures directory.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Case {
    /// What the case shows, copied into the report.
    pub(crate) description: String,
    /// The spending the run starts with.
    pub(crate) budget: u64,
    /// The run ID, `fixture` when the case names none.
    pub(crate) run: Option<String>,
    /// The workflow inputs the run starts with, by name.
    pub(crate) inputs: BTreeMap<String, String>,
    pub(crate) actions: Vec<Action>,
    /// Every transition the run records, in order, in the report's notation.
    pub(crate) transitions: Vec<String>,
    /// Every repair task the run records, as `step#attempt -> role`, when the case checks them.
    pub(crate) repairs: Option<Vec<String>>,
}

/// One action, with what it must show.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    /// Runs a program in the run's working directory. It must exit with `exit`, 0 by default,
    /// and print `stdout` when given, ignoring surrounding white space.
    Run {
        argv: Vec<String>,
        stdout: Option<String>,
        exit: Option<i32>,
    },
    /// Asks the runner for the next step.
    Next(Next),
    /// Submits an agent step's output and the spending the agent reports. Before it submits,
    /// the check writes an empty file at each of `writes`, given relative to the run's folder,
    /// as the agent writes the files its output cites during its attempt.
    Submit {
        step: String,
        output: String,
        spent: u64,
        passed: bool,
        #[serde(default)]
        writes: Vec<String>,
    },
    /// Stops the runner while it runs the named command step, after the command's effect.
    Interrupt(String),
    /// Supplies a new version of a workflow input.
    Supply {
        input: String,
        file: String,
        changed: bool,
    },
    /// Authorizes more spending.
    Authorize(u64),
    /// Compares the run's budget with each given amount.
    Budget {
        authorized: Option<u64>,
        spent: Option<u64>,
        reserved: Option<u64>,
    },
}

/// What `next` must return. Failure messages print it in the case file's notation.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Next {
    /// A work order for `step`, with the given attempt number and reservation when present.
    Dispatch {
        step: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        attempt: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reserved: Option<u64>,
    },
    /// A block with `cause`, and the given step and diagnosing role when present.
    Blocked {
        cause: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        step: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        role: Option<String>,
    },
    Complete,
}

impl Action {
    /// The action's name in failure messages.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Run { .. } => "run",
            Self::Next(_) => "next",
            Self::Submit { .. } => "submit",
            Self::Interrupt(_) => "interrupt",
            Self::Supply { .. } => "supply",
            Self::Authorize(_) => "authorize",
            Self::Budget { .. } => "budget",
        }
    }
}
