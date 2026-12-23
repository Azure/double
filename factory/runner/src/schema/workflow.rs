//! The step contract that every workflow definition declares.
use serde::Deserialize;
use std::collections::BTreeMap;

/// Transition targets that end the workflow rather than naming a step.
pub(crate) const COMPLETE: &str = "complete";
pub(crate) const BLOCKED: &str = "blocked";

/// Returns the input that `argument` cites when the whole argument is `{input:NAME}`. The runner
/// replaces such an argument with the input's retained file, and the validator checks its name.
pub(crate) fn cited_input(argument: &str) -> Option<&str> {
    argument.strip_prefix("{input:")?.strip_suffix('}')
}

/// A declarative workflow: its inputs, the checks every completed run passes, and its steps.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Workflow {
    pub(crate) name: String,
    pub(crate) inputs: Vec<String>,
    pub(crate) required_checks: Vec<String>,
    pub(crate) start: String,
    /// The budget, in spending units, of a run started without `--budget`.
    pub(crate) budget: Option<u64>,
    pub(crate) steps: Vec<Step>,
}

/// One step. Contract fields are optional here so the validator can name the step that omits one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Step {
    pub(crate) id: String,
    pub(crate) kind: Option<Kind>,
    pub(crate) command: Option<Vec<String>>,
    pub(crate) agent: Option<String>,
    pub(crate) workflow: Option<String>,
    pub(crate) inputs: Option<Vec<String>>,
    /// Earlier steps whose passed outputs the step reads when the run took them, and otherwise
    /// reads as empty.
    #[serde(default)]
    pub(crate) optional_inputs: Vec<String>,
    /// The step reads its own latest passing output, when it has one, as an input named after
    /// itself, so a step that runs again can compare its new output with the one it replaces.
    #[serde(default)]
    pub(crate) reads_own_output: bool,
    /// A check that exits with status 3 after `HEAD` moved, in this attempt or since the first
    /// attempt on the same inputs, asks the step once more for the result that describes the
    /// commit, instead of taking the failure transition and counting the attempt. A commit is
    /// asked about only once. Only an agent step may opt in.
    #[serde(default)]
    pub(crate) ask_again_after_commit: bool,
    /// On a call step, inputs of the called workflow that the runner derives from a value in one
    /// of the step's inputs.
    #[serde(default)]
    pub(crate) derived_inputs: BTreeMap<String, Derived>,
    pub(crate) output_schema: Option<String>,
    pub(crate) validation: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) checks: Vec<String>,
    #[serde(default)]
    pub(crate) transitions: Transitions,
    #[serde(default)]
    pub(crate) limits: Limits,
    pub(crate) after_interruption: Option<Interruption>,
}

impl Step {
    /// The contract the step's result is checked against: the number after `--contract` in its
    /// `validation`. A run keeps its workflow's text, so this is the contract the run pinned.
    pub(crate) fn contract(&self) -> Option<u64> {
        let validation = self.validation.as_ref()?;
        let at = validation
            .iter()
            .position(|argument| argument == "--contract")?;
        validation.get(at + 1)?.parse().ok()
    }
}

/// What performs a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Kind {
    Command,
    Agent,
    Workflow,
}

impl Kind {
    /// The step field that names the command, agent, or workflow, which matches the kind.
    pub(crate) fn field(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Agent => "agent",
            Self::Workflow => "workflow",
        }
    }

    /// The indefinite article that goes before the kind's name.
    pub(crate) fn article(self) -> &'static str {
        match self {
            Self::Agent => "an",
            Self::Command | Self::Workflow => "a",
        }
    }
}

/// A called workflow's input that the runner derives: the value at JSON pointer `at` in the call
/// step's input `from`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Derived {
    pub(crate) from: String,
    pub(crate) at: String,
}

/// The next target after a checked result.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Transitions {
    pub(crate) success: Option<String>,
    pub(crate) failure: Option<String>,
    /// The target taken instead of `failure` when the check exits [`OWN_OUTPUT`].
    pub(crate) output_failure: Option<String>,
    #[serde(default)]
    pub(crate) branches: Vec<Branch>,
}

/// The exit status with which a check says that every defect it found is about the step's own
/// output, which the step can correct without an earlier step's work.
pub(crate) const OWN_OUTPUT: i32 = 4;

impl Transitions {
    /// The target of a failure whose check exited `status`: `output_failure` when the check
    /// exited [`OWN_OUTPUT`] and the step sets one, otherwise `failure`, or `blocked` without one.
    pub(crate) fn failed(&self, status: Option<i32>) -> &str {
        let own = self
            .output_failure
            .as_deref()
            .filter(|_| status == Some(OWN_OUTPUT));
        own.or(self.failure.as_deref()).unwrap_or(BLOCKED)
    }
}

/// A success target taken instead of `success` when the value at `when` in the checked output is
/// `true` or a non-empty array.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Branch {
    pub(crate) when: String,
    pub(crate) to: String,
    /// Makes the branch a route back: `to` reads this step's output as an input named after
    /// this step, answers the array at `when`, and the run returns here when it passes. The
    /// number is how many times the step may route back in a run, all its route backs together,
    /// so every route back on a step sets the same number.
    pub(crate) route_back: Option<u32>,
    /// On a branch to `blocked`, the JSON pointer to the output's block: its cause, the input
    /// whose new version resumes the run, and what clears it.
    pub(crate) hold: Option<String>,
}

impl Workflow {
    /// Whether step `id` has a branch that routes back.
    pub(crate) fn routes_back(&self, id: &str) -> bool {
        self.steps.iter().any(|step| {
            step.id == id
                && step
                    .transitions
                    .branches
                    .iter()
                    .any(|branch| branch.route_back.is_some())
        })
    }

    /// Whether a step routes back to `id`, so `id` reads its own earlier output during a route
    /// back.
    pub(crate) fn routed_to(&self, id: &str) -> bool {
        self.routed_from(id).next().is_some()
    }

    /// Whether step `id` reads its own latest passing output, when it has one.
    pub(crate) fn reads_own_output(&self, id: &str) -> bool {
        self.steps
            .iter()
            .any(|step| step.id == id && step.reads_own_output)
    }

    /// The steps that route back to `id`, whose outputs `id` reads while a route back is active.
    pub(crate) fn routed_from(&self, id: &str) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(move |step| {
            step.transitions
                .branches
                .iter()
                .any(|branch| branch.route_back.is_some() && branch.to == id)
        })
    }
}

/// Bounds on one step: attempts, minutes per attempt, and authorized spending in budget units.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Limits {
    pub(crate) attempts: Option<u32>,
    pub(crate) minutes: Option<u32>,
    pub(crate) spending: Option<u64>,
}

/// How the runner treats a step whose attempt was interrupted before its result was saved.
#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) enum Interruption {
    /// The step changes nothing outside the run, so the runner starts it again.
    #[expect(
        clippy::empty_enum_variants_with_brackets,
        reason = "serde ignores extra fields on a unit variant of an internally tagged enum"
    )]
    Rerun {},
    /// The step changes something outside the run; the command checks whether it took effect.
    Verify { command: Vec<String> },
}
