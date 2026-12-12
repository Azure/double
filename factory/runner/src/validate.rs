//! Checks a workflow definition before the runner executes it.
use crate::schema::{
    workflow::{BLOCKED, COMPLETE, Interruption, Kind, Step, Workflow},
    yaml,
};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    fs,
    path::{Component, Path},
};

/// Reads and checks one workflow file, returning a summary or every finding.
pub(crate) fn validate(path: &Path) -> Result<String, Vec<String>> {
    let text = fs::read_to_string(path)
        .map_err(|error| vec![format!("cannot read the workflow: {error}")])?;
    let workflow: Workflow = yaml::parse(&text)
        .and_then(|value| serde_json::from_value(value).map_err(|error| error.to_string()))
        .map_err(|error| vec![format!("invalid workflow: {error}")])?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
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
    }
    if findings.is_empty() {
        Ok(format!(
            "workflow `{}` is valid: {} steps",
            workflow.name,
            workflow.steps.len()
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
    findings.extend(transitions(workflow, step, schema.as_ref()));
    findings.extend(limits(step));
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
    let Some(inputs) = &step.inputs else {
        return vec!["no inputs list".into()];
    };
    inputs
        .iter()
        .filter(|input| {
            *input == &step.id
                || !(workflow.inputs.contains(input)
                    || workflow.steps.iter().any(|other| &other.id == *input))
        })
        .map(|input| format!("input `{input}` is neither a workflow input nor another step"))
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

/// Follows a JSON pointer through the schema's `properties` and reports whether it is boolean.
fn boolean_property(schema: &Value, pointer: &str) -> bool {
    let Some(path) = pointer.strip_prefix('/') else {
        return false;
    };
    path.split('/')
        .try_fold(schema, |node, name| node.get("properties")?.get(name))
        .is_some_and(|node| node.get("type") == Some(&Value::from("boolean")))
}

fn transitions(workflow: &Workflow, step: &Step, schema: Option<&Value>) -> Vec<String> {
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
    for branch in &rules.branches {
        if schema.is_some_and(|schema| !boolean_property(schema, &branch.when)) {
            findings.push(format!(
                "branch condition `{}` is not a boolean in the output schema",
                branch.when
            ));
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

/// A step paired with the set of required checks passed on the way to it, one bit per check.
type State = (usize, u64);

/// Searches every path from the start step and reports the shortest that reaches `complete`
/// without passing each required check, along with unreachable steps.
fn paths(workflow: &Workflow) -> Vec<String> {
    let index: HashMap<&str, usize> = workflow
        .steps
        .iter()
        .enumerate()
        .map(|(position, step)| (step.id.as_str(), position))
        .collect();
    let passes: Vec<u64> = workflow
        .steps
        .iter()
        .map(|step| check_bits(workflow, &step.checks))
        .collect();
    let all = check_bits(workflow, &workflow.required_checks);
    let Some(&start) = index.get(workflow.start.as_str()) else {
        return Vec::new();
    };
    let mut parents: HashMap<State, State> = HashMap::new();
    let mut queue = VecDeque::from([(start, 0)]);
    let mut reached = vec![false; workflow.steps.len()];
    reached[start] = true;
    let mut completes = false;
    let mut findings = Vec::new();
    while let Some(state @ (position, passed)) = queue.pop_front() {
        for (to, success) in edges(&workflow.steps[position]) {
            let next = if success {
                passed | passes[position]
            } else {
                passed
            };
            if to == COMPLETE {
                if next != all && findings.is_empty() {
                    findings.push(skipped(workflow, &parents, state, all & !next));
                }
                completes = true;
            } else if let Some(&step) = index.get(to) {
                let child = (step, next);
                if child != (start, 0) && !parents.contains_key(&child) {
                    parents.insert(child, state);
                    reached[step] = true;
                    queue.push_back(child);
                }
            }
        }
    }
    if !completes {
        findings.push(format!(
            "no path from `{}` reaches complete",
            workflow.start
        ));
    }
    for (step, _) in workflow.steps.iter().zip(reached).filter(|(_, seen)| !seen) {
        findings.push(format!(
            "step `{}` is unreachable from the start step",
            step.id
        ));
    }
    findings
}

fn check_bits(workflow: &Workflow, checks: &[String]) -> u64 {
    workflow
        .required_checks
        .iter()
        .enumerate()
        .filter(|(_, check)| checks.contains(check))
        .fold(0, |bits, (position, _)| bits | (1 << position))
}

/// Each transition target with whether taking it means the step's checks passed.
fn edges(step: &Step) -> impl Iterator<Item = (&str, bool)> {
    let rules = &step.transitions;
    let success = rules
        .success
        .iter()
        .chain(rules.branches.iter().map(|b| &b.to));
    success
        .map(|to| (to.as_str(), true))
        .chain(rules.failure.iter().map(|to| (to.as_str(), false)))
}

fn skipped(
    workflow: &Workflow,
    parents: &HashMap<State, State>,
    mut state: State,
    missing: u64,
) -> String {
    let mut route = vec![COMPLETE];
    loop {
        route.push(workflow.steps[state.0].id.as_str());
        match parents.get(&state) {
            Some(&parent) => state = parent,
            None => break,
        }
    }
    route.reverse();
    let checks: Vec<String> = workflow
        .required_checks
        .iter()
        .enumerate()
        .filter(|(position, _)| missing & (1 << position) != 0)
        .map(|(_, check)| format!("`{check}`"))
        .collect();
    format!(
        "path {} reaches complete without passing required checks {}",
        route.join(" -> "),
        checks.join(", ")
    )
}
