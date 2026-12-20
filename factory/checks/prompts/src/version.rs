//! The rules a schema can't state for the version-update workflow's steps: each output against
//! the versions it was given, the tested run's published result, and the candidate run.
use crate::{
    Defect, coverage, defect, markdown, schema,
    scope::{items, text},
    transports::{self, Variant},
};
use serde_json::{Map, Value, json};
use std::path::Path;

/// The steps this module checks.
pub(crate) const STEPS: &[&str] = &[
    "compare-versions",
    "prepare-candidate",
    "exercise-candidate",
    "resolve-difference",
    "record-coverage",
];

/// The defects in `step`'s output. `input` finds a step input by name.
pub(crate) fn check<'v>(
    step: &str,
    output: &Value,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Defect>, String> {
    let none = Value::Null;
    let comparison = input("compare-versions").unwrap_or(&none);
    let tested = input("tested").unwrap_or(&none);
    Ok(match step {
        "compare-versions" => {
            let candidate = input("candidate").unwrap_or(&none);
            let mut defects = candidate_input(candidate, workflow, contract)?;
            defects.extend(compare(output, candidate, tested));
            if contract >= 4 {
                defects.extend(transports(output, tested));
            }
            defects
        }
        "prepare-candidate" => prepare(output, comparison, tested),
        "exercise-candidate" => exercise(
            output,
            input("prepare-candidate").unwrap_or(&none),
            comparison,
            contract >= 12,
        ),
        "resolve-difference" => resolved(output, comparison),
        "record-coverage" => record(
            output,
            comparison,
            input("prepare-candidate").unwrap_or(&none),
            input("exercise-candidate").unwrap_or(&none),
            tested,
        ),
        _ => Vec::new(),
    })
}

/// The `candidate` workflow input against `schemas/version.schema.json` beside the workflow.
fn candidate_input(
    candidate: &Value,
    workflow: &Path,
    contract: u8,
) -> Result<Vec<Defect>, String> {
    if candidate.is_null() {
        return Ok(Vec::new());
    }
    let schema = workflow
        .parent()
        .unwrap_or(Path::new("."))
        .join("schemas/version.schema.json");
    Ok(schema::validate(&schema, candidate, contract)?
        .into_iter()
        .map(|found| defect("input-invalid", format!("candidate: {}", found.detail)))
        .collect())
}

/// The API versions and clients of a versions object.
fn versions(value: &Value) -> Value {
    json!({ "api": value["api"], "clients": value["clients"] })
}

/// The ids of the scenarios a published result required.
fn required_ids(tested: &Value) -> Vec<&str> {
    items(tested, "outcomes")
        .iter()
        .filter(|outcome| outcome["required"] == true)
        .map(|outcome| text(outcome, "id"))
        .collect()
}

fn compare(output: &Value, candidate: &Value, tested: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !tested.is_null() {
        if versions(&output["tested"]) != versions(&tested["versions"]) {
            defects.push(defect(
                "version-mismatch",
                "tested versions differ from the tested run's",
            ));
        }
        if output["tested"]["commit"] != tested["commit"] {
            defects.push(defect(
                "version-mismatch",
                "tested commit differs from the tested run's",
            ));
        }
        let known: Vec<&str> = items(tested, "outcomes")
            .iter()
            .map(|o| text(o, "id"))
            .collect();
        for id in items(output, "affected").iter().filter_map(Value::as_str) {
            if !known.contains(&id) {
                defects.push(defect("unknown-scenario", id));
            }
        }
    }
    if !candidate.is_null() && versions(&output["candidate"]) != versions(candidate) {
        defects.push(defect(
            "version-mismatch",
            "candidate versions differ from the input",
        ));
    }
    let changed = items(output, "changes")
        .iter()
        .any(|change| change["behavior_change"] == true);
    if output["behavior_changed"].as_bool() != Some(changed) {
        defects.push(defect(
            "behavior-flag-mismatch",
            format!("behavior_changed must be {changed}, as the changes say"),
        ));
    }
    if changed {
        match output.get("resolve") {
            None => defects.push(defect(
                "resolve-missing",
                "a behavior change needs `resolve`",
            )),
            Some(resolve) => {
                let clients: Map<String, Value> = items(&output["candidate"], "clients")
                    .iter()
                    .map(|client| {
                        (
                            text(client, "package").to_owned(),
                            client["version"].clone(),
                        )
                    })
                    .collect();
                let wanted = json!({ "api": output["candidate"]["api"], "clients": clients });
                if resolve["versions"] != wanted {
                    defects.push(defect(
                        "resolve-version-mismatch",
                        "resolve.versions must be the candidate versions",
                    ));
                }
            }
        }
    }
    for side in ["tested", "candidate"] {
        for kind in ["contract", "client"] {
            let cited: Vec<&Value> = items(output, "sources")
                .iter()
                .filter(|entry| text(entry, "side") == side && text(entry, "kind") == kind)
                .collect();
            if cited.is_empty() {
                defects.push(defect("source-missing", format!("{side} {kind}")));
            }
            for entry in cited {
                let source = &entry["source"];
                if source.get("commit").is_none() && source.get("version").is_none() {
                    defects.push(defect("source-unpinned", format!("{side} {kind}")));
                }
            }
        }
    }
    defects
}

/// Every transport `inventory` lists for `package`.
fn listed<'v>(inventory: &'v Value, package: &str) -> Vec<&'v Value> {
    inventory
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| text(&entry["client"], "package") == package)
        .flat_map(|entry| items(entry, "transports"))
        .collect()
}

/// The facts a comparison matches, each structured: the variant, its kind of interaction, the
/// kind of credential sign-in carries, TLS, SNI, whether it is the default, and its contract.
/// `sign_in` and `switch` explain them in prose and `sources` show them, so different wording or
/// citations for one transport leave it unchanged.
fn facts(transport: &Value) -> Value {
    let mut ports: Vec<u64> = items(transport, "ports")
        .iter()
        .filter_map(Value::as_u64)
        .collect();
    ports.sort_unstable();
    json!({
        "plane": transport["plane"],
        "protocol": transport["protocol"],
        "version": transport["version"],
        "interaction": transport["interaction"],
        "credential": transport["credential"],
        "ports": ports,
        "tls": transport["tls"],
        "sni": transport["sni"],
        "default": transport["default"],
        "contract": transport["contract"],
    })
}

/// The comparison's tested inventory is the tested run's, when the run records one, and each
/// candidate transport that is new or changed against the tested inventory is a transport change
/// that alters behavior, so the service build scopes it.
fn transports(output: &Value, tested: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    let recorded = &output["tested"]["transports"];
    if let Some(published) = tested.get("transports")
        && published != recorded
    {
        defects.push(defect(
            "version-mismatch",
            "tested transports differ from the tested run's",
        ));
    }
    for side in ["tested", "candidate"] {
        defects.extend(transports::covered(
            side,
            items(&output[side], "clients"),
            items(&output[side], "transports"),
        ));
    }
    let mut changes: Vec<(usize, &str, Variant<'_>)> = items(output, "changes")
        .iter()
        .filter(|change| text(change, "area") == "transport" && change["behavior_change"] == true)
        .enumerate()
        .map(|(index, change)| (index, text(change, "client"), Variant::of(change)))
        .collect();
    let mut found = vec![None; changes.len()];
    for entry in items(&output["candidate"], "transports") {
        defects.extend(unscoped(recorded, entry, &mut changes, &mut found));
    }
    for (_, client, variant) in changes {
        defects.push(defect(
            "transport-change-unmatched",
            format!(
                "{client}: {} is recorded as a `transport` change that alters behavior, but no \
                 candidate transport of that client is new or changed as that variant; record \
                 one change for each new or changed candidate transport and no other",
                variant.named()
            ),
        ));
    }
    defects.extend(carried(output, &found));
    defects
}

/// The exact candidate transport a `transport` change accounts for, with the tested transports
/// of its client that no unchanged candidate transport matched, and every tested and candidate
/// transport of that client.
#[derive(Clone)]
struct Moved<'v> {
    candidate: &'v Value,
    leftover: Vec<&'v Value>,
    tested: Vec<&'v Value>,
    candidates: Vec<&'v Value>,
}

/// A defect for each `transport` change that alters behavior and that `resolve.use_case` doesn't
/// state as a requirement of its own: a paragraph or list item naming, as rendered inline code, the change's
/// client, protocol, version, plane and each of its ports, and each fact that changed directly
/// followed by its candidate value. Each change needs a different block, so one block can't stand
/// for two variants, and a code block or table row doesn't state a requirement. The service build
/// receives `resolve.use_case` as its use case, and its scope accounts for every paragraph and
/// list item of it, so the transport, and what changed about it, reaches the build.
fn carried(output: &Value, found: &[Option<Moved<'_>>]) -> Vec<Defect> {
    let Some(use_case) = output["resolve"]["use_case"].as_str() else {
        return Vec::new();
    };
    let document = markdown::parse(use_case);
    let blocks: Vec<Vec<String>> = document
        .blocks
        .iter()
        .filter(|block| matches!(block.kind, markdown::Kind::Paragraph | markdown::Kind::Item))
        .map(|block| block.code.clone())
        .collect();
    let changes: Vec<&Value> = items(output, "changes")
        .iter()
        .filter(|change| text(change, "area") == "transport" && change["behavior_change"] == true)
        .collect();
    let wanted: Vec<Wanted> = changes
        .iter()
        .zip(found)
        .map(|(change, moved)| {
            let mut names: Vec<String> = ["client", "protocol", "version", "plane"]
                .map(|key| text(change, key).to_owned())
                .into();
            names.extend(
                items(change, "ports")
                    .iter()
                    .filter_map(Value::as_u64)
                    .map(|port| port.to_string()),
            );
            Wanted {
                names,
                facts: moved
                    .as_ref()
                    .map_or_else(|| Some(Vec::new()), changed_facts),
            }
        })
        .collect();
    let fits: Vec<Vec<usize>> = wanted
        .iter()
        .map(|Wanted { names, facts }| {
            let Some(facts) = facts else {
                return Vec::new();
            };
            blocks
                .iter()
                .enumerate()
                .filter(|(_, spans)| {
                    names.iter().all(|name| spans.contains(name))
                        && facts.iter().all(|(fact, value)| {
                            spans
                                .windows(2)
                                .any(|pair| pair[0] == *fact && pair[1] == *value)
                        })
                })
                .map(|(index, _)| index)
                .collect()
        })
        .collect();
    let mut owner: Vec<Option<usize>> = vec![None; blocks.len()];
    let mut defects = Vec::new();
    for (index, change) in changes.iter().enumerate() {
        if wanted[index].facts.is_none() {
            defects.push(defect(
                "transport-predecessor-ambiguous",
                format!(
                    "{}: {}; several tested variants could be the one it replaces, so record in \
                     each inventory the `switch` that selects each variant",
                    text(change, "client"),
                    Variant::of(change).named()
                ),
            ));
            continue;
        }
        let mut seen = vec![false; blocks.len()];
        if !assign(index, &fits, &mut owner, &mut seen) {
            defects.push(defect(
                "resolve-transport-missing",
                format!(
                    "{}: {}; state it in `resolve.use_case` as a paragraph or list item of its \
                     own that names, as code, {}",
                    text(change, "client"),
                    Variant::of(change).named(),
                    wanted[index].named()
                ),
            ));
        }
    }
    defects
}

/// What a requirement for one transport change names as code: the variant's identity, and each
/// changed fact directly followed by its candidate value.
struct Wanted {
    names: Vec<String>,
    facts: Option<Vec<(String, String)>>,
}

impl Wanted {
    /// The values a diagnostic lists, each fact before its value.
    fn named(&self) -> String {
        let facts = self
            .facts
            .iter()
            .flatten()
            .flat_map(|(fact, value)| [fact.as_str(), value.as_str()]);
        self.names
            .iter()
            .map(String::as_str)
            .chain(facts)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The facts besides the variant itself that a transport change alters: each of the exact
/// candidate transport's kind of interaction, credential, TLS, SNI, default and contract that
/// differs from its predecessor, as the fact's name and its candidate value. A transport with no
/// predecessor is new, and naming its variant states it. `None` when the inventories don't tell
/// which tested transport it replaces.
fn changed_facts(moved: &Moved<'_>) -> Option<Vec<(String, String)>> {
    let candidate = moved.candidate;
    let tested = match predecessor(candidate, moved) {
        Before::Found(tested) => tested,
        Before::New => return Some(Vec::new()),
        Before::Ambiguous => return None,
    };
    let mut facts = Vec::new();
    for key in [
        "interaction",
        "credential",
        "tls",
        "sni",
        "default",
        "contract",
    ] {
        let value = &candidate[key];
        if value.is_null() || tested[key] == *value {
            continue;
        }
        facts.push((
            key.to_owned(),
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned),
        ));
    }
    Some(facts)
}

/// The tested transport a candidate variant replaces.
enum Before<'v> {
    /// The tested variant it replaces.
    Found(&'v Value),
    /// No tested variant: the transport is new.
    New,
    /// Several tested variants could be the one it replaces, and nothing in the inventories
    /// tells which.
    Ambiguous,
}

/// Whether two transports share a port.
fn share_port(left: &Value, right: &Value) -> bool {
    let theirs = Variant::of(right).ports;
    Variant::of(left)
        .ports
        .iter()
        .any(|port| theirs.contains(port))
}

/// Whether two transports name the same `switch`.
fn same_switch(left: &Value, right: &Value) -> bool {
    left["switch"]
        .as_str()
        .is_some_and(|switch| right["switch"].as_str() == Some(switch))
}

/// The tested transport on `candidate`'s own variant it replaces, among `same`, the ones left
/// over on that variant; `None` when no tested transport ever had that variant.
fn same_variant<'v>(
    candidate: &Value,
    same: &[&'v Value],
    inventory: &Moved<'v>,
) -> Option<Before<'v>> {
    let variant = Variant::of(candidate);
    match *same {
        [] if inventory
            .tested
            .iter()
            .any(|transport| Variant::of(transport) == variant) =>
        {
            Some(Before::New)
        }
        [] => None,
        [only] => Some(Before::Found(only)),
        [first, ..] => {
            let switched: Vec<&Value> = same
                .iter()
                .copied()
                .filter(|transport| same_switch(candidate, transport))
                .collect();
            let rivals = inventory
                .candidates
                .iter()
                .filter(|other| Variant::of(other) == variant)
                .filter(|other| {
                    switched
                        .iter()
                        .any(|transport| same_switch(other, transport))
                })
                .count();
            Some(match switched[..] {
                [only] if rivals == 1 => Before::Found(only),
                _ if same
                    .iter()
                    .all(|transport| facts(transport) == facts(first)) =>
                {
                    Before::Found(first)
                }
                _ => Before::Ambiguous,
            })
        }
    }
}

/// The tested transport the exact `candidate` replaces, among the tested transports of its
/// client that no unchanged candidate transport matched. A tested transport on the same variant
/// is its predecessor: the one left over, or, when several are left over, the one that alone
/// names the same `switch`, or any of them when they all have the same facts. When none is left
/// over but a tested one on that variant matched an unchanged sibling, the transport is new
/// beside it. The candidate variants of the same plane, protocol and version on new ports then
/// pair one for one with the tested ones that no candidate keeps on their ports: first a pair
/// that alone shares a port, then a pair that alone names the same `switch`, then the last one
/// left on each side. A transport left unpaired while a tested one is too is ambiguous. Another
/// transport's values never stand in, so a sibling that already has the new value, or one that
/// didn't change, can't hide it, and the order of either inventory doesn't change the result.
fn predecessor<'v>(candidate: &Value, inventory: &Moved<'v>) -> Before<'v> {
    let Moved {
        leftover,
        candidates,
        ..
    } = inventory;
    let variant = Variant::of(candidate);
    let group = |transport: &Value| {
        let found = Variant::of(transport);
        (found.plane, found.protocol, found.version)
            == (variant.plane, variant.protocol, variant.version)
    };
    let tested: Vec<&Value> = leftover
        .iter()
        .copied()
        .filter(|transport| group(transport))
        .collect();
    let same: Vec<&Value> = tested
        .iter()
        .copied()
        .filter(|transport| Variant::of(transport) == variant)
        .collect();
    if let Some(before) = same_variant(candidate, &same, inventory) {
        return before;
    }
    let kept = |transport: &Value, side: &[&Value]| {
        side.iter()
            .any(|other| Variant::of(other) == Variant::of(transport))
    };
    let mut orphans: Vec<&Value> = tested
        .iter()
        .copied()
        .filter(|transport| !kept(transport, candidates))
        .collect();
    let mut moved: Vec<&Value> = candidates
        .iter()
        .copied()
        .filter(|candidate| group(candidate) && !kept(candidate, &inventory.tested))
        .collect();
    let mut pairs: Vec<(&Value, &Value)> = Vec::new();
    for fits in [share_port as fn(&Value, &Value) -> bool, same_switch] {
        while let Some((m, o)) = moved.iter().enumerate().find_map(|(m, candidate)| {
            let matching: Vec<usize> = (0..orphans.len())
                .filter(|&o| fits(candidate, orphans[o]))
                .collect();
            let [o] = matching[..] else {
                return None;
            };
            let rivals = moved.iter().filter(|other| fits(other, orphans[o])).count();
            (rivals == 1).then_some((m, o))
        }) {
            pairs.push((moved.remove(m), orphans.remove(o)));
        }
    }
    if let ([candidate], [orphan]) = (moved.as_slice(), orphans.as_slice()) {
        pairs.push((candidate, orphan));
        moved.clear();
        orphans.clear();
    }
    if let Some((_, orphan)) = pairs
        .iter()
        .find(|(paired, _)| std::ptr::eq(*paired, candidate))
    {
        return Before::Found(orphan);
    }
    if orphans.is_empty() {
        Before::New
    } else {
        Before::Ambiguous
    }
}

/// Gives change `index` a block it fits, moving an earlier change to another block it fits when
/// that frees one, so as many changes as possible each get a block of their own.
fn assign(
    index: usize,
    fits: &[Vec<usize>],
    owner: &mut [Option<usize>],
    seen: &mut [bool],
) -> bool {
    for &block in &fits[index] {
        if seen[block] {
            continue;
        }
        seen[block] = true;
        if owner[block].is_none_or(|other| assign(other, fits, owner, seen)) {
            owner[block] = Some(index);
            return true;
        }
    }
    false
}

/// A defect for each of `entry`'s transports that differs from every tested transport of the same
/// client and that no `transport` change for that client and variant accounts for. Unchanged
/// transports match tested ones one for one, so a client with HTTP/1.1 and HTTP/2 on one plane
/// needs no change when neither moved, and each change in `changes` accounts for one moved
/// variant: the change it matches leaves `changes`, so a change left over matches no difference.
fn unscoped<'v>(
    recorded: &'v Value,
    entry: &'v Value,
    changes: &mut Vec<(usize, &'v str, Variant<'v>)>,
    found: &mut [Option<Moved<'v>>],
) -> Vec<Defect> {
    let package = text(&entry["client"], "package");
    let all = listed(recorded, package);
    let mut tested: Vec<(Value, &Value)> = all
        .iter()
        .map(|transport| (facts(transport), *transport))
        .collect();
    let mut moved = Vec::new();
    for candidate in items(entry, "transports") {
        let shown = facts(candidate);
        match tested.iter().position(|(found, _)| *found == shown) {
            Some(index) => {
                tested.remove(index);
            }
            None => moved.push(candidate),
        }
    }
    let leftover: Vec<&Value> = tested.iter().map(|(_, transport)| *transport).collect();
    let tested: Vec<(Value, Variant<'_>)> = tested
        .into_iter()
        .map(|(shown, transport)| (shown, Variant::of(transport)))
        .collect();
    let mut defects = Vec::new();
    for candidate in moved {
        let variant = Variant::of(candidate);
        if let Some(index) = changes
            .iter()
            .position(|(_, client, change)| *client == package && *change == variant)
        {
            let (at, _, _) = changes.remove(index);
            found[at] = Some(Moved {
                candidate,
                leftover: leftover.clone(),
                tested: all.clone(),
                candidates: items(entry, "transports").iter().collect(),
            });
            continue;
        }
        let how = if tested
            .iter()
            .any(|(_, found)| found.plane == variant.plane && found.protocol == variant.protocol)
        {
            "changed"
        } else {
            "new"
        };
        defects.push(defect(
            "transport-unscoped",
            format!(
                "{package}: {} is {how}; record it as a `transport` change for this variant \
                 that alters behavior",
                variant.named()
            ),
        ));
    }
    defects
}

fn prepare(output: &Value, comparison: &Value, tested: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !comparison.is_null() && versions(output) != versions(&comparison["candidate"]) {
        defects.push(defect(
            "version-mismatch",
            "the candidate versions differ from the comparison's",
        ));
    }
    let listed: Vec<&str> = items(output, "scenarios")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let affected = items(comparison, "affected")
        .iter()
        .filter_map(Value::as_str);
    let mut needed: Vec<&str> = required_ids(tested).into_iter().chain(affected).collect();
    needed.sort_unstable();
    needed.dedup();
    for id in needed {
        if !listed.contains(&id) {
            defects.push(defect("required-scenario-dropped", id));
        }
    }
    if text(&output["package"], "result") != "passed" {
        defects.push(defect(
            "package-failed",
            "the candidate package didn't build",
        ));
    }
    defects
}

/// Whether a traced case ran at a candidate API version. From contract 12 (`listed`) a case's
/// `api_version` lists each version its request sends, and any one of them counts; before it
/// the whole `api_version` is one version.
fn ran_at(traced: &Value, apis: &[&Value], listed: bool) -> bool {
    if listed {
        coverage::listed(traced).any(|version| apis.iter().any(|api| *api == version))
    } else {
        apis.contains(&&traced["api_version"])
    }
}

/// The defect a traced case's API versions show: none was traced, from contract 12 its list is
/// malformed as the scenarios check refuses one, or none of its versions is a candidate's.
fn api_defect(id: &str, traced: &Value, apis: &[&Value], listed: bool) -> Option<Defect> {
    if traced.is_null() {
        return Some(defect("candidate-api-not-run", id));
    }
    if let Some(reason) = coverage::malformed(traced).filter(|_| listed) {
        let given = text(traced, "api_version");
        return Some(defect(
            "api-version-malformed",
            format!("{id}: `{given}`: {reason}"),
        ));
    }
    (!ran_at(traced, apis, listed)).then(|| defect("candidate-api-not-run", id))
}

fn exercise(output: &Value, prepared: &Value, comparison: &Value, listed: bool) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !prepared.is_null() && output["product"] != prepared["package"]["image"] {
        defects.push(defect(
            "product-mismatch",
            "the run's product isn't the prepared image",
        ));
    }
    let candidate = &comparison["candidate"];
    for client in items(candidate, "clients") {
        let (package, version) = (text(client, "package"), text(client, "version"));
        let ran = items(output, "clients")
            .iter()
            .any(|used| used["versions"][package] == version);
        if !ran {
            defects.push(defect(
                "candidate-client-not-run",
                format!("{package} {version}"),
            ));
        }
    }
    let apis: Vec<&Value> = items(candidate, "api").iter().collect();
    let scenarios: Vec<&str> = items(prepared, "scenarios")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for id in &scenarios {
        let traced = &output["trace"][id];
        defects.extend(api_defect(id, traced, &apis, listed));
        let version = items(candidate, "clients")
            .iter()
            .find(|client| text(client, "package") == text(&traced["client"], "name"));
        if !traced.is_null() && version.is_none_or(|c| c["version"] != traced["client"]["version"])
        {
            defects.push(defect("candidate-client-not-run", *id));
        }
        let outcome = items(output, "scenarios")
            .iter()
            .find(|scenario| text(scenario, "id") == *id)
            .map(|scenario| text(scenario, "outcome"));
        if outcome != Some("passed") {
            defects.push(defect("scenario-not-passed", *id));
        }
    }
    let control = items(&output["control"], "scenarios");
    if control.is_empty() {
        defects.push(defect("control-missing", "the run has no control run"));
    }
    for scenario in control {
        match text(scenario, "outcome") {
            "failed" => (),
            "passed" => defects.push(defect("control-passed", text(scenario, "id"))),
            outcome => defects.push(defect(
                "control-inconclusive",
                format!(
                    "{}: {outcome} under the control product, not a recorded failure",
                    text(scenario, "id")
                ),
            )),
        }
    }
    if !control.is_empty() {
        for id in &scenarios {
            if !control.iter().any(|scenario| text(scenario, "id") == *id) {
                defects.push(defect(
                    "control-inconclusive",
                    format!("{id}: no result under the control product"),
                ));
            }
        }
    }
    if output["accepted"] != true {
        defects.push(defect(
            "acceptance-rejected",
            "the acceptance check didn't accept the run",
        ));
    }
    defects
}

fn resolved(output: &Value, comparison: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    if output["gap"] == true {
        if items(output, "gaps").is_empty() {
            defects.push(defect(
                "gap-unexplained",
                "a gap needs the evidence or input it lacks",
            ));
        }
        return defects;
    }
    if !comparison.is_null() && versions(&output["versions"]) != versions(&comparison["candidate"])
    {
        defects.push(defect(
            "resolve-version-mismatch",
            "the build didn't test the candidate versions",
        ));
    }
    if output["required"] != output["passed"] {
        defects.push(defect(
            "resolve-unproven",
            "not every required scenario passed",
        ));
    }
    defects
}

fn record(
    output: &Value,
    comparison: &Value,
    prepared: &Value,
    report: &Value,
    tested: &Value,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let given_tested = versions(&tested["versions"]);
    let given_candidate = versions(&comparison["candidate"]);
    if !tested.is_null() && versions(&output["versions"]["tested"]) != given_tested {
        defects.push(defect(
            "version-mismatch",
            "tested versions differ from the tested run's",
        ));
    }
    if !comparison.is_null() && versions(&output["versions"]["candidate"]) != given_candidate {
        defects.push(defect(
            "version-mismatch",
            "candidate versions differ from the comparison's",
        ));
    }
    if !prepared.is_null() && output["commit"] != prepared["commit"] {
        defects.push(defect(
            "commit-mismatch",
            "the commit isn't the one the candidate packaged",
        ));
    }
    let outcome = |id: &str| {
        items(report, "scenarios")
            .iter()
            .find(|scenario| text(scenario, "id") == id)
            .map(|scenario| text(scenario, "outcome"))
    };
    for result in items(output, "results") {
        let id = text(result, "id");
        if outcome(id) != Some(text(result, "outcome")) {
            defects.push(defect("result-mismatch", id));
        }
    }
    let supported = output["supported"] == true;
    if supported {
        for id in items(prepared, "scenarios")
            .iter()
            .filter_map(Value::as_str)
        {
            if outcome(id) != Some("passed") {
                defects.push(defect("support-unproven", id));
            }
        }
    }
    let row = |wanted: &Value| {
        items(output, "matrix")
            .iter()
            .find(|row| versions(row) == *wanted)
    };
    if !tested.is_null() {
        match row(&given_tested) {
            None => defects.push(defect("prior-result-missing", "the tested version's row")),
            Some(found) => {
                let published = (&tested["commit"], &tested["required"], &tested["passed"]);
                if (&found["commit"], &found["required"], &found["passed"]) != published {
                    defects.push(defect("prior-result-changed", "the tested version's row"));
                }
            }
        }
    }
    if supported && !comparison.is_null() {
        match row(&given_candidate) {
            None => defects.push(defect("candidate-row-missing", "the candidate's row")),
            Some(found) => {
                let proven = (&prepared["commit"], &report["required"], &report["passed"]);
                if (&found["commit"], &found["required"], &found["passed"]) != proven {
                    defects.push(defect("candidate-row-mismatch", "the candidate's row"));
                }
            }
        }
    }
    defects
}
