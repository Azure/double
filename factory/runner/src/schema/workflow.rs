//! The step contract that every workflow definition declares.
use serde::Deserialize;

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

/// The next target after a checked result.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Transitions {
    pub(crate) success: Option<String>,
    pub(crate) failure: Option<String>,
    #[serde(default)]
    pub(crate) branches: Vec<Branch>,
}

/// A success target taken instead of `success` when a boolean in the checked output is true.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Branch {
    pub(crate) when: String,
    pub(crate) to: String,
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
