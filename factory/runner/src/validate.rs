//! Checks a workflow definition before the runner executes it.
use crate::schema::{
    workflow::{BLOCKED, COMPLETE, Interruption, Kind, Step, Workflow, cited_input},
    yaml,
};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    fs,
    path::{Component, Path, PathBuf},
};

/// Reads and checks one workflow file, returning a summary or every finding.
pub(crate) fn validate(path: &Path) -> Result<String, Vec<String>> {
    let text = fs::read_to_string(path)
        .map_err(|error| vec![format!("cannot read the workflow: {error}")])?;
    validate_text(&text, path.parent().unwrap_or_else(|| Path::new(".")))
}

/// Checks workflow `text` whose files are found relative to `dir`, returning a summary or
/// every finding.
pub(crate) fn validate_text(text: &str, dir: &Path) -> Result<String, Vec<String>> {
    let workflow: Workflow = yaml::parse(text)
        .and_then(|value| serde_json::from_value(value).map_err(|error| error.to_string()))
        .map_err(|error| vec![format!("invalid workflow: {error}")])?;
    let mut findings = names(&workflow);
    for step in &workflow.steps {
        let prefix = format!("step `{}`", step.id);
        findings.extend(
            contract(&workflow, step, dir)
                .into_iter()
                .map(|finding| format!("{prefix}: {finding}")),
        );
    }
    if findings.is_empty() {
        findings = paths(&workflow);
        findings.extend(reads(&workflow));
    }
    if findings.is_empty() {
        let steps = workflow.steps.len();
        Ok(format!(
            "workflow `{}` is valid: {steps} {}",
            workflow.name,
            if steps == 1 { "step" } else { "steps" }
        ))
    } else {
        Err(findings)
    }
}

/// Lowercase ASCII letters, digits, and hyphens, starting with a letter.
fn identifier(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn has_program(argv: &[String]) -> bool {
    argv.first()
        .is_some_and(|program| !program.trim().is_empty())
}

fn identifiers<'a>(what: &str, names: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut findings = Vec::new();
    for name in names {
        if !identifier(name) {
            findings.push(format!(
                "{what} `{name}` must start with a lowercase letter and use only lowercase letters, digits, or hyphens"
            ));
        }
        if !seen.insert(name) {
            findings.push(format!("{what} `{name}` is declared more than once"));
        }
    }
    findings
}

fn names(workflow: &Workflow) -> Vec<String> {
    let mut findings = identifiers("workflow", [&workflow.name]);
    findings.extend(identifiers("input", &workflow.inputs));
    findings.extend(identifiers("required check", &workflow.required_checks));
    findings.extend(identifiers(
        "step",
        workflow.steps.iter().map(|step| &step.id),
    ));
    if workflow.required_checks.is_empty() || workflow.required_checks.len() > 64 {
        findings.push("the workflow needs between 1 and 64 required checks".into());
    }
    for step in &workflow.steps {
        if [COMPLETE, BLOCKED].contains(&step.id.as_str()) {
            findings.push(format!("step `{}` uses a reserved target name", step.id));
        }
        if workflow.inputs.contains(&step.id) {
            findings.push(format!("step `{}` has the same name as an input", step.id));
        }
    }
    if !workflow.steps.iter().any(|step| step.id == workflow.start) {
        findings.push(format!("start step `{}` does not exist", workflow.start));
    }
    for check in &workflow.required_checks {
        if !workflow
            .steps
            .iter()
            .any(|step| step.checks.contains(check))
        {
            findings.push(format!("no step passes required check `{check}`"));
        }
    }
    findings
}

fn contract(workflow: &Workflow, step: &Step, dir: &Path) -> Vec<String> {
    let mut findings = performer(step);
    findings.extend(inputs(workflow, step));
    findings.extend(placeholders(workflow, step));
    let schema = output_schema(step, dir, &mut findings);
    match &step.validation {
        None => findings.push("no validation command".into()),
        Some(argv) if !has_program(argv) => {
            findings.push("the validation command has no program".into());
        }
        Some(_) => {}
    }
    for check in &step.checks {
        if !workflow.required_checks.contains(check) {
            findings.push(format!("`{check}` is not a required check of the workflow"));
        }
    }
    let base = step
        .output_schema
        .as_ref()
        .and_then(|location| dir.join(location).parent().map(Path::to_path_buf));
    let schema = schema.as_ref().zip(base.as_deref());
    findings.extend(transitions(workflow, step, schema));
    findings.extend(limits(step));
    if step.ask_again_after_commit && step.kind != Some(Kind::Agent) {
        findings.push("only an agent step may set `ask_again_after_commit`".into());
    }
    match &step.after_interruption {
        None => findings.push("no behavior after interruption".into()),
        Some(Interruption::Verify { command }) if !has_program(command) => {
            findings.push("the interruption check command has no program".into());
        }
        Some(_) => {}
    }
    findings
}

fn performer(step: &Step) -> Vec<String> {
    let Some(kind) = step.kind else {
        return vec!["no kind".into()];
    };
    let (a, field) = (kind.article(), kind.field());
    let declared = [
        (Kind::Command, step.command.is_some()),
        (Kind::Agent, step.agent.is_some()),
        (Kind::Workflow, step.workflow.is_some()),
    ];
    let mut findings: Vec<String> = declared
        .into_iter()
        .filter(|&(other, present)| present && other != kind)
        .map(|(o, _)| format!("{a} {field} step has {} `{}` field", o.article(), o.field()))
        .collect();
    let named = match kind {
        Kind::Command => step.command.as_deref().is_some_and(has_program),
        Kind::Agent => step
            .agent
            .as_deref()
            .is_some_and(|agent| !agent.trim().is_empty()),
        Kind::Workflow => step.workflow.as_deref().is_some_and(identifier),
    };
    if !named {
        findings.push(format!("{a} {field} step needs its `{field}` field"));
    }
    findings
}

fn inputs(workflow: &Workflow, step: &Step) -> Vec<String> {
    let mut findings: Vec<String> = step
        .optional_inputs
        .iter()
        .filter_map(|name| {
            if *name == step.id || !workflow.steps.iter().any(|other| other.id == *name) {
                Some(format!("optional input `{name}` is not another step"))
            } else if step.inputs.iter().flatten().any(|input| input == name) {
                Some(format!(
                    "optional input `{name}` is also one of the step's inputs"
                ))
            } else {
                None
            }
        })
        .collect();
    let Some(inputs) = &step.inputs else {
        findings.push("no inputs list".into());
        return findings;
    };
    findings.extend(
        inputs
            .iter()
            .filter(|input| {
                *input == &step.id
                    || !(workflow.inputs.contains(input)
                        || workflow.steps.iter().any(|other| &other.id == *input))
            })
            .map(|input| format!("input `{input}` is neither a workflow input nor another step")),
    );
    findings
}

/// Reports each `{input:NAME}` argument that names neither an input nor an optional input of the
/// step, nor a step that routes back to it. The runner replaces such an argument with an empty
/// one, so the program would receive nothing where the author meant a file.
fn placeholders(workflow: &Workflow, step: &Step) -> Vec<String> {
    let Some(inputs) = &step.inputs else {
        return Vec::new();
    };
    let inputs: Vec<&String> = inputs.iter().chain(&step.optional_inputs).collect();
    let verify = match &step.after_interruption {
        Some(Interruption::Verify { command }) => Some(command),
        _ => None,
    };
    [step.command.as_ref(), step.validation.as_ref(), verify]
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|arg| cited_input(arg))
        .filter(|name| !inputs.iter().any(|input| input == name))
        .filter(|name| {
            !workflow
                .routed_from(&step.id)
                .any(|source| source.id == *name)
        })
        .filter(|name| {
            !(*name == step.id && (workflow.routed_to(&step.id) || step.reads_own_output))
        })
        .map(|name| format!("`{{input:{name}}}` names no input of the step"))
        .collect()
}

fn output_schema(step: &Step, dir: &Path, findings: &mut Vec<String>) -> Option<Value> {
    let Some(location) = &step.output_schema else {
        findings.push("no output schema".into());
        return None;
    };
    // On Windows, `/x` has a root but no drive and `C:x` has a drive but no root. Neither is
    // `is_absolute`, and both resolve outside the workflow's directory.
    let path = Path::new(location);
    if path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_))) {
        findings.push(format!(
            "output schema `{location}` must be relative to the workflow"
        ));
        return None;
    }
    let schema = fs::read_to_string(dir.join(location))
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|error| error.to_string()));
    match schema {
        Ok(schema) if schema.is_object() => Some(schema),
        Ok(_) => {
            findings.push(format!("output schema `{location}` is not a JSON object"));
            None
        }
        Err(error) => {
            findings.push(format!("output schema `{location}`: {error}"));
            None
        }
    }
}

fn target(workflow: &Workflow, to: &str) -> bool {
    [COMPLETE, BLOCKED].contains(&to) || workflow.steps.iter().any(|step| step.id == to)
}

/// Follows a JSON pointer through the schema's `properties` to the property it names. Each token
/// decodes `~1` to `/` and then `~0` to `~`, as JSON Pointer does.
fn property<'a>(schema: &'a Value, pointer: &str) -> Option<&'a Value> {
    crate::pointer::tokens(pointer)
        .filter(|_| pointer.starts_with('/'))?
        .iter()
        .try_fold(schema, |node, name| node.get("properties")?.get(name))
}

/// Follows the node's `$ref` chain, within the schema or to a schema file relative to `base`,
/// up to eight references deep. Returns the node with the schema and the directory that its
/// own references are relative to. `None` when a reference doesn't resolve.
fn resolved(schema: &Value, base: &Path, node: &Value) -> Option<(Value, PathBuf, Value)> {
    let (mut root, mut base, mut node) = (schema.clone(), base.to_path_buf(), node.clone());
    for _ in 0..8 {
        let Some(reference) = node.get("$ref").and_then(Value::as_str) else {
            return Some((root, base, node));
        };
        let (file, fragment) = reference.split_once('#').unwrap_or((reference, ""));
        if !file.is_empty() {
            let path = base.join(file);
            root = serde_json::from_str(&fs::read_to_string(&path).ok()?).ok()?;
            base = path.parent()?.to_path_buf();
        }
        node = root.pointer(fragment)?.clone();
    }
    None
}

/// The JSON Schema type of a value.
fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Whether a schema node admits a value of one of `kinds`: its `type` allows that kind and, when
/// it has a `const` or an `enum`, one of the values they allow is of that kind.
fn admits(node: &Value, kinds: &[&str]) -> bool {
    let typed = |kind: &str| match node.get("type") {
        None => node != &Value::Bool(false),
        Some(Value::String(named)) => named == kind,
        Some(Value::Array(list)) => list.iter().any(|named| named == kind),
        Some(_) => false,
    };
    let (only, listed) = (node.get("const"), node.get("enum"));
    if only.is_none() && listed.is_none() {
        return kinds.iter().any(|kind| typed(kind));
    }
    let listed = listed.map(|all| all.as_array().map_or(&[][..], Vec::as_slice));
    let allowed = |value: &&Value| {
        only.is_none_or(|only| only == *value) && listed.is_none_or(|all| all.contains(value))
    };
    let fits = |value: &Value| kinds.contains(&type_of(value)) && typed(type_of(value));
    let values = only.into_iter().chain(listed.into_iter().flatten());
    values.filter(allowed).any(fits)
}

/// Why a schema node, resolved within `schema` relative to `base`, can't hold a block, or `None`
/// when it can. A block is an object that, when its properties are closed, declares `cause` and
/// `clears`. Each of those it declares admits the string the runner reads, and an `input` it
/// declares admits a string or null.
fn unfit_block(schema: &Value, base: &Path, node: &Value) -> Option<String> {
    let declared = |name: &str| node.get("properties").and_then(|p| p.get(name));
    let closed = node.get("additionalProperties") == Some(&Value::Bool(false));
    let lacks = closed && (declared("cause").is_none() || declared("clears").is_none());
    if !admits(node, &["object"]) || lacks {
        return Some(
            "names a property that can't hold a block: an object with `cause` and `clears`".into(),
        );
    }
    let fields: [(&str, &[&str]); 3] = [
        ("cause", &["string"]),
        ("clears", &["string"]),
        ("input", &["string", "null"]),
    ];
    fields.into_iter().find_map(|(field, kinds)| {
        let field_node = declared(field)?;
        match resolved(schema, base, field_node) {
            None => Some("names a schema reference that doesn't resolve".into()),
            Some((_, _, field_node)) if !admits(&field_node, kinds) => {
                let kinds = kinds.join(" or ");
                Some(format!("names a block whose `{field}` can't be a {kinds}"))
            }
            Some(_) => None,
        }
    })
}

/// Follows a JSON pointer through the schema's `properties` and reports whether its `type` is
/// `kind`.
fn typed_property(schema: &Value, pointer: &str, kind: &str) -> bool {
    property(schema, pointer).is_some_and(|node| node.get("type") == Some(&Value::from(kind)))
}

/// Checks the step's transitions. `schema` is the output schema with the directory its
/// references are relative to.
fn transitions(workflow: &Workflow, step: &Step, schema: Option<(&Value, &Path)>) -> Vec<String> {
    let rules = &step.transitions;
    let mut findings = Vec::new();
    if rules.success.is_none() {
        findings.push("no success transition".into());
    }
    match rules.failure.as_deref() {
        None => findings.push("no failure transition".into()),
        Some(COMPLETE) => findings.push("a failure transition cannot complete the workflow".into()),
        Some(_) => {}
    }
    let targets = rules.success.iter().chain(&rules.failure);
    for to in targets.chain(rules.branches.iter().map(|branch| &branch.to)) {
        if !target(workflow, to) {
            findings.push(format!("transition to unknown step `{to}`"));
        }
    }
    let limits: BTreeSet<u32> = rules.branches.iter().filter_map(|b| b.route_back).collect();
    if limits.len() > 1 {
        let limits: Vec<String> = limits.iter().map(u32::to_string).collect();
        findings.push(format!(
            "its route backs share one limit, but set `route_back` to {}",
            limits.join(", ")
        ));
    }
    for branch in &rules.branches {
        if let Some(limit) = branch.route_back {
            if limit == 0 {
                findings.push(format!(
                    "the route back to `{}` must allow at least 1",
                    branch.to
                ));
            }
            if [COMPLETE, BLOCKED].contains(&branch.to.as_str()) || branch.to == step.id {
                findings.push(format!(
                    "a route back goes to another step, not `{}`",
                    branch.to
                ));
            } else if step
                .inputs
                .iter()
                .flatten()
                .all(|input| *input != branch.to)
            {
                // Reading the target means it has passed before the step runs, and the step
                // reads the answer when the run returns.
                findings.push(format!(
                    "a route back goes to a step this step reads, and `{}` isn't in its inputs",
                    branch.to
                ));
            }
            if schema.is_some_and(|(schema, _)| !typed_property(schema, &branch.when, "array")) {
                findings.push(format!(
                    "route back condition `{}` is not an array in the output schema",
                    branch.when
                ));
            }
        } else if schema.is_some_and(|(schema, _)| !typed_property(schema, &branch.when, "boolean"))
        {
            findings.push(format!(
                "branch condition `{}` is not a boolean in the output schema",
                branch.when
            ));
        }
        let Some(hold) = &branch.hold else {
            continue;
        };
        if branch.to != BLOCKED {
            findings.push(format!(
                "branch hold `{hold}` needs a branch to `{BLOCKED}`"
            ));
        }
        let Some((schema, base)) = schema else {
            continue;
        };
        match property(schema, hold).map(|node| resolved(schema, base, node)) {
            None => findings.push(format!(
                "branch hold `{hold}` is not a property in the output schema"
            )),
            Some(None) => findings.push(format!(
                "branch hold `{hold}` names a schema reference that doesn't resolve"
            )),
            Some(Some((root, base, node))) => {
                if let Some(problem) = unfit_block(&root, &base, &node) {
                    findings.push(format!("branch hold `{hold}` {problem}"));
                }
            }
        }
    }
    findings
}

fn limits(step: &Step) -> Vec<String> {
    let limits = &step.limits;
    let mut findings = Vec::new();
    match limits.attempts {
        None => findings.push("no attempt limit".into()),
        Some(0) => findings.push("the attempt limit must be at least 1".into()),
        Some(_) => {}
    }
    match limits.minutes {
        None => findings.push("no time limit".into()),
        Some(0) => findings.push("the time limit must be at least 1 minute".into()),
        Some(_) => {}
    }
    if limits.spending.is_none() {
        findings.push("no spending limit".into());
    }
    findings
}

struct Edge {
    to: usize,
    passed: u64,
}

/// A predecessor, ordered by outgoing edge index so equal-length routes can be compared.
type Parent = (usize, usize);

/// Checks ordinary reachability and finds the shortest route that skips any required check. A
/// route back leads nowhere new, because its target returns to the step that routed back when
/// it passes, so only the target itself counts as reached through one.
fn paths(workflow: &Workflow) -> Vec<String> {
    let complete = workflow.steps.len();
    let index: HashMap<&str, usize> = workflow
        .steps
        .iter()
        .enumerate()
        .map(|(position, step)| (step.id.as_str(), position))
        .chain([(COMPLETE, complete)])
        .collect();
    let Some(&start) = index.get(workflow.start.as_str()) else {
        return Vec::new();
    };
    let graph: Vec<Vec<Edge>> = workflow
        .steps
        .iter()
        .map(|step| {
            let passed = check_bits(workflow, &step.checks);

            edges(step)
                .filter_map(|(to, success)| {
                    // `blocked` has no onward edges and cannot lead to completion.
                    index.get(to).map(|&to| Edge {
                        to,
                        passed: if success { passed } else { 0 },
                    })
                })
                .collect()
        })
        .chain([Vec::new()])
        .collect();
    let mut reached = reachable(&graph, start, 0);
    for (position, step) in workflow.steps.iter().enumerate() {
        if reached[position].is_some() {
            for target in routes(workflow, step) {
                reached[target].get_or_insert((0, position));
            }
        }
    }
    let mut findings = Vec::new();
    if reached[complete].is_none() {
        findings.push(format!(
            "no path from `{}` reaches complete",
            workflow.start
        ));
    } else if let Some(message) = skipped(workflow, &graph, start) {
        findings.push(message);
    }
    for (step, _) in workflow
        .steps
        .iter()
        .zip(reached)
        .filter(|(_, parent)| parent.is_none())
    {
        findings.push(format!(
            "step `{}` is unreachable from the start step",
            step.id
        ));
    }
    findings
}

/// The position of each route back target of `step`.
fn routes<'w>(workflow: &'w Workflow, step: &'w Step) -> impl Iterator<Item = usize> + 'w {
    step.transitions
        .branches
        .iter()
        .filter(|branch| branch.route_back.is_some())
        .filter_map(|branch| {
            workflow
                .steps
                .iter()
                .position(|target| target.id == branch.to)
        })
}

/// Visits each vertex once, ignoring all edges that pass the check being tested.
fn reachable(graph: &[Vec<Edge>], start: usize, omit: u64) -> Vec<Option<Parent>> {
    let mut parents = vec![None; graph.len()];
    parents[start] = Some((0, start));
    let mut queue = VecDeque::from([start]);
    while let Some(from) = queue.pop_front() {
        for (edge_index, edge) in graph[from].iter().enumerate() {
            if edge.passed & omit == 0 && parents[edge.to].is_none() {
                parents[edge.to] = Some((edge_index, from));
                queue.push_back(edge.to);
            }
        }
    }
    parents
}

/// Reports each step that reads another step's output on a path where that step hasn't passed,
/// because the run can't produce that output before the reader needs it.
fn reads(workflow: &Workflow) -> Vec<String> {
    let mut findings = Vec::new();
    for reader in &workflow.steps {
        let sources = reader.inputs.iter().flatten();
        for source in sources.filter(|input| !workflow.inputs.contains(input)) {
            if reaches_before_pass(workflow, source, &reader.id) {
                findings.push(format!(
                    "step `{id}` reads the output of `{source}`, but a path from the start step \
                     reaches `{id}` before `{source}` passes",
                    id = reader.id
                ));
            }
        }
    }
    findings
}

/// Whether a path from the start step reaches `reader` without leaving `source` through `success`
/// or a branch. A route back is a path too: its target runs, and when it passes the run returns
/// to the step that routed back, so each visit carries the step it returns to, if any.
fn reaches_before_pass(workflow: &Workflow, source: &str, reader: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from([(workflow.start.as_str(), None::<&str>)]);
    while let Some((id, returning)) = queue.pop_front() {
        if id == reader {
            return true;
        }
        if !seen.insert((id, returning)) {
            continue;
        }
        let Some(step) = workflow.steps.iter().find(|step| step.id == id) else {
            continue;
        };
        let edges = edges(step).filter(|&(_, success)| !(success && id == source));
        queue.extend(edges.map(|(to, success)| match returning {
            Some(caller) if success => (caller, None),
            Some(_) if to == id => (to, returning),
            _ => (to, None),
        }));
        // A step that routes back has passed, like one that takes `success`.
        let back = step.transitions.branches.iter();
        let back = back.filter(|branch| branch.route_back.is_some() && id != source);
        queue.extend(back.map(|branch| (branch.to.as_str(), Some(id))));
    }
    false
}

fn check_bits(workflow: &Workflow, checks: &[String]) -> u64 {
    workflow
        .required_checks
        .iter()
        .enumerate()
        .filter(|(_, check)| checks.contains(check))
        .fold(0, |bits, (position, _)| bits | (1 << position))
}

/// Each transition target with whether taking it means the step's checks passed. A route back
/// isn't one: the run returns from its target to the step, as `paths` models.
fn edges(step: &Step) -> impl Iterator<Item = (&str, bool)> {
    let rules = &step.transitions;
    let branches = rules.branches.iter().filter(|b| b.route_back.is_none());
    let success = rules.success.iter().chain(branches.map(|b| &b.to));
    success
        .map(|to| (to.as_str(), true))
        .chain(rules.failure.iter().map(|to| (to.as_str(), false)))
}

/// A route skips a check exactly when it can reach `complete` without using an edge
/// that passes that check. The first shortest route in transition order supplies the finding.
fn skipped(workflow: &Workflow, graph: &[Vec<Edge>], start: usize) -> Option<String> {
    let complete = workflow.steps.len();
    let route = (0..workflow.required_checks.len())
        .filter_map(|check| {
            let parents = reachable(graph, start, 1 << check);
            let mut route = Vec::new();
            let mut to = complete;
            while to != start {
                let parent @ (_, from) = parents[to]?;
                route.push(parent);
                to = from;
            }
            route.reverse();
            Some(route)
        })
        .min_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)))?;
    let mut passed = 0;
    let mut steps = Vec::new();
    for (edge_index, from) in route {
        steps.push(workflow.steps[from].id.as_str());
        passed |= graph[from][edge_index].passed;
    }
    steps.push(COMPLETE);
    let checks: Vec<String> = workflow
        .required_checks
        .iter()
        .enumerate()
        .filter(|(position, _)| passed & (1 << position) == 0)
        .map(|(_, check)| format!("`{check}`"))
        .collect();
    Some(format!(
        "path {} reaches complete without passing required checks {}",
        steps.join(" -> "),
        checks.join(", ")
    ))
}
