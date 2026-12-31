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
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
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
    patterns: Vec<Replacement>,
    #[serde(default)]
    headers: Vec<String>,
    #[serde(default)]
    fixed: BTreeMap<String, String>,
    #[serde(default)]
    known: Vec<Known>,
    #[serde(default)]
    repeats: Repeats,
    #[serde(default)]
    pages: Option<Pages>,
    /// The statuses of answers that HTTP gives no body, whose `Content-Length` isn't recorded.
    #[serde(default)]
    bodiless: BTreeSet<u64>,
}

/// The two members of an answer that holds one page of a list: the page's items and the link to
/// the next page, which is null on the last page.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pages {
    items: String,
    next: String,
    /// Patterns of the request targets of lists whose items come in an order that differs from
    /// run to run, such as the order of identifiers that a service makes up.
    #[serde(default, deserialize_with = "expressions")]
    unordered: Vec<Regex>,
}

/// Reads a list of regular expressions.
fn expressions<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Regex>, D::Error> {
    Vec::<String>::deserialize(deserializer)?
        .iter()
        .map(|pattern| Regex::new(pattern).map_err(serde::de::Error::custom))
        .collect()
}

impl Pages {
    /// The text of each item of the page in `body` and the text of its link, or `None` when the
    /// body isn't a page: a JSON object with these two members only.
    fn page(&self, body: &str) -> Option<(Vec<String>, String)> {
        let mut members: BTreeMap<String, Box<RawValue>> = serde_json::from_str(body).ok()?;
        let items = members.remove(&self.items)?;
        let next = members.remove(&self.next)?;
        let items: Vec<Box<RawValue>> = serde_json::from_str(items.get()).ok()?;
        let items = items.iter().map(|item| item.get().to_owned()).collect();
        members.is_empty().then(|| (items, next.get().to_owned()))
    }

    /// The exchanges as a driver wrote them, with the pages of each list joined into one exchange.
    /// The pages are joined before any value is replaced, while each body is still JSON. The
    /// items of an unordered list are then put in the order of `comparable`, their text as it is
    /// compared, so two runs give them in the same order.
    fn lists(&self, raw: &[Value], comparable: impl Fn(&str) -> String) -> Vec<Value> {
        let mut kept: Vec<Value> = Vec::new();
        for exchange in raw {
            let joined = kept.last().and_then(|list| self.joined(list, exchange));
            match (joined, kept.last_mut()) {
                (Some(joined), Some(last)) => *last = joined,
                _ => kept.push(exchange.clone()),
            }
        }
        for list in &mut kept {
            let unordered = list["request"]["target"]
                .as_str()
                .is_some_and(|target| self.unordered.iter().any(|one| one.is_match(target)));
            let page = list["response"]["body"]
                .as_str()
                .filter(|_| unordered)
                .and_then(|body| self.page(body));
            if let Some((mut items, next)) = page {
                items.sort_by_cached_key(|item| comparable(item));
                list["response"]["body"] = Value::from(self.body(&items, &next));
            }
        }
        kept
    }

    /// The text of a list's answer with `items` and the link `next`.
    fn body(&self, items: &[String], next: &str) -> String {
        format!(
            "{{{}:[{}],{}:{next}}}",
            Value::from(self.items.as_str()),
            items.join(","),
            Value::from(self.next.as_str()),
        )
    }

    /// `page`, the exchange that asks for the next page of the list `list` holds so far, joined
    /// to it: the list's request, and the page's answer with the items of both. `None` when
    /// `page` doesn't ask for what `list` links to.
    fn joined(&self, list: &Value, page: &Value) -> Option<Value> {
        let (mut items, link) = self.page(list["response"]["body"].as_str()?)?;
        let link: String = serde_json::from_str(&link).ok()?;
        let target = page["request"]["target"].as_str()?;
        let asked = list["request"]["method"] == page["request"]["method"]
            && !target.is_empty()
            && link.ends_with(target);
        let (more, next) = self.page(page["response"]["body"].as_str().filter(|_| asked)?)?;
        items.extend(more);
        let body = self.body(&items, &next);
        let mut joined = page.clone();
        joined["request"] = list["request"].clone();
        for (name, length) in joined["response"]["headers"]
            .as_object_mut()
            .into_iter()
            .flatten()
        {
            if name.eq_ignore_ascii_case("content-length") {
                *length = Value::from(body.len().to_string());
            }
        }
        joined["response"]["length"] = Value::from(body.len());
        joined["response"]["body"] = Value::from(body);
        Some(joined)
    }
}

/// Whether `next` asks again what `before` asked, as a driver wrote both: the same method,
/// target, body or its digest, and header names, before any value is replaced. So reads of two
/// versions aren't one request, and neither are a request without a token and the same request
/// with one.
/// A `GET` asked again is a client that waits for an answer to change. Any other request counts
/// only after an answer that says to try again, a `429` or a `5xx` status, so two equal writes
/// that both took effect stay two exchanges.
fn asked_again(before: &Value, next: &Value) -> bool {
    let names = |exchange: &Value| -> BTreeSet<String> {
        let headers = exchange["request"]["headers"].as_object();
        headers
            .into_iter()
            .flat_map(|headers| headers.keys())
            .map(|name| name.to_lowercase())
            .collect()
    };
    let same = ["method", "target", "body", "digest"]
        .iter()
        .all(|part| before["request"][part] == next["request"][part])
        && names(before) == names(next);
    let status = before["response"]["status"].as_u64().unwrap_or_default();
    same && (next["request"]["method"] == "GET" || status == 429 || status >= 500)
}

/// Which exchanges are kept when a client sends the same request several times in a row.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Repeats {
    /// Every exchange.
    #[default]
    All,
    /// The last one, of a read asked again or of any request asked again after an answer that
    /// says to try again. A client that polls or tries again gets its lasting answer last, and
    /// how often it asked before that differs from run to run.
    Last,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    pattern: String,
    placeholder: String,
    /// A placeholder that the request's or the answer's body must hold, such as `{unique}`. The
    /// pattern then replaces header values only, such as the digest of a body that differs in each
    /// run. The digest of any other body is recorded and compared.
    #[serde(default)]
    body: Option<String>,
}

/// A pattern of values that change from run to run.
#[derive(Debug)]
struct Changing {
    pattern: Regex,
    placeholder: String,
    /// The placeholder that a body must hold for the pattern to replace the exchange's headers.
    body: Option<String>,
}

impl Changing {
    fn replace(&self, text: &str) -> String {
        self.pattern
            .replace_all(text, NoExpand(&self.placeholder))
            .into_owned()
    }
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
    patterns: Vec<Changing>,
    /// The headers whose values a recording may hold.
    headers: BTreeSet<String>,
    /// The values that look like a secret or an identifier but are the same in every run, each with
    /// what it is.
    fixed: BTreeMap<String, String>,
    known: Vec<Known>,
    repeats: Repeats,
    pages: Option<Pages>,
    bodiless: BTreeSet<u64>,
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
                    .map(|pattern| Changing {
                        pattern,
                        placeholder: rule.placeholder,
                        body: rule.body,
                    })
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
            repeats: file.repeats,
            pages: file.pages,
            bodiless: file.bodiless,
        })
    }

    /// The exchanges of one case as they are recorded and compared, from the exchanges as a
    /// driver wrote them, in order. With `"repeats": "last"` in the rules, a request that the
    /// client asks again leaves only the last exchange, also when it asks for one page of a list
    /// again. With `pages` in the rules, the pages of
    /// one list are one exchange that holds every item, because a service chooses where a page
    /// ends, and the items of a list that `pages` names as unordered are in the order of their
    /// comparable text.
    ///
    /// # Errors
    ///
    /// When a part of an exchange holds a secret of the run. The error names the part.
    pub fn case(&self, raw: &[Value], run: &Run) -> Result<Vec<Value>, String> {
        // An item that holds a secret is refused when its exchange is made comparable.
        let comparable = |item: &str| {
            self.normal("item", item, run)
                .unwrap_or_else(|_| item.to_owned())
        };
        // Only the last answer to a request asked again is kept, and a joined list keeps only the
        // last page's headers and link, so every exchange is checked for secrets first.
        for raw in raw {
            self.exchange(raw, run)?;
        }
        // A page asked again is dropped before the pages are joined, so a retry between two pages
        // doesn't split their list. A whole list asked again is dropped after.
        let mut kept = self.lasting(raw);
        if let Some(pages) = &self.pages {
            kept = self.lasting(&pages.lists(&kept, comparable));
        }
        kept.iter().map(|raw| self.exchange(raw, run)).collect()
    }

    /// `raw` without each exchange that the client asked again right after, when the rules keep
    /// only the last.
    fn lasting(&self, raw: &[Value]) -> Vec<Value> {
        let mut kept: Vec<Value> = Vec::new();
        for raw in raw {
            match kept.last_mut() {
                Some(last) if self.repeats == Repeats::Last && asked_again(last, raw) => {
                    *last = raw.clone();
                }
                _ => kept.push(raw.clone()),
            }
        }
        kept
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
        let (sent, mut sent_headers) = self.message("request", request, run)?;
        let (received, mut received_headers) = self.message("response", response, run)?;
        // A service may state the length of an answer that HTTP gives no body, and a server's
        // HTTP library may leave it out.
        if response["status"]
            .as_u64()
            .is_some_and(|status| self.bodiless.contains(&status))
        {
            received_headers.remove("content-length");
        }
        for changing in &self.patterns {
            if let Some(body) = &changing.body
                && (sent.contains(body) || received.contains(body))
            {
                for value in sent_headers
                    .values_mut()
                    .chain(received_headers.values_mut())
                {
                    *value = Value::from(changing.replace(value.as_str().unwrap_or_default()));
                }
            }
        }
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
        for changing in self.patterns.iter().filter(|one| one.body.is_none()) {
            text = changing.replace(&text);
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
    /// A case that Azure neither answered nor skipped is one difference. A case that Azure
    /// skipped has none.
    ///
    /// # Errors
    ///
    /// Why the case isn't compared: the recording is of another release of a client, so Azure
    /// answered other requests, or it names none of the client's releases.
    pub fn differences(
        &self,
        rules: &Rules,
        id: &str,
        actual: &[Value],
        installed: &BTreeMap<String, String>,
    ) -> Result<Vec<String>, String> {
        let recorded = self.cases.get(id);
        if recorded.is_none() && self.skipped.contains_key(id) {
            return Ok(Vec::new());
        }
        for (client, recorded) in &self.versions {
            if let Some(installed) = installed.get(client)
                && installed != recorded
            {
                return Err(format!(
                    "Azure's recording is of {client} {recorded}, and the client is {installed}. \
                     Record it again with --azure to compare."
                ));
            }
        }
        let stated = |name: &String| installed.contains_key(name);
        if !self.versions.is_empty() && !self.versions.keys().any(stated) {
            let names: Vec<_> = self.versions.keys().map(String::as_str).collect();
            return Err(format!(
                "Azure's recording is of {}, and the suite states the release of none of them \
                 for this client. Add the one this client uses to its `versions` in suite.toml \
                 to compare.",
                names.join(" and ")
            ));
        }
        Ok(recorded.map_or_else(
            || {
                vec![
                    "Azure's recording has no exchanges for the case. Record them with --azure."
                        .to_owned(),
                ]
            },
            |recorded| differences(recorded, actual, &rules.known),
        ))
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
