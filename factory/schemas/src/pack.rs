use serde::{Deserialize, Serialize};

/// Required text must contain more than whitespace.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub(crate) struct Text(pub(crate) String);

impl TryFrom<String> for Text {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.trim().is_empty() {
            Err("expected nonblank text")
        } else {
            Ok(Self(value))
        }
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    untagged,
    deny_unknown_fields,
    expecting = "a source with location, license and either version or retrieved_on and content"
)]
enum Source {
    Versioned {
        location: Text,
        license: Text,
        version: Text,
    },
    Retrieved {
        location: Text,
        license: Text,
        retrieved_on: Date,
        content: Text,
    },
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "String")]
struct Date(String);

impl TryFrom<String> for Date {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let invalid = "expected source retrieval date YYYY-MM-DD";
        let mut parts = value.split('-');
        let mut number = |width| {
            let part = parts.next().ok_or(invalid)?;
            if part.len() != width || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid);
            }
            part.parse::<u16>().map_err(|_parse_error| invalid)
        };
        let year = number(4)?;
        let month = number(2)?;
        let day = number(2)?;
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            2 => 28 + u16::from(leap),
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => return Err(invalid),
        };
        if parts.next().is_some() || !(1..=days).contains(&day) {
            return Err(invalid);
        }
        Ok(Self(value))
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Client {
    name: Text,
    version: Text,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Case {
    pub(crate) id: Text,
    initial_state: Text,
    action: Text,
    expected_result: Text,
    source: Source,
    comparison_rules: Text,
    api_version: Text,
    conditions: Text,
    pub(crate) client: Option<Client>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reference {
    pub(crate) case: Case,
    pub(crate) result: Text,
    artifact: Text,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClientRun {
    name: Text,
    version: Text,
    pub(crate) result: Text,
    artifact: Text,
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
    pub(crate) implementation: Option<Text>,
    pub(crate) reference: Option<Reference>,
    pub(crate) comparison: Option<Text>,
    pub(crate) released_client: Option<ClientRun>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pack {
    pub(crate) scenarios: Vec<Scenario>,
}
