//! A store's key-values, their locks, and their revisions: the seven operations of the App
//! Configuration data-plane specification at `2026-04-01` that the provider serves.
//!
//! A key-value is identified by its key and label; a request names no label with an omitted or
//! empty `label` or with `%00`. Each write gives the key-value a new `etag` and the service
//! clock's time as `last_modified`, and adds a revision. `If-Match` and `If-None-Match` decide a
//! conditional request: a failed condition answers `412`, an unchanged read `304`, and a missing
//! key-value `404`, all with no body, because the documentation gives only their status. A write
//! to a locked key-value answers `409` with the `key-locked` problem that
//! [Key-value](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value)
//! documents. Lists come in pages of [`PAGE`] items, with the next page's link in `@nextLink` and
//! in a `Link` header with `rel="next"`, relative to the store's endpoint.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::http::{HeaderMap, HeaderValue, StatusCode};
use azure_double_provider::{Call, Response};
use azure_double_state::{Precondition, Store};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::filter::{self, Filter};
use super::routes::SettingsRoute;
use super::wire;

/// The one version of the data-plane specification the store serves, which
/// `Azure.Data.AppConfiguration` 1.11.2 sends by default.
const API_VERSION: &str = "2026-04-01";

/// The items in each page of a list. Azure's page size isn't documented, so this is Azure
/// Double's own choice within the documented paging contract.
const PAGE: usize = 100;

/// The fields a key-value has, which `$select` can list.
const FIELDS: [&str; 9] = [
    "etag",
    "key",
    "label",
    "content_type",
    "description",
    "value",
    "tags",
    "locked",
    "last_modified",
];

/// One key-value as a client reads it.
#[derive(Clone)]
struct Setting {
    key: String,
    label: Option<String>,
    content_type: Option<String>,
    description: Option<String>,
    value: Option<String>,
    tags: Map<String, Value>,
    locked: bool,
    etag: String,
    modified: SystemTime,
}

impl Setting {
    /// The key-value's JSON, with only `fields` when the request selected some.
    fn document(&self, fields: Option<&[String]>) -> Value {
        let mut all = Map::new();
        for name in FIELDS {
            let value = match name {
                "etag" => json!(self.etag),
                "key" => json!(self.key),
                "label" => json!(self.label),
                "content_type" => json!(self.content_type),
                "description" => json!(self.description),
                "value" => json!(self.value),
                "tags" => Value::Object(self.tags.clone()),
                "locked" => json!(self.locked),
                _ => json!(wire::iso8601(self.modified)),
            };
            if fields.is_none_or(|fields| fields.iter().any(|field| field == name)) {
                all.insert(name.to_owned(), value);
            }
        }
        Value::Object(all)
    }

    /// A `200` with the key-value, its `ETag`, and its `Last-Modified` time.
    fn answer(&self, fields: Option<&[String]>) -> Response {
        let mut response = wire::body(StatusCode::OK, wire::KEY_VALUE, &self.document(fields));
        self.headers(&mut response);
        response
    }

    fn headers(&self, response: &mut Response) {
        wire::set_header(response, "etag", &format!("\"{}\"", self.etag));
        wire::set_header(
            response,
            "last-modified",
            &httpdate::fmt_http_date(self.modified),
        );
    }
}

/// The request's query parameters, decoded, with their names in lowercase.
struct Query {
    pairs: Vec<(String, String)>,
    raw: Vec<(String, String)>,
}

impl Query {
    fn read(call: &Call<'_>) -> Self {
        let mut pairs = Vec::new();
        let mut raw = Vec::new();
        for pair in call.request.uri().query().unwrap_or_default().split('&') {
            if pair.is_empty() {
                continue;
            }
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            pairs.push((wire::decode(name).to_ascii_lowercase(), wire::decode(value)));
            raw.push((name.to_owned(), value.to_owned()));
        }
        Self { pairs, raw }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
    }

    /// The label a request names: `None` when it leaves `label` out, sends it empty, or sends
    /// `%00`.
    fn label(&self) -> Option<String> {
        self.get("label")
            .filter(|label| !label.is_empty() && *label != "\0")
            .map(str::to_owned)
    }

    /// The fields `$select` names, or `None` when the request leaves it out. A name that no field
    /// has is refused, which is Azure Double's own choice: Azure's answer isn't documented.
    fn fields(&self) -> Result<Option<Vec<String>>, Response> {
        let Some(names) = self.get("$select") else {
            return Ok(None);
        };
        let mut fields = Vec::new();
        for name in names.split(',') {
            let name = name.trim().to_ascii_lowercase();
            if !FIELDS.contains(&name.as_str()) {
                return Err(wire::invalid_argument(
                    "$select",
                    &format!("$select: '{name}' isn't a field of a key-value."),
                ));
            }
            fields.push(name);
        }
        Ok(Some(fields))
    }

    /// The filter in the parameter `name`, or `None` when the request leaves it out. `leading`
    /// allows a `*` before other text.
    fn filter(&self, name: &str, leading: bool) -> Result<Option<Filter>, Response> {
        self.get(name)
            .map(|text| {
                Filter::parse(text, leading)
                    .map_err(|detail| wire::invalid_argument(name, &format!("{name}{detail}")))
            })
            .transpose()
    }

    /// The place in a list that `after` continues from, or `None` for the first page.
    fn after<T: DeserializeOwned>(&self) -> Result<Option<T>, Response> {
        self.get("after")
            .map(|token| {
                URL_SAFE_NO_PAD
                    .decode(token)
                    .ok()
                    .and_then(|place| serde_json::from_slice(&place).ok())
                    .ok_or_else(invalid_after)
            })
            .transpose()
    }

    /// The query of the next page's link: this query without `after`, then `after=<token>`.
    fn next(&self, token: &str) -> String {
        let mut parts: Vec<String> = self
            .raw
            .iter()
            .filter(|(name, _)| !wire::decode(name).eq_ignore_ascii_case("after"))
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        parts.push(format!("after={token}"));
        parts.join("&")
    }
}

/// The `400` for an `after` that can't be read, or that belongs to another store or list.
fn invalid_after() -> Response {
    wire::invalid_argument(
        "after",
        "The after token doesn't name a position in this list.",
    )
}

/// Refuses a request for something the store doesn't do, which would otherwise succeed with the
/// wrong answer: a version other than [`API_VERSION`], with the `400` that
/// [Versioning](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-versioning)
/// documents, a parameter that appears twice, or a parameter of the specification that the store
/// doesn't model, with a `501` that names it. `Sync-Token` asks for a read as fresh as an earlier
/// write, which every read here is, so it needs no refusal.
fn refuse(call: &Call<'_>, route: SettingsRoute<'_>, query: &Query) -> Option<Response> {
    let path = call.request.uri().path();
    let mut versions = query
        .pairs
        .iter()
        .filter(|(name, _)| name == "api-version")
        .map(|(_, value)| value.as_str());
    let Some(version) = versions.next() else {
        return Some(wire::invalid_version(
            "API version is not specified",
            "An API version is required, but was not specified.",
        ));
    };
    if let Some(other) = versions.find(|other| *other != version) {
        return Some(wire::invalid_version(
            "Ambiguous API version",
            &format!(
                "The following API versions were requested: {version}, {other}. At most, only a single API version may be specified. Please update the intended API version and retry the request."
            ),
        ));
    }
    if version != API_VERSION {
        return Some(wire::invalid_version(
            "Unsupported API version",
            &format!(
                "The HTTP resource that matches the request URI '{path}' does not support the API version '{version}'."
            ),
        ));
    }
    let repeated = ["key", "label", "$select", "after"]
        .into_iter()
        .find(|name| {
            query
                .pairs
                .iter()
                .filter(|(found, _)| found == name)
                .count()
                > 1
        });
    if let Some(name) = repeated {
        return Some(wire::invalid_argument(
            name,
            &format!("{name}: The parameter appears more than once."),
        ));
    }
    let (parameters, headers): (&[&str], &[&str]) = match route {
        SettingsRoute::List { .. } => (
            &["tags", "snapshot"],
            &["accept-datetime", "if-match", "if-none-match"],
        ),
        SettingsRoute::Get { .. } => (&["tags"], &["accept-datetime"]),
        SettingsRoute::Revisions { .. } => (&["tags"], &["accept-datetime", "range"]),
        SettingsRoute::Put { .. }
        | SettingsRoute::Delete { .. }
        | SettingsRoute::Lock { .. }
        | SettingsRoute::Unlock { .. } => (&[], &[]),
    };
    let parameter = parameters
        .iter()
        .find(|name| query.get(name).is_some())
        .or_else(|| {
            headers
                .iter()
                .find(|name| call.request.headers().contains_key(**name))
        })?;
    Some(wire::problem(
        StatusCode::NOT_IMPLEMENTED,
        "about:blank",
        "Not implemented",
        parameter,
        &format!(
            "Azure Double doesn't emulate {parameter} on {} {path}.",
            call.request.method()
        ),
    ))
}

/// The `If-Match` and `If-None-Match` conditions of a request, each `None` when it's not sent.
/// `If-Match` compares entity tags strongly and `If-None-Match` weakly, as RFC 9110 sections
/// 13.1.1 and 13.1.2 say, so a weak tag in `If-Match` matches nothing.
struct Conditions {
    if_match: Option<Condition>,
    if_none_match: Option<Condition>,
}

impl Conditions {
    fn read(headers: &HeaderMap) -> Result<Self, Response> {
        Ok(Self {
            if_match: Condition::read(headers, "if-match")?,
            if_none_match: Condition::read(headers, "if-none-match")?,
        })
    }

    /// Whether `If-Match` allows a request for the key-value with `etag`, or for a missing one.
    fn matches(&self, etag: Option<&str>) -> bool {
        self.if_match
            .as_ref()
            .is_none_or(|condition| etag.is_some_and(|etag| condition.names(etag, false)))
    }

    /// Whether `If-None-Match` names the key-value with `etag`.
    fn excludes(&self, etag: Option<&str>) -> bool {
        self.if_none_match
            .as_ref()
            .is_some_and(|condition| etag.is_some_and(|etag| condition.names(etag, true)))
    }

    /// Whether both conditions allow a write to the key-value with `etag`, or to a missing one.
    fn allow(&self, etag: Option<&str>) -> bool {
        self.matches(etag) && !self.excludes(etag)
    }
}

/// What one conditional header names.
enum Condition {
    /// Every key-value that exists.
    Any,
    /// The key-values with one of these entity tags.
    Tags(Vec<Tag>),
}

/// An entity tag, without its quotes.
struct Tag {
    weak: bool,
    text: Vec<u8>,
}

/// `text` from its first byte that isn't one of `skipped`.
fn skip<'a>(mut text: &'a [u8], skipped: &[u8]) -> &'a [u8] {
    while let [first, rest @ ..] = text
        && skipped.contains(first)
    {
        text = rest;
    }
    text
}

impl Condition {
    /// The condition in every header `name`, which together make one list, or `None` when the
    /// request sent none. A value that is neither `*` nor a list of quoted entity tags is
    /// refused, which is Azure Double's own choice: Azure's answer isn't documented.
    fn read(headers: &HeaderMap, name: &str) -> Result<Option<Self>, Response> {
        let values: Vec<&[u8]> = headers
            .get_all(name)
            .iter()
            .map(HeaderValue::as_bytes)
            .collect();
        if values.is_empty() {
            return Ok(None);
        }
        Self::parse(&values.join(&b',')).map(Some).ok_or_else(|| {
            wire::invalid_argument(
                name,
                &format!("{name}: Send * or a list of entity tags in double quotes."),
            )
        })
    }

    /// Reads bytes, because an entity tag may hold bytes that aren't text.
    fn parse(text: &[u8]) -> Option<Self> {
        if text.trim_ascii() == b"*" {
            return Some(Self::Any);
        }
        let mut tags = Vec::new();
        let mut rest = text;
        loop {
            rest = skip(rest, b" \t,");
            if rest.is_empty() {
                break;
            }
            let (weak, quoted) = rest
                .strip_prefix(b"W/")
                .map_or((false, rest), |quoted| (true, quoted));
            // A comma inside the quotes is part of the tag.
            let quoted = quoted.strip_prefix(b"\"")?;
            let (tag, after) = quoted.split_at(quoted.iter().position(|byte| *byte == b'"')?);
            // [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-8.8.3) allows no space, tab,
            // or other control character between the quotes.
            if !tag
                .iter()
                .all(|byte| matches!(byte, 0x21 | 0x23..=0x7E | 0x80..=0xFF))
            {
                return None;
            }
            rest = skip(after.strip_prefix(b"\"")?, b" \t");
            if !rest.is_empty() && !rest.starts_with(b",") {
                return None;
            }
            tags.push(Tag {
                weak,
                text: tag.to_owned(),
            });
        }
        match tags.as_slice() {
            [] => None,
            // [Set key (conditionally)](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value#set-key-conditionally)
            // sends the wildcard in quotes, where RFC 9110 has it bare.
            [only] if !only.weak && only.text == b"*" => Some(Self::Any),
            _ => Some(Self::Tags(tags)),
        }
    }

    /// Whether this names the key-value with `etag`. Only a `weak` comparison takes weak tags.
    fn names(&self, etag: &str, weak: bool) -> bool {
        match self {
            Self::Any => true,
            Self::Tags(tags) => tags
                .iter()
                .any(|tag| tag.text == etag.as_bytes() && (weak || !tag.weak)),
        }
    }
}

/// The `409` for a change to a locked key-value.
fn locked(key: &str) -> Response {
    wire::problem(
        StatusCode::CONFLICT,
        "https://azconfig.io/errors/key-locked",
        &format!("Modifying key '{key}' is not allowed"),
        key,
        "The key is read-only. To allow modification unlock it first.",
    )
}

/// The key under which the state store keeps a store's key-value. The label's length keeps the
/// parts apart, whatever characters the key and label hold.
fn entry(store: &str, key: &str, label: Option<&str>) -> String {
    let label = label.map_or_else(
        || "-".to_owned(),
        |label| format!("{}:{label}", label.len()),
    );
    format!("{store}\u{1}{label}\u{1}{key}")
}

pub(crate) struct Settings {
    values: Arc<Store<Setting>>,
    revisions: Arc<Store<Setting>>,
    clock: ServiceClock,
    seed: u64,
    writes: AtomicU64,
}

impl Settings {
    /// No key-values. Their entity tags come from `seed`.
    pub(crate) fn new(clock: ServiceClock, seed: u64) -> Self {
        Self {
            values: Arc::new(Store::new()),
            revisions: Arc::new(Store::new()),
            clock,
            seed,
            writes: AtomicU64::new(0),
        }
    }

    /// Answers a request to the store `store`, which exists and which the request authenticated
    /// to.
    pub(crate) fn handle(
        &self,
        call: &Call<'_>,
        route: SettingsRoute<'_>,
        store: &str,
    ) -> Response {
        self.answer(call, route, store)
            .unwrap_or_else(|refused| refused)
    }

    /// The answer to a request, or the refusal of one that the store can't read or doesn't model.
    fn answer(
        &self,
        call: &Call<'_>,
        route: SettingsRoute<'_>,
        store: &str,
    ) -> Result<Response, Response> {
        let query = Query::read(call);
        if let Some(refused) = refuse(call, route, &query) {
            return Err(refused);
        }
        let target = |key: &str| Target::new(store, key, &query);
        let conditions = || Conditions::read(call.request.headers());
        Ok(match route {
            SettingsRoute::List { .. } => self.list(store, &query)?,
            SettingsRoute::Revisions { .. } => self.history(store, &query)?,
            SettingsRoute::Get { key, .. } => {
                self.get(&target(key), &conditions()?, query.fields()?.as_deref())
            }
            SettingsRoute::Put { key, .. } => {
                let target = target(key);
                target.check_key()?;
                let conditions = conditions()?;
                self.put(&target, &Body::read(call.request.body())?, &conditions)
            }
            SettingsRoute::Delete { key, .. } => self.delete(&target(key), &conditions()?),
            SettingsRoute::Lock { key, .. } => self.lock(&target(key), true, &conditions()?),
            SettingsRoute::Unlock { key, .. } => self.lock(&target(key), false, &conditions()?),
        })
    }

    /// The position of a new write, after every write before it. A write takes its position
    /// between reading a key-value and replacing it, so the revisions of a key-value are in the
    /// order of its writes.
    fn next_write(&self) -> u64 {
        self.writes.fetch_add(1, Ordering::Relaxed)
    }

    /// The etag of the write at `position`, unique within the instance.
    fn etag(&self, position: u64) -> String {
        Randomness::guid_at(self.seed, position)
            .to_string()
            .replace('-', "")
    }

    fn get(
        &self,
        target: &Target<'_>,
        conditions: &Conditions,
        fields: Option<&[String]>,
    ) -> Response {
        let Some(current) = self.values.get(&target.id) else {
            return wire::empty(StatusCode::NOT_FOUND);
        };
        if !conditions.matches(Some(&current.value.etag)) {
            return wire::empty(StatusCode::PRECONDITION_FAILED);
        }
        if conditions.excludes(Some(&current.value.etag)) {
            let mut response = wire::empty(StatusCode::NOT_MODIFIED);
            current.value.headers(&mut response);
            return response;
        }
        current.value.answer(fields)
    }

    fn put(&self, target: &Target<'_>, body: &Body, conditions: &Conditions) -> Response {
        loop {
            let current = self.values.get(&target.id);
            // The key-value page refers to RFC 2616 sections 14.24 and 14.26, which ignore the
            // conditions of a request that fails without them, so the lock comes first.
            if current.as_ref().is_some_and(|entry| entry.value.locked) {
                return locked(&target.key);
            }
            if !conditions.allow(current.as_ref().map(|entry| entry.value.etag.as_str())) {
                return wire::empty(StatusCode::PRECONDITION_FAILED);
            }
            let position = self.next_write();
            let setting = Setting {
                key: target.key.clone(),
                label: target.label.clone(),
                content_type: body.content_type.clone(),
                description: body.description.clone(),
                value: body.value.clone(),
                tags: body.tags.clone(),
                locked: false,
                etag: self.etag(position),
                modified: self.clock.now(),
            };
            let precondition = current.as_ref().map_or(Precondition::Absent, |entry| {
                Precondition::Matches(entry.version)
            });
            if self.write(target, position, &setting, precondition) {
                return setting.answer(None);
            }
        }
    }

    fn delete(&self, target: &Target<'_>, conditions: &Conditions) -> Response {
        loop {
            let current = self.values.get(&target.id);
            // The lock comes before the conditions, as in `put`.
            if current.as_ref().is_some_and(|entry| entry.value.locked) {
                return locked(&target.key);
            }
            if !conditions.allow(current.as_ref().map(|entry| entry.value.etag.as_str())) {
                return wire::empty(StatusCode::PRECONDITION_FAILED);
            }
            let Some(current) = current else {
                return wire::empty(StatusCode::NO_CONTENT);
            };
            if self
                .values
                .delete(&target.id, Precondition::Matches(current.version))
                .is_ok()
            {
                return current.value.answer(None);
            }
        }
    }

    fn lock(&self, target: &Target<'_>, locked: bool, conditions: &Conditions) -> Response {
        loop {
            let Some(current) = self.values.get(&target.id) else {
                return wire::empty(StatusCode::NOT_FOUND);
            };
            if !conditions.allow(Some(&current.value.etag)) {
                return wire::empty(StatusCode::PRECONDITION_FAILED);
            }
            let position = self.next_write();
            let mut setting = Setting::clone(&current.value);
            setting.locked = locked;
            setting.etag = self.etag(position);
            setting.modified = self.clock.now();
            let precondition = Precondition::Matches(current.version);
            if self.write(target, position, &setting, precondition) {
                return setting.answer(None);
            }
        }
    }

    /// Stores `setting` and adds it to the store's revisions at `position`. Returns false, with
    /// nothing stored, when another write came first.
    fn write(
        &self,
        target: &Target<'_>,
        position: u64,
        setting: &Setting,
        precondition: Precondition,
    ) -> bool {
        let stored = self
            .values
            .put(&target.id, setting.clone(), precondition)
            .is_ok();
        if stored {
            let _ = self.revisions.put(
                &format!("{}\u{1}{position:020}", target.store),
                setting.clone(),
                Precondition::Absent,
            );
        }
        stored
    }

    /// `GET /kv`: the store's key-values that pass the filters, ordered by key and then label.
    fn list(&self, store: &str, query: &Query) -> Result<Response, Response> {
        let after: Option<(String, String, Option<String>)> = query.after()?;
        if after.as_ref().is_some_and(|(place, ..)| place != store) {
            return Err(invalid_after());
        }
        let prefix = format!("{store}\u{1}");
        let mut items: Vec<Arc<Setting>> = self
            .values
            .snapshot()
            .iter()
            .filter(|(id, _)| id.starts_with(&prefix))
            .map(|(_, entry)| Arc::clone(&entry.value))
            .filter(|setting| {
                after
                    .as_ref()
                    .is_none_or(|(_, key, label)| (&setting.key, &setting.label) > (key, label))
            })
            .collect();
        items
            .sort_by(|first, second| (&first.key, &first.label).cmp(&(&second.key, &second.label)));
        let items = items
            .into_iter()
            .map(|setting| {
                let token = position(&json!([store, setting.key, setting.label]));
                (setting, token)
            })
            .collect();
        page("kv", query, false, items)
    }

    /// `GET /revisions`: the store's revisions that pass the filters, newest first.
    fn history(&self, store: &str, query: &Query) -> Result<Response, Response> {
        let after: Option<String> = query.after()?;
        let prefix = format!("{store}\u{1}");
        if after.as_ref().is_some_and(|id| !id.starts_with(&prefix)) {
            return Err(invalid_after());
        }
        let mut items: Vec<(String, Arc<Setting>)> = self
            .revisions
            .snapshot()
            .iter()
            .filter(|(id, _)| id.starts_with(&prefix))
            .map(|(id, entry)| ((*id).to_owned(), Arc::clone(&entry.value)))
            .filter(|(id, _)| after.as_ref().is_none_or(|after| id < after))
            .collect();
        items.sort_by(|first, second| second.0.cmp(&first.0));
        let items = items
            .into_iter()
            .map(|(id, setting)| (setting, position(&json!(id))))
            .collect();
        page("revisions", query, true, items)
    }
}

/// The paging token of an item at `place`, which a client sends back as `after`.
fn position(place: &Value) -> String {
    URL_SAFE_NO_PAD.encode(place.to_string())
}

/// The first page of the `items` that pass the request's filters, where each item has its paging
/// token. The items are in order and come after the request's `after`, so a page continues at the
/// same place when key-values change between pages. `leading` allows a filter to start with `*`.
fn page(
    path: &str,
    query: &Query,
    leading: bool,
    items: Vec<(Arc<Setting>, String)>,
) -> Result<Response, Response> {
    let fields = query.fields()?;
    let keys = query.filter("key", leading)?;
    let labels = query.filter("label", leading)?;
    let mut matching = items.into_iter().filter(|(setting, _)| {
        filter::passes(keys.as_ref(), Some(&setting.key))
            && filter::passes(labels.as_ref(), setting.label.as_deref())
    });
    let mut documents = Vec::new();
    let mut last = None;
    for (setting, token) in matching.by_ref().take(PAGE) {
        documents.push(setting.document(fields.as_deref()));
        last = Some(token);
    }
    let mut body = json!({ "items": documents });
    let mut next = None;
    if let (Some(token), Some(_)) = (last, matching.next()) {
        let link = format!("/{path}?{}", query.next(&token));
        body["@nextLink"] = json!(link);
        next = Some(link);
    }
    let mut response = wire::body(StatusCode::OK, wire::KEY_VALUE_SET, &body);
    if let Some(link) = next {
        wire::set_header(&mut response, "link", &format!("<{link}>; rel=\"next\""));
    }
    Ok(response)
}

/// The key-value that a request names.
struct Target<'a> {
    store: &'a str,
    id: String,
    key: String,
    label: Option<String>,
}

impl<'a> Target<'a> {
    /// The key-value of `store` with the key in the request's path and the label in its query.
    fn new(store: &'a str, key: &str, query: &Query) -> Self {
        let key = wire::decode(key);
        let label = query.label();
        Self {
            store,
            id: entry(store, &key, label.as_deref()),
            key,
            label,
        }
    }

    /// Refuses a key that
    /// [Keys and values](https://learn.microsoft.com/en-us/azure/azure-app-configuration/concept-key-value#keys)
    /// rules out. The page gives no answer, so the `400` is Azure Double's own choice.
    fn check_key(&self) -> Result<(), Response> {
        if self.key.contains('%') || matches!(self.key.as_str(), "." | "..") {
            return Err(wire::invalid_argument(
                "key",
                "key: A key can't be '.' or '..', and can't contain '%'.",
            ));
        }
        Ok(())
    }
}

/// The parts of a `PUT /kv/{key}` body that the key-value keeps: `value`, `content_type`,
/// `description`, and `tags`. A client sends no key, label, etag, or lock in it, and the service
/// takes those from the request.
struct Body {
    value: Option<String>,
    content_type: Option<String>,
    description: Option<String>,
    tags: Map<String, Value>,
}

impl Body {
    fn read(bytes: &[u8]) -> Result<Self, Response> {
        if bytes.is_empty() {
            return Ok(Self {
                value: None,
                content_type: None,
                description: None,
                tags: Map::new(),
            });
        }
        let invalid = || {
            wire::invalid_argument(
                "body",
                "Send a JSON key-value whose value, content_type, and description are strings or null and whose tags map names to strings or null.",
            )
        };
        let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(bytes) else {
            return Err(invalid());
        };
        let text = |name: &str| match body.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(invalid()),
        };
        let tags = match body.get("tags") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(tags))
                if tags.values().all(|tag| tag.is_string() || tag.is_null()) =>
            {
                tags.clone()
            }
            Some(_) => return Err(invalid()),
        };
        Ok(Self {
            value: text("value")?,
            content_type: text("content_type")?,
            description: text("description")?,
            tags,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Condition;

    #[test]
    fn an_entity_tag_holds_only_the_bytes_rfc_9110_allows() {
        for byte in 0..=u8::MAX {
            let allowed = byte > b' ' && byte != b'"' && byte != 0x7F;
            for prefix in ["", "W/", "\"x\", "] {
                let header = [prefix.as_bytes(), b"\"a", &[byte], b"b\""].concat();
                assert_eq!(
                    Condition::parse(&header).is_some(),
                    allowed,
                    "{prefix} {byte:#04x}"
                );
            }
        }
    }
}
