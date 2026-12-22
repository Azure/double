//! Rules for the written scenarios: how each case was validated, and where its source came from.
use crate::{
    Defect, defect,
    scope::{items, text},
    sources::{self, normalize},
};
use serde_json::Value;
use std::collections::BTreeSet;

/// Kinds that lock a case: Azure ran it, a recorded Azure run covers it, or the contract does.
const LOCKING: [&str; 3] = ["azure", "recorded", "contract"];

/// Kinds that validate a case against Azure itself.
const AZURE: [&str; 2] = ["azure", "recorded"];

/// Documentation pages, the only source that makes a raw HTTP tool such as curl a case's client.
const LEARN: &str = "https://learn.microsoft.com/";

/// Whether discovery analyzed the client release a case names.
fn analyzed(discovery: &Value, client: &Value) -> bool {
    items(discovery, "clients").iter().any(|entry| {
        entry["client"]["package"] == client["name"]
            && entry["client"]["version"] == client["version"]
    })
}

/// What the references input requires of one case's validation.
enum Expected<'r> {
    /// Authorized reference runs passed the case, and every expected result they record for it
    /// in `answers` is the same one: the runs that record it, and that result.
    Azure(Vec<&'r Value>, &'r Value),
    /// No run settles the case, and these authorized reference runs have no result yet.
    Awaiting(Vec<&'r str>),
    /// Authorized reference runs cover the case, but none settles it: the answers passing runs
    /// record for it differ, in one run or across runs, or no passing run records one and no
    /// covering run is still to come.
    Open,
    /// No reference run covers the case: it locks from a recording or the contract, or stays open.
    Uncovered,
}

/// The authorizations in the references input that cover case `id`, in the order it lists them.
fn covering<'r>(id: &str, references: Option<&'r Value>) -> Vec<&'r Value> {
    references
        .map(|references| items(references, "authorizations"))
        .unwrap_or_default()
        .iter()
        .filter(|entry| items(entry, "cases").iter().any(|case| case == id))
        .collect()
}

/// Whether the reference run `entry` passed case `id`.
fn passed(entry: &Value, id: &str) -> bool {
    items(&entry["result"], "passed")
        .iter()
        .any(|case| case == id)
}

/// What the references input requires of case `id`, whatever order it lists the authorizations
/// in. Every answer a passing run records for the case counts, each of several one run records
/// included: one value settles the case, and answers that differ settle nothing, so it stays
/// open. A passing run without an answer settles nothing either.
fn expected<'r>(id: &str, references: Option<&'r Value>) -> Expected<'r> {
    let covering = covering(id, references);
    let answered: Vec<(&Value, &Value)> = covering
        .iter()
        .filter(|entry| passed(entry, id))
        .flat_map(|entry| {
            answers(&entry["result"], id)
                .into_iter()
                .map(move |answer| (*entry, answer))
        })
        .collect();
    if let Some((_, first)) = answered.first() {
        if answered.iter().all(|(_, answer)| answer == first) {
            return Expected::Azure(answered.iter().map(|(entry, _)| *entry).collect(), first);
        }
        return Expected::Open;
    }
    let pending: Vec<&str> = covering
        .iter()
        .filter(|entry| entry["result"].is_null())
        .map(|entry| text(entry, "id"))
        .collect();
    if !pending.is_empty() {
        Expected::Awaiting(pending)
    } else if covering.is_empty() {
        Expected::Uncovered
    } else {
        Expected::Open
    }
}

/// Whether the scope selected the client release a case names.
fn selected(scope: &Value, client: &Value) -> bool {
    items(scope, "clients")
        .iter()
        .any(|entry| entry["package"] == client["name"] && entry["version"] == client["version"])
}

/// The expected results a reference run's `result` records for case `id` in `answers`, in the
/// order it lists them.
fn answers<'r>(result: &'r Value, id: &str) -> Vec<&'r Value> {
    items(result, "answers")
        .iter()
        .filter(|entry| entry["case"] == id)
        .map(|entry| &entry["expected_result"])
        .collect()
}

/// Whether the `azure` `validation` cites the authorization `entry` and the run, date, and
/// artifact its result records.
fn cites(validation: &Value, entry: &Value) -> bool {
    let result = &entry["result"];
    text(validation, "authorization") == text(entry, "id")
        && ["run_id", "executed_on", "artifact"]
            .iter()
            .all(|field| validation[*field] == result[*field])
}

/// Whether case `id`'s validation `kind` and `authorization` follow the references input as the
/// check reads it before [`crate::ROUTING`]: the first authorized run that passed the case locks
/// it as `azure` citing that authorization, else the first run with no result holds it, whatever
/// the runs record in `answers`.
fn follows_first(id: &str, references: Option<&Value>, kind: &str, authorization: &str) -> bool {
    let covering = covering(id, references);
    if let Some(entry) = covering.iter().find(|entry| passed(entry, id)) {
        return kind == "azure" && authorization == text(entry, "id");
    }
    if let Some(entry) = covering.iter().find(|entry| entry["result"].is_null()) {
        return kind == "awaiting-reference" && authorization == text(entry, "id");
    }
    if covering.is_empty() {
        matches!(kind, "recorded" | "contract" | "open")
    } else {
        kind == "open"
    }
}

/// The scenarios follow the references input, every case cites a location discovery read or,
/// copied from the `official` result, the source that result records for the same case ID, and
/// every locked or required case names the client release that sends its request, one the scope
/// selected. The check passes `scope` from contract 7, so a run pinned to an earlier contract
/// keeps the senders it accepted, and `answered` from [`crate::ROUTING`], so such a run keeps the
/// validations it accepted from the first passing reference run.
pub(crate) fn check(
    scenarios: &Value,
    references: Option<&Value>,
    discovery: Option<&Value>,
    scope: Option<&Value>,
    official: Option<&Value>,
    answered: bool,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let read = discovery.map(sources::read).unwrap_or_default();
    let mut seen = BTreeSet::new();
    let mut awaiting = false;
    for entry in items(scenarios, "scenarios") {
        let case = &entry["case"];
        let id = text(case, "id");
        if !seen.insert(id) {
            defects.push(defect("duplicate-scenario", id));
        }
        let validation = &entry["validation"];
        let kind = text(validation, "kind");
        let authorization = text(validation, "authorization");
        let fits = if answered {
            match expected(id, references) {
                Expected::Azure(by, answer) => {
                    let cited = by.iter().any(|entry| cites(validation, entry));
                    (kind == "azure" && cited && case["expected_result"] == *answer)
                        || (kind == "open" && disputes(official, id, answer))
                }
                Expected::Open => kind == "open",
                Expected::Awaiting(by) => {
                    kind == "awaiting-reference" && by.contains(&authorization)
                }
                Expected::Uncovered => matches!(kind, "recorded" | "contract" | "open"),
            }
        } else {
            follows_first(id, references, kind, authorization)
        };
        if !fits {
            defects.push(defect(
                "validation-mismatch",
                format!("{id}: validation `{kind}` doesn't follow the references input"),
            ));
        }
        awaiting |= kind == "awaiting-reference";
        let locks = LOCKING.contains(&kind);
        if entry["locked"].as_bool() != Some(locks) {
            defects.push(defect(
                "lock-mismatch",
                format!("{id}: `{kind}` validation means locked is {locks}"),
            ));
        }
        let validated = AZURE.contains(&kind);
        if entry["azure_validated"].as_bool() != Some(validated) {
            defects.push(defect(
                "azure-validated-mismatch",
                format!("{id}: `{kind}` validation means azure_validated is {validated}"),
            ));
        }
        let expectation = &case["expected_result"];
        client(id, entry, discovery, scope, &mut defects);
        if expectation.is_object() && entry["locked"].as_bool() == Some(true) {
            defects.push(defect(
                "question-locked",
                format!("{id}: an open question can't lock"),
            ));
        }
        if kind == "open" && expectation.is_string() {
            defects.push(defect(
                "open-guessed",
                format!("{id}: an open case states its question, not a guessed result"),
            ));
        }
        let location = normalize(text(&case["source"], "location"));
        if discovery.is_some() && !read.contains(&location) && !copied(official, id, &location) {
            defects.push(defect(
                "untraced-source",
                format!(
                    "{id}: {} isn't a location discovery read, or the source the official \
                     result records for this case",
                    text(&case["source"], "location")
                ),
            ));
        }
    }
    if scenarios["awaiting_reference"].as_bool() != Some(awaiting) {
        defects.push(defect(
            "hold-mismatch",
            format!("awaiting_reference must be {awaiting}: it is true only while a case awaits an authorized reference run"),
        ));
    }
    defects
}

/// Whether the `official` result records `location` as the source of its case `id`, so the case
/// the double copies from it keeps its source though discovery didn't read it.
fn copied(official: Option<&Value>, id: &str, location: &str) -> bool {
    official_case(official, id).any(|case| normalize(text(&case["source"], "location")) == location)
}

/// Whether the `official` result's case `id` states an expected result other than `answer`, the
/// one a passing reference run records. The double takes that case over changing nothing but its
/// expected result, which only an `open` validation may turn into a question, so it can't lock
/// the answer in place of the settled result, and the case stays `open` with a question.
fn disputes(official: Option<&Value>, id: &str, answer: &Value) -> bool {
    official_case(official, id)
        .any(|case| case["expected_result"].is_string() && case["expected_result"] != *answer)
}

/// The cases of the `official` result with the ID `id`.
fn official_case<'o>(official: Option<&'o Value>, id: &str) -> impl Iterator<Item = &'o Value> {
    official
        .map(|official| items(official, "cases"))
        .unwrap_or_default()
        .iter()
        .filter(move |case| text(case, "id") == id)
}

/// A locked or required case names a client release, and that release is one the scope selected,
/// because acceptance runs only those. A case's release is one discovery analyzed unless it names
/// curl and the case's source is a Learn page that documents raw HTTP use.
fn client(
    id: &str,
    entry: &Value,
    discovery: Option<&Value>,
    scope: Option<&Value>,
    defects: &mut Vec<Defect>,
) {
    let case = &entry["case"];
    let state = match (
        entry["locked"].as_bool() == Some(true),
        entry["required"].as_bool() == Some(true),
    ) {
        (true, true) => Some("locked and required"),
        (true, false) => Some("locked"),
        (false, true) => Some("required"),
        (false, false) => None,
    };
    if let Some(state) = state
        && !case["client"].is_object()
    {
        defects.push(defect(
            "client-missing",
            format!(
                "{id}: the case is {state}, so it needs the client release that sends its request"
            ),
        ));
    }
    if let (Some(state), Some(scope)) = (state, scope)
        && case["client"].is_object()
        && !selected(scope, &case["client"])
    {
        defects.push(defect(
            "client-unselected",
            format!(
                "{id}: the case is {state}, so its sender is a client the scope selected, and {} {} isn't one",
                text(&case["client"], "name"),
                text(&case["client"], "version")
            ),
        ));
    }
    if let Some(discovery) = discovery
        && case["client"].is_object()
        && !analyzed(discovery, &case["client"])
        && !(text(&case["client"], "name") == "curl"
            && text(&case["source"], "location").starts_with(LEARN))
    {
        defects.push(defect(
            "client-unanalyzed",
            format!(
                "{id}: {} {} isn't a client discovery analyzed, and isn't curl with a Learn source that documents raw HTTP use",
                text(&case["client"], "name"),
                text(&case["client"], "version")
            ),
        ));
    }
}

/// The step's cases pass the pack validator acceptance runs before any client starts, so a case
/// acceptance would refuse fails here with the validator's own message.
pub(crate) fn pack(scenarios: &Value) -> Vec<Defect> {
    let cases: Vec<Value> = items(scenarios, "scenarios")
        .iter()
        .map(|entry| serde_json::json!({"case": entry["case"]}))
        .collect();
    let pack = serde_json::json!({"scenarios": cases}).to_string();
    factory_schemas::check(&pack)
        .err()
        .map(|why| defect("pack-invalid", why))
        .into_iter()
        .collect()
}
