//! The exchanges of an acceptance suite's cases: each request a released client sent and the
//! response to it.
//!
//! A suite's driver writes the exchanges of each case as it saw them. [`Rules::exchange`] makes
//! one comparable: it replaces the values of the run, the secrets, and the values that change
//! from run to run. A run against Azure saves the result as a [`Recording`], and a run against
//! Azure Double compares its own with it through [`Recording::differences`]. Both runs use the
//! same rules, so only a real difference remains.
//!
//! [`Recording::check`] refuses a recording that can hold a secret or an identifier.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;

use regex::{NoExpand, Regex};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

mod private;

pub use private::Search;

/// The file in a suite's directory that holds Azure's exchanges.
pub const RECORDING: &str = "azure-exchanges.json";

/// The file in a suite's directory that holds the rules that make its exchanges comparable.
pub const RULES: &str = "exchange-rules.json";

/// What stands for a secret header's value.
const REDACTED: &str = "{redacted}";

/// A suite's rules file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    /// What the rules are for, for a reader of the file.
    #[serde(rename = "description")]
    _description: String,
    redact: Vec<String>,
    connection: Vec<String>,
    patterns: Vec<Pattern>,
    #[serde(default)]
    headers: Vec<String>,
    #[serde(default)]
    fixed: BTreeMap<String, String>,
    #[serde(default)]
    known: Vec<Known>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pattern {
    pattern: String,
    placeholder: String,
}

/// A place where Azure Double answers something else than Azure on purpose, because Azure's answer
/// would be false for it. The recording keeps Azure's answer, and the comparison requires Azure
/// Double's.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    /// The part of the exchange, such as `response.headers.etag` or `response.body`.
    part: String,
    /// The text in Azure's answer.
    azure: String,
    /// The text that Azure Double answers in its place.
    double: String,
    /// Why the answers differ, for a reader of the file.
    #[serde(rename = "reason")]
    _reason: String,
}

/// The values of one run that its exchanges hold.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Run {
    /// Each placeholder, such as `{account}`, with the value of this run that it stands for.
    #[serde(default)]
    pub replacements: BTreeMap<String, String>,
    /// The secrets of the run, none of which an exchange may hold.
    #[serde(skip)]
    pub secrets: Vec<String>,
}

/// How a suite's exchanges are made comparable, and what its recording may hold.
#[derive(Debug)]
pub struct Rules {
    /// The headers whose values are secret.
    redact: BTreeSet<String>,
    /// The headers that belong to one connection and aren't kept.
    connection: BTreeSet<String>,
    /// Finds a private value, in an exchange and in a recording.
    search: Search,
    /// The patterns of values that change from run to run.
    patterns: Vec<(Regex, String)>,
    /// The headers whose values a recording may hold.
    headers: BTreeSet<String>,
    /// The values that look like a secret or an identifier but are the same in every run, each with
    /// what it is.
    fixed: BTreeMap<String, String>,
    known: Vec<Known>,
}

impl Rules {
    /// Reads a rules file.
    ///
    /// # Errors
    ///
    /// When the text isn't a rules file, a pattern isn't a regular expression, or a known
    /// difference isn't in a response's headers or body.
    pub fn parse(text: &str) -> Result<Self, String> {
        let file: File = serde_json::from_str(text).map_err(|e| format!("invalid rules: {e}"))?;
        let lower = |names: Vec<String>| names.iter().map(|name| name.to_lowercase()).collect();
        let patterns = file
            .patterns
            .into_iter()
            .map(|rule| {
                Regex::new(&rule.pattern)
                    .map(|pattern| (pattern, rule.placeholder))
                    .map_err(|e| format!("invalid pattern: {e}"))
            })
            .collect::<Result<_, _>>()?;
        for known in &file.known {
            let part = known.part.as_str();
            if part != "response.body" && !part.starts_with("response.headers.") {
                return Err(format!(
                    "invalid known difference: {part} isn't a response's header or body"
                ));
            }
            if known.azure.is_empty() {
                return Err(format!(
                    "invalid known difference: {part} has no Azure text"
                ));
            }
        }
        Ok(Self {
            redact: lower(file.redact),
            connection: lower(file.connection),
            search: Search::new(),
            patterns,
            headers: lower(file.headers),
            fixed: file.fixed,
            known: file.known,
        })
    }

    /// One exchange as it is recorded and compared, from the exchange as a driver wrote it.
    ///
    /// A driver writes `request` and `response`, each with `headers` by name, the `body` as text,
    /// and the body's `length` in bytes. A body that isn't UTF-8 is null, with the SHA-256 of
    /// its bytes as `digest`, and is compared by its length and digest. The request also has its
    /// `method` and its `target`, which is the path and query after the service's address, and
    /// the response its `status`.
    ///
    /// # Errors
    ///
    /// When a part of the exchange holds a secret of the run. The error names the part.
    pub fn exchange(&self, raw: &Value, run: &Run) -> Result<Value, String> {
        let request = &raw["request"];
        let response = &raw["response"];
        let target = request["target"].as_str().unwrap_or_default();
        let (sent, sent_headers) = self.message("request", request, run)?;
        let (received, received_headers) = self.message("response", response, run)?;
        Ok(json!({
            "request": {
                "method": request["method"],
                "target": self.normal("request target", target, run)?,
                "headers": sent_headers,
                "body": sent,
            },
            "response": {
                "status": response["status"],
                "headers": received_headers,
                "body": received,
            },
        }))
    }

    /// A message's body and its headers by lowercase name. A `Content-Length` that states the
    /// length of a text body counts the body as it is recorded, so a body with a longer name in it
    /// has the same length in both runs. One that states another length stays as it was sent.
    fn message(
        &self,
        side: &str,
        message: &Value,
        run: &Run,
    ) -> Result<(String, Map<String, Value>), String> {
        let length = message["length"].as_u64().unwrap_or_default();
        let text = message["body"].as_str();
        let body = match text {
            Some(text) => self.normal(&format!("{side} body"), text, run)?,
            None => format!(
                "{{{length} bytes, SHA-256 {}}}",
                message["digest"].as_str().unwrap_or_default()
            ),
        };
        let mut headers = Map::new();
        for (name, value) in message["headers"].as_object().into_iter().flatten() {
            // Every name and value is checked for the run's secrets, also one that isn't kept. The
            // name comes first, because the value's error names it.
            self.normal(&format!("name of a {side} header"), name, run)?;
            let name = name.to_lowercase();
            let value = value.as_str().unwrap_or_default();
            let normal = self.normal(&format!("{side} header {name}"), value, run)?;
            if self.connection.contains(&name) {
                continue;
            }
            let value = if self.redact.contains(&name) {
                REDACTED.to_owned()
            } else if name == "content-length" && text.is_some() && value.parse() == Ok(length) {
                body.len().to_string()
            } else {
                normal
            };
            headers.insert(name, Value::String(value));
        }
        Ok((body, headers))
    }

    /// Replaces the values of the run, longest first, and then each value that changes from run
    /// to run. Fails first when the text holds a secret, so a recording never holds any of it.
    /// `part` names the text in that failure.
    fn normal(&self, part: &str, text: &str, run: &Run) -> Result<String, String> {
        if run
            .secrets
            .iter()
            .any(|secret| self.search.holds(text, secret))
        {
            return Err(format!("the {part} holds a secret of the run"));
        }
        let mut replacements: Vec<_> = run.replacements.iter().collect();
        replacements.sort_by_key(|(_, value)| std::cmp::Reverse(value.len()));
        let mut text = text.to_owned();
        for (placeholder, value) in replacements {
            if !value.is_empty() {
                text = text.replace(value.as_str(), placeholder);
            }
        }
        for (pattern, placeholder) in &self.patterns {
            text = pattern
                .replace_all(&text, NoExpand(placeholder))
                .into_owned();
        }
        Ok(text)
    }
}

/// Azure's exchanges for a suite, which a run against Azure writes into the suite's directory.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recording {
    /// The suite's name.
    pub suite: String,
    /// The Azure region that answered.
    pub region: String,
    /// The release of each client that sent the requests.
    pub versions: BTreeMap<String, String>,
    /// Each case the run against Azure left out, with its reason. Such a case has no exchanges.
    pub skipped: BTreeMap<String, String>,
    /// The exchanges of each case that passed, by the case's ID.
    pub cases: BTreeMap<String, Vec<Value>>,
}

impl Recording {
    /// Reads a recording.
    ///
    /// # Errors
    ///
    /// When the text isn't a recording.
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("invalid recording: {e}"))
    }

    /// Checks that the recording can be public. `private` are the secrets of the run and the names
    /// and IDs of what it used, none of which the recording may hold in any encoding.
    ///
    /// A value that nobody named in advance can be private too. So a header is recorded only if
    /// `rules` list it or its value is only a placeholder, and a value that looks like a GUID, an
    /// address, a host name, or an encoded value only if they list that value.
    ///
    /// # Errors
    ///
    /// When the recording holds something else. The error names the place and not the value.
    pub fn check(&self, rules: &Rules, private: &[String]) -> Result<(), String> {
        let allowed = |place: &str, text: &str| {
            let found = if private.iter().any(|value| rules.search.holds(text, value)) {
                Some("a private value of the run")
            } else {
                rules.search.suspicious(text, &rules.fixed)
            };
            found.map_or(Ok(()), |found| {
                Err(format!(
                    "{place} holds {found}, so the recording can't be public"
                ))
            })
        };
        let rest = [&self.suite, &self.region];
        let named = self.versions.iter().chain(&self.skipped);
        for text in rest
            .into_iter()
            .chain(named.flat_map(|(name, text)| [name, text]))
            .chain(self.cases.keys())
        {
            allowed("The list of clients or cases", text)?;
        }
        for (id, exchanges) in &self.cases {
            for (index, exchange) in exchanges.iter().enumerate() {
                let place = format!("exchange {} of the case {id}", index + 1);
                for name in names(exchange) {
                    allowed(&format!("A name in {place}"), name)?;
                }
                // The search below reads only these, so a value in another place would be missed.
                let is_exchange = exchange.as_object().is_some_and(|sides| {
                    sides.len() == 2
                        && ["request", "response"]
                            .iter()
                            .all(|side| sides.get(*side).is_some_and(Value::is_object))
                });
                if !is_exchange {
                    return Err(format!(
                        "The recording can't be public, because {place} isn't one object with a \
                         request and a response"
                    ));
                }
                for (part, text) in parts(exchange) {
                    allowed(&format!("The {part} in {place}"), &text)?;
                    if let Some((_, header)) = part.split_once(".headers.")
                        && !rules.headers.contains(header)
                        && !only_placeholder(&text)
                    {
                        return Err(format!(
                            "The {part} in {place} is a header that the rules don't list, so the \
                             recording can't be public"
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Each way a case's exchanges with Azure Double differ from Azure's, or from what the known
    /// differences in `rules` require in place of Azure's answer. `installed` holds the
    /// releases of the client that ran the case.
    ///
    /// A recording of another release of a client is one difference, since Azure answered other
    /// requests. So is a recording that names none of the client's releases, and a case that
    /// Azure neither answered nor skipped.
    #[must_use]
    pub fn differences(
        &self,
        rules: &Rules,
        id: &str,
        actual: &[Value],
        installed: &BTreeMap<String, String>,
    ) -> Vec<String> {
        for (client, recorded) in &self.versions {
            if let Some(installed) = installed.get(client)
                && installed != recorded
            {
                return vec![format!(
                    "Azure's recording is of {client} {recorded}, and the client is {installed}. \
                     Record it again with --azure."
                )];
            }
        }
        let stated = |name: &String| installed.contains_key(name);
        if !self.versions.is_empty() && !self.versions.keys().any(stated) {
            let names: Vec<_> = self.versions.keys().map(String::as_str).collect();
            return vec![format!(
                "Azure's recording is of {}, and the suite states the release of none of them \
                 for this client, so the recording can't be told from an old one.",
                names.join(" and ")
            )];
        }
        match self.cases.get(id) {
            Some(recorded) => differences(recorded, actual, &rules.known),
            None if self.skipped.contains_key(id) => Vec::new(),
            None => vec![
                "Azure's recording has no exchanges for the case. Record them with --azure."
                    .to_owned(),
            ],
        }
    }
}

/// Each way `actual` differs from `recorded`: another number of exchanges, or each part of an
/// exchange with another value. A part is the method, the target, the status, a header, or a
/// body. Where `known` has a text of a part, Azure Double must answer the other text instead.
fn differences(recorded: &[Value], actual: &[Value], known: &[Known]) -> Vec<String> {
    if recorded.len() != actual.len() {
        let requests = |exchanges: &[Value]| {
            let all: Vec<_> = exchanges.iter().map(request).collect();
            all.join(", ")
        };
        let count = |exchanges: &[Value]| match exchanges.len() {
            1 => "1 request".to_owned(),
            other => format!("{other} requests"),
        };
        return vec![format!(
            "Azure answered {} ({}), and Azure Double {} ({}).",
            count(recorded),
            requests(recorded),
            count(actual),
            requests(actual)
        )];
    }
    let mut found = Vec::new();
    for (index, (azure, double)) in recorded.iter().zip(actual).enumerate() {
        let (theirs, ours) = (parts(azure), parts(double));
        let names: BTreeSet<_> = theirs.keys().chain(ours.keys()).collect();
        for name in names {
            let (azures, got) = (theirs.get(name), ours.get(name));
            let expected = azures.map(|text| {
                known
                    .iter()
                    .filter(|known| known.part == *name)
                    .fold(text.clone(), |text, known| {
                        text.replace(&known.azure, &known.double)
                    })
            });
            let expected = expected.as_ref();
            if expected != got {
                let source = if expected == azures {
                    "Azure"
                } else {
                    "Azure with the known differences"
                };
                found.push(format!(
                    "exchange {} ({}) {name}: {source} {}, Azure Double {}",
                    index + 1,
                    request(azure),
                    shown(expected, got),
                    shown(got, expected)
                ));
            }
        }
    }
    found
}

/// Whether a header's value is one placeholder, which can be in quotation marks as in `ETag`.
fn only_placeholder(value: &str) -> bool {
    value
        .trim_matches('"')
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

/// Every name in an exchange, at any depth.
fn names(value: &Value) -> Vec<&String> {
    match value {
        Value::Object(fields) => fields
            .iter()
            .flat_map(|(name, value)| iter::once(name).chain(names(value)))
            .collect(),
        Value::Array(values) => values.iter().flat_map(names).collect(),
        _ => Vec::new(),
    }
}

/// An exchange's request, as a difference names it.
fn request(exchange: &Value) -> String {
    let request = &exchange["request"];
    format!(
        "{} {}",
        request["method"].as_str().unwrap_or_default(),
        request["target"].as_str().unwrap_or_default()
    )
}

/// Each part of an exchange by name, such as `response.headers.etag`.
fn parts(exchange: &Value) -> BTreeMap<String, String> {
    let mut parts = BTreeMap::new();
    for side in ["request", "response"] {
        for (field, value) in exchange[side].as_object().into_iter().flatten() {
            let text = |value: &Value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            match value {
                Value::Object(headers) => {
                    for (header, value) in headers {
                        parts.insert(format!("{side}.{field}.{header}"), text(value));
                    }
                }
                other => {
                    parts.insert(format!("{side}.{field}"), text(other));
                }
            }
        }
    }
    parts
}

/// A part's value as a difference prints it, or that the part is absent. A long value is printed
/// from just before the place where it leaves `other`.
fn shown(value: Option<&String>, other: Option<&String>) -> String {
    /// The most characters of a value that a difference prints.
    const MOST: usize = 160;
    let Some(value) = value else {
        return "has none".to_owned();
    };
    let characters: Vec<char> = value.chars().collect();
    if characters.len() <= MOST {
        return format!("{value:?}");
    }
    let same = other.map_or(0, |other| {
        characters
            .iter()
            .zip(other.chars())
            .take_while(|(one, two)| **one == *two)
            .count()
    });
    let start = same.saturating_sub(MOST / 4);
    let part: String = characters[start..].iter().take(MOST).collect();
    format!("{part:?} from character {}", start + 1)
}

#[cfg(test)]
mod tests;
