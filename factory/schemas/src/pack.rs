use factory_schemas::{Date, Source, Text};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Client {
    name: Text,
    version: Text,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    Positive,
    Negative,
    StateTransition,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    untagged,
    expecting = "expected_result as nonblank text, or an object with status undetermined or disputed and an investigation"
)]
enum Expectation {
    Known(Text),
    Open(Question),
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "lowercase", deny_unknown_fields)]
enum Question {
    Undetermined {
        investigation: Text,
    },
    Disputed {
        investigation: Text,
        conflicting_sources: Vec<Source>,
    },
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Case {
    pub(crate) id: Text,
    kind: Kind,
    initial_state: Text,
    action: Text,
    expected_result: Expectation,
    source: Source,
    comparison_rules: Text,
    api_version: Text,
    conditions: Text,
    pub(crate) client: Option<Client>,
}

impl Case {
    pub(crate) fn source_location(&self) -> &str {
        self.source.location()
    }

    pub(crate) fn investigation(&self) -> Result<Option<(&'static str, &str)>, &'static str> {
        match &self.expected_result {
            Expectation::Known(_) => Ok(None),
            Expectation::Open(Question::Undetermined { investigation }) => {
                Ok(Some(("undetermined", investigation.as_str())))
            }
            Expectation::Open(Question::Disputed {
                investigation,
                conflicting_sources,
            }) => {
                if conflicting_sources.is_empty()
                    || conflicting_sources
                        .iter()
                        .any(|source| source == &self.source)
                {
                    return Err(
                        "conflicting_sources must identify a source distinct from the case source",
                    );
                }
                Ok(Some(("disputed", investigation.as_str())))
            }
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Execution {
    pub(crate) result: Text,
    pub(crate) artifact: Text,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reference {
    pub(crate) case: Case,
    pub(crate) run_id: Text,
    executed_on: Date,
    pub(crate) result: Text,
    pub(crate) artifact: Text,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClientRun {
    name: Text,
    version: Text,
    pub(crate) result: Text,
    pub(crate) artifact: Text,
}

impl ClientRun {
    pub(crate) fn matches(&self, target: &Client) -> bool {
        self.name == target.name && self.version == target.version
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Scenario {
    pub(crate) case: Case,
    pub(crate) implementation: Option<Execution>,
    pub(crate) reference: Option<Reference>,
    pub(crate) comparison: Option<Execution>,
    pub(crate) released_client: Option<ClientRun>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pack {
    pub(crate) scenarios: Vec<Scenario>,
}
