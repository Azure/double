//! Checks a workflow definition before the runner executes it.
use crate::run::record::Hold;
use crate::schema::workflow::{
    BLOCKED, COMPLETE, Derived, Interruption, Kind, Step, Workflow, cited_input,
};
use exists::{STRING, Verdict, exists, same, unreadable};
use factory_schemas::yaml;
use numbers::Inexact;
use reach::{Reach, Refused, Spot};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    fs,
    path::{Component, Path},
};

mod exists;
mod numbers;
mod reach;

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
    let reach = Reach::new(dir);
    for step in &workflow.steps {
        let prefix = format!("step `{}`", step.id);
        findings.extend(
            contract(&workflow, step, dir, &reach)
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
pub(crate) fn identifier(name: &str) -> bool {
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

fn contract(workflow: &Workflow, step: &Step, dir: &Path, reach: &Reach) -> Vec<String> {
    let mut findings = performer(step);
    findings.extend(inputs(workflow, step));
    findings.extend(derived(workflow, step, dir));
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
    let root = step
        .output_schema
        .as_ref()
        .zip(schema.as_ref())
        .map(|(location, schema)| reach.adopt(location, schema));
    let schema = schema.as_ref().zip(root.as_ref());
    findings.extend(transitions(workflow, step, schema, reach));
    findings.extend(limits(step));
    if step.ask_again_after_commit && step.kind != Some(Kind::Agent) {
        findings.push("only an agent step may set `ask_again_after_commit`".into());
    }
    if step.read_only && step.kind != Some(Kind::Agent) {
        findings.push("only an agent step may set `read_only`".into());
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

/// Reports each derived input that isn't a new name the call step reads from a property of one
/// of its inputs. A step input's output schema must declare that property.
fn derived(workflow: &Workflow, step: &Step, dir: &Path) -> Vec<String> {
    let mut findings = Vec::new();
    if !step.derived_inputs.is_empty() && step.kind != Some(Kind::Workflow) {
        findings.push("only a workflow step derives inputs".into());
    }
    findings.extend(identifiers("derived input", step.derived_inputs.keys()));
    let passed = |name: &String| step.inputs.iter().flatten().any(|input| input == name);
    for (name, Derived { from, at }) in &step.derived_inputs {
        if passed(name) {
            findings.push(format!(
                "derived input `{name}` is also one of the step's inputs"
            ));
        }
        if !passed(from) {
            findings.push(format!(
                "derived input `{name}` reads `{from}`, which is not one of the step's inputs"
            ));
            continue;
        }
        let source = workflow.steps.iter().find(|other| &other.id == from);
        let schema = source.and_then(|source| output_schema(source, dir, &mut Vec::new()));
        let found = match &schema {
            Some(schema) => property(schema, at).is_some(),
            None => at.starts_with('/'),
        };
        if !found {
            findings.push(format!(
                "derived input `{name}` reads `{at}`, which is not a property in `{from}`'s output"
            ));
        }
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
    // The file must stay in the workflow's directory once `..` and links resolve, so nothing
    // outside it is read.
    let inside = format!("output schema `{location}` must stay inside the workflow's directory");
    if path.components().any(|part| part == Component::ParentDir) {
        findings.push(inside);
        return None;
    }
    let root = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let text = match (dir.join(location).canonicalize(), root.canonicalize()) {
        (Ok(file), Ok(root)) if file.starts_with(&root) => fs::read_to_string(file),
        (Ok(_), Ok(_)) => {
            findings.push(inside);
            return None;
        }
        (Err(error), _) | (_, Err(error)) => Err(error),
    };
    let schema = text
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

/// Follows a JSON pointer through the schema's `properties` to the property it names.
fn property<'a>(schema: &'a Value, pointer: &str) -> Option<&'a Value> {
    decoded(pointer)?
        .into_iter()
        .try_fold(schema, |node, name| node.get("properties")?.get(&name))
}

/// The property names in a JSON pointer, each decoding `~1` to `/` and then `~0` to `~`, as JSON
/// Pointer does. `None` when the pointer doesn't start with `/`.
pub(crate) fn decoded(pointer: &str) -> Option<Vec<String>> {
    crate::pointer::tokens(pointer).filter(|_| pointer.starts_with('/'))
}

/// The keywords of JSON Schema 2020-12, and of the drafts before it, that constrain a value or
/// decide where a reference leads, `format` among them because the prompts check asserts it.
/// Any other keyword, such as `title`, `$defs`, or one JSON Schema doesn't define, only
/// annotates.
const CONSTRAINING: &[&str] = &[
    "$id",
    "$ref",
    "$dynamicRef",
    "$recursiveRef",
    "type",
    "const",
    "enum",
    "properties",
    "required",
    "additionalProperties",
    "patternProperties",
    "propertyNames",
    "unevaluatedProperties",
    "dependentSchemas",
    "dependentRequired",
    "dependencies",
    "maxProperties",
    "minProperties",
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "if",
    "then",
    "else",
    "prefixItems",
    "items",
    "additionalItems",
    "contains",
    "unevaluatedItems",
    "maxItems",
    "minItems",
    "uniqueItems",
    "maxContains",
    "minContains",
    "multipleOf",
    "maximum",
    "exclusiveMaximum",
    "minimum",
    "exclusiveMinimum",
    "maxLength",
    "minLength",
    "pattern",
    "format",
];

/// The keywords that combine or condition subschemas.
const APPLICATORS: &[&str] = &["allOf", "anyOf", "oneOf", "not", "if", "then", "else"];

/// The most cases the hold check tries to decide the conditions at one schema on the way to the
/// block.
const MOST_CASES: usize = 4096;

/// The subset of JSON Schema that the hold check reads, as each finding outside it lists it.
const SUBSET: &str = "this check reads only `type`, `properties`, `required`, \
                      `additionalProperties` as a boolean, and annotations such as `title` and \
                      `$defs` on the way to the block and in it; `const`, `enum`, and a `$ref` \
                      with only annotations beside it, to a JSON pointer in the file or in a file \
                      whose plain relative path stays in the folder that holds the workflow's \
                      folder, in the block and in its `cause`, `clears`, and `input`; \
                      `pattern`, `minLength`, `maxLength`, and `format` in a `cause` or `clears` \
                      that is free text, with no `const` or `enum` on it or on the block; on the \
                      way to the block, `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, and \
                      `else` made of `true`, `false`, `required`, those keywords, and \
                      `properties` that give each property `true` or `false` or, except the next \
                      one, only a `const` or `enum` of booleans, strings, and null, where each \
                      property whose value they test has only `type`, `const`, and `enum`, which \
                      it decides exactly; and the schema of any other property beside the way or \
                      in the block, which it decides by building a value that a JSON Schema \
                      evaluator accepts or by proving that none exists; it compares numbers by \
                      their exact value, and reads a number in a `const`, an `enum`, a bound, or \
                      a `multipleOf` only when it is zero, or between 2^-53 and 2^53 in size and \
                      written as the shortest decimal that reads back as the same double, and a \
                      `multipleOf` only when it is a whole number; it reads only files that \
                      follow JSON Schema 2020-12 and give no node an `$id`; under Support only \
                      proven behavior it refuses any other keyword or file, and any such schema it \
                      decides neither way, because it can't show that an output with the block \
                      passes one it doesn't decide";

const NOT_A_PROPERTY: &str = "is not a property in the output schema";
const OBJECTS: &str = "a hold reads only object properties on the way to its block, as JSON \
                       Schema applies `properties` only to objects, so each schema on that way \
                       has a `type` that allows `object` and not `array`";
const UNRESOLVED: &str = "names a schema reference that doesn't resolve";
const CANT_HOLD: &str =
    "names a property that can't hold a block: an object with `cause` and `clears`";

/// What a schema node is to a hold: a schema on the way to the block, the block, or one of its
/// `cause`, `clears`, and `input`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Path,
    Block,
    Field,
}

/// Whether the hold check reads `keyword`, with `value`, in a node of `role`.
fn checks(role: Role, keyword: &str, value: &Value) -> bool {
    match keyword {
        "type" => true,
        "properties" | "required" => role != Role::Field,
        "additionalProperties" => role != Role::Field && value.is_boolean(),
        "const" | "enum" | "$ref" => role != Role::Path,
        "pattern" | "minLength" | "maxLength" | "format" => role == Role::Field,
        _ => false,
    }
}

/// A schema node a hold reaches: where it is, the node, and where a finding says it is, as
/// `FILE#POINTER`.
#[derive(Clone)]
struct Located {
    spot: Spot,
    node: Value,
    at: String,
}

impl Located {
    /// `node`, the schema of this node's property `name`.
    fn property(&self, name: &str, node: &Value) -> Self {
        Self {
            spot: self.spot.child(&["properties", name]),
            node: node.clone(),
            at: format!("{}/properties/{}", self.at, token(name)),
        }
    }
}

/// A property name as a JSON pointer token, with `~` as `~0` and `/` as `~1`.
fn token(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// A finding for a keyword outside the subset the hold check reads.
fn outside(what: &str) -> String {
    format!("uses {what}; {SUBSET}")
}

/// The first keyword at `here` that the hold check doesn't read in a node of `role`, as the
/// finding names it. `next` is the property the pointer reads next on its way to the block.
fn unread(here: &Located, role: Role, next: &str) -> Option<String> {
    let (object, at) = (here.node.as_object()?, &here.at);
    let referenced = object.contains_key("$ref");
    if role == Role::Path && referenced {
        return Some(format!("`$ref` at `{at}`, before the end of the pointer"));
    }
    object.iter().find_map(|(keyword, value)| {
        let keyword = keyword.as_str();
        if !CONSTRAINING.contains(&keyword) || keyword == "$ref" {
            None
        } else if referenced {
            Some(format!("`{keyword}` beside `$ref` at `{at}`"))
        } else if role == Role::Path && APPLICATORS.contains(&keyword) {
            undecided(value, &format!("{at}/{keyword}"), next)
        } else if checks(role, keyword, value) {
            None
        } else {
            Some(format!("`{keyword}` at `{at}`"))
        }
    })
}

/// Where a condition on the way to the block, at `at`, leaves the fragment the hold check
/// decides, as the finding names it. The check decides `true`, `false`, `required`, the
/// applicators, and `properties` that give each property a boolean schema or, except `next`, only
/// a `const` or `enum` of booleans, strings, and null, beside annotations: such a condition tests
/// which properties are present and compares their values to a few constants, never what `next`
/// holds.
fn undecided(value: &Value, at: &str, next: &str) -> Option<String> {
    let object = match value {
        Value::Bool(_) => return None,
        Value::Array(list) => {
            let mut items = list.iter().enumerate();
            return items.find_map(|(index, item)| undecided(item, &format!("{at}/{index}"), next));
        }
        Value::Object(object) => object,
        _ => return Some(format!("a condition that isn't a schema at `{at}`")),
    };
    object.iter().find_map(|(keyword, value)| {
        let keyword = keyword.as_str();
        match keyword {
            "required" => None,
            "properties" => compared(value, &format!("{at}/properties"), next),
            _ if APPLICATORS.contains(&keyword) => {
                undecided(value, &format!("{at}/{keyword}"), next)
            }
            _ if CONSTRAINING.contains(&keyword) => Some(format!("`{keyword}` at `{at}`")),
            _ => None,
        }
    })
}

/// Where the `properties` of a condition, at `at`, leave the fragment the hold check decides, as
/// the finding names it: they give `next` a schema other than a boolean, or another property a
/// schema other than a boolean or one whose only constraining keywords are a `const` or `enum`
/// of booleans, strings, and null.
fn compared(value: &Value, at: &str, next: &str) -> Option<String> {
    let Some(all) = value.as_object() else {
        return Some(format!("`properties` at `{at}`"));
    };
    if all.get(next).is_some_and(|entry| !entry.is_boolean()) {
        return Some(format!("`properties` naming `{next}` at `{at}`"));
    }
    all.iter().find_map(|(name, entry)| {
        let at = format!("{at}/{}", token(name));
        let object = match entry {
            Value::Bool(_) => return None,
            Value::Object(object) => object,
            _ => return Some(format!("`properties` at `{at}`")),
        };
        object.iter().find_map(|(keyword, value)| {
            let scalars = match keyword.as_str() {
                "const" => scalar(value),
                "enum" => value.as_array().is_some_and(|all| all.iter().all(scalar)),
                keyword if CONSTRAINING.contains(&keyword) => {
                    return Some(format!("`{keyword}` at `{at}`"));
                }
                _ => return None,
            };
            (!scalars).then(|| {
                format!(
                    "`{keyword}` with a value other than a boolean, a string, or null at `{at}`"
                )
            })
        })
    })
}

/// Whether a value is a boolean, a string, or null, the values a condition on the way to a block
/// may compare a property to.
fn scalar(value: &Value) -> bool {
    matches!(value, Value::Null | Value::Bool(_) | Value::String(_))
}

/// What a case of the hold check gives a property of a schema on the way to the block: no value,
/// a value that no condition compares it to, or a value that one does.
#[derive(PartialEq)]
enum Member {
    Absent,
    Other,
    Equal(Value),
}

/// The property names that the conditions in `value` require or compare, each with whether one
/// compares its value and the values they compare it to by `const` and `enum`.
fn mentions(value: &Value, names: &mut BTreeMap<String, (bool, Vec<Value>)>) {
    match value {
        Value::Array(list) => list.iter().for_each(|item| mentions(item, names)),
        Value::Object(object) => {
            for (keyword, value) in object {
                match keyword.as_str() {
                    "required" => {
                        let listed = value.as_array().into_iter().flatten();
                        for name in listed.filter_map(Value::as_str) {
                            names.entry(name.to_owned()).or_default();
                        }
                    }
                    "properties" => {
                        for (name, entry) in value.as_object().into_iter().flatten() {
                            let (compared, values) = names.entry(name.clone()).or_default();
                            let Some(listed) = allowed(entry) else {
                                continue;
                            };
                            *compared = true;
                            for value in listed {
                                if !listed_in(values, value) {
                                    values.push(value.clone());
                                }
                            }
                        }
                    }
                    keyword if APPLICATORS.contains(&keyword) => mentions(value, names),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// Every JSON Schema type, `integer` among them.
const KINDS: &[&str] = &[
    "null", "boolean", "number", "integer", "string", "array", "object",
];

/// Whether a schema node's `type` allows `value`, taking a whole number as an `integer` too.
fn kind_takes(node: &Value, value: &Value) -> bool {
    let whole = value.as_f64().is_some_and(|number| number.fract() == 0.0);
    typed(node, type_of(value)) || (whole && typed(node, "integer"))
}

/// Whether a schema node allows no value by its `type`, `const`, and `enum`, as `false` does.
fn empty(node: &Value) -> bool {
    match allowed(node) {
        Some(values) => !values.into_iter().any(|value| kind_takes(node, value)),
        None => !KINDS.iter().any(|kind| typed(node, kind)),
    }
}

/// The cases of a property that a condition compares to `compared`, when its schema is `node`:
/// each compared value that `node` allows, and another when `node` allows a value not compared.
fn domain(node: &Value, compared: &[Value]) -> Vec<Member> {
    let fits = |value: &&Value| takes(node, value);
    let equal = compared.iter().filter(fits).cloned().map(Member::Equal);
    let mut members: Vec<Member> = equal.collect();
    let both = listed_in(compared, &Value::Bool(true)) && listed_in(compared, &Value::Bool(false));
    let other = if let Some(values) = allowed(node) {
        values
            .into_iter()
            .any(|value| kind_takes(node, value) && !listed_in(compared, value))
    } else {
        let endless = ["number", "integer", "string", "array", "object"];
        endless.iter().any(|kind| typed(node, kind))
            || (typed(node, "boolean") && !both)
            || (typed(node, "null") && !listed_in(compared, &Value::Null))
    };
    if other {
        members.push(Member::Other);
    }
    members
}

/// One case of the properties that a schema on the way to the block requires or compares.
type Case<'a> = BTreeMap<&'a str, &'a Member>;

/// Whether the case meets `schema`, a condition in the fragment the hold check decides.
fn meets(schema: &Value, case: &Case<'_>) -> bool {
    let object = match schema {
        Value::Bool(value) => return *value,
        Value::Object(object) => object,
        _ => return true,
    };
    let present = |name: &str| {
        case.get(name)
            .is_some_and(|member| **member != Member::Absent)
    };
    let required = object.get("required").and_then(Value::as_array);
    let mut required = required.into_iter().flatten().filter_map(Value::as_str);
    let fits = |(name, entry): (&String, &Value)| {
        match case.get(name.as_str()) {
        None | Some(Member::Absent) => true,
        Some(member) => match entry {
            Value::Bool(value) => *value,
            _ => allowed(entry).is_none_or(
                |values| matches!(member, Member::Equal(value) if values.iter().any(|known| same(known, value))),
            ),
        },
    }
    };
    let properties = object.get("properties").and_then(Value::as_object);
    let mut properties = properties.into_iter().flatten();
    required.all(present) && properties.all(fits) && conditions(object, case)
}

/// Whether the case meets the applicators of `object`: `allOf`, `anyOf`, `oneOf`, `not`, and `if`
/// with its `then` and `else`. `then` and `else` without `if` apply nothing, as in JSON Schema.
fn conditions(object: &Map<String, Value>, case: &Case<'_>) -> bool {
    let list = |keyword: &str| object.get(keyword).and_then(Value::as_array);
    let meet = |schema: &Value| meets(schema, case);
    let branch = |schema: &Value| if meet(schema) { "then" } else { "else" };
    list("allOf").is_none_or(|all| all.iter().all(meet))
        && list("anyOf").is_none_or(|all| all.iter().any(meet))
        && list("oneOf").is_none_or(|all| all.iter().filter(|&schema| meet(schema)).count() == 1)
        && object.get("not").is_none_or(|schema| !meet(schema))
        && object
            .get("if")
            .is_none_or(|schema| object.get(branch(schema)).is_none_or(meet))
}

/// Why no object that the schema at `here` allows has its property `next`, or `None` when one
/// does. The check tries every case of the properties that `here` requires or that its
/// conditions require or compare: absent unless required, and present unless no value fits its
/// schema, or it is undeclared where `here` closes its properties. A present property that a
/// condition compares takes each compared value its schema allows, and another when its schema
/// allows one; that schema may constrain only by `type`, `const`, and `enum`. Whether a value
/// fits the schema of any other property `exists` decides; when it decides neither way, the
/// check finds the hold impossible only if no case meets the conditions even with the property
/// present, and refuses it if a case meets them only then. `next` is present. Some case meets the
/// conditions of `here` exactly when such an object exists.
fn forbids(reach: &Reach, here: &Located, next: &str) -> Option<String> {
    let object = here.node.as_object()?;
    let required = object.get("required").and_then(Value::as_array);
    let required: Vec<&str> = required
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let closed = object.get("additionalProperties") == Some(&Value::Bool(false));
    let mut names: BTreeMap<String, (bool, Vec<Value>)> = BTreeMap::new();
    for name in &required {
        names.entry((*name).to_owned()).or_default();
    }
    for keyword in APPLICATORS {
        if let Some(value) = object.get(*keyword) {
            mentions(value, &mut names);
        }
    }
    names.remove(next);
    let (members, undecided) = match members(reach, here, &names, &required, closed) {
        Ok(found) => found,
        Err(finding) => return Some(finding),
    };
    let other = Member::Other;
    let meet = |hopeful: bool| -> Result<bool, String> {
        let options: Vec<(&str, Vec<&Member>)> = members
            .iter()
            .map(|(name, options, unsure)| {
                let mut options: Vec<&Member> = options.iter().collect();
                if *unsure && hopeful {
                    options.push(&other);
                }
                (*name, options)
            })
            .collect();
        let count = options.iter().fold(1_usize, |all, (_, options)| {
            all.saturating_mul(options.len())
        });
        if count > MOST_CASES {
            let at = &here.at;
            return Err(outside(&format!(
                "conditions at `{at}` with more than {MOST_CASES} cases"
            )));
        }
        Ok((0..count).any(|mut index| {
            let mut case = Case::new();
            for (name, options) in &options {
                case.insert(*name, options[index % options.len()]);
                index /= options.len();
            }
            case.insert(next, &other);
            conditions(object, &case)
        }))
    };
    let hopeful = match meet(true) {
        Ok(allows) => allows,
        Err(finding) => return Some(finding),
    };
    if !hopeful {
        return Some(format!(
            "names a property that no output can have: no object that `{}` allows has `{next}`, \
             given the properties it requires, the properties it allows no value for, and its \
             conditions",
            here.at
        ));
    }
    match (undecided, meet(false)) {
        (_, Err(finding)) => Some(finding),
        (Some(at), Ok(false)) => Some(neither(&at)),
        _ => None,
    }
}

/// Each property's name, its cases, and whether `exists` decides its schema neither way.
type Members<'a> = Vec<(&'a str, Vec<Member>, bool)>;

/// The cases of each property in `names` that the schema at `here` requires or that its
/// conditions require or compare, with whether `exists` decides its schema neither way, and where
/// the first such schema is; or a finding for a schema the check doesn't read.
fn members<'a>(
    reach: &Reach,
    here: &Located,
    names: &'a BTreeMap<String, (bool, Vec<Value>)>,
    required: &[&str],
    closed: bool,
) -> Result<(Members<'a>, Option<String>), String> {
    let declared = here.node.get("properties").and_then(Value::as_object);
    let mut members = Vec::new();
    let mut undecided = None;
    for (name, (compared, values)) in names {
        let schema = declared.and_then(|all| all.get(name));
        let mut options = Vec::new();
        if !required.contains(&name.as_str()) {
            options.push(Member::Absent);
        }
        let mut unsure = false;
        if *compared {
            if schema.is_some()
                && let Some(finding) = inexact_at(reach, &here.spot.child(&["properties", name]))
            {
                return Err(finding);
            }
            if schema.map_or(!closed, |schema| !empty(schema)) {
                let schema = schema.unwrap_or(&Value::Bool(true));
                let mut keywords = schema
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, _)| k.as_str());
                let beyond = |keyword: &&str| {
                    CONSTRAINING.contains(keyword) && !["type", "const", "enum"].contains(keyword)
                };
                if let Some(keyword) = keywords.find(beyond) {
                    let at = format!("{}/properties/{}", here.at, token(name));
                    return Err(outside(&format!(
                        "`{keyword}` at `{at}`, a property whose value a condition tests"
                    )));
                }
                options.extend(domain(schema, values));
            }
        } else if schema.is_some() {
            let spot = here.spot.child(&["properties", name]);
            if let Some((reference, at, refused)) = unreadable(reach, &spot) {
                return Err(unfollowed(&reference, &reach.at(&at), &refused));
            }
            if let Some(finding) = inexact_at(reach, &spot) {
                return Err(finding);
            }
            match exists(reach, &spot, exists::ALL) {
                Verdict::Possible => options.push(Member::Other),
                Verdict::Impossible => {}
                Verdict::Undecided => {
                    unsure = true;
                    undecided.get_or_insert_with(|| reach.at(&spot));
                }
            }
        } else if !closed {
            options.push(Member::Other);
        }
        members.push((name.as_str(), options, unsure));
    }
    Ok((members, undecided))
}

/// A finding for a schema at `at` that `exists` decides neither way.
fn neither(at: &str) -> String {
    outside(&format!(
        "a schema at `{at}` for which this check can neither build a value nor prove there is \
         none"
    ))
}

/// A finding for the first number in the schema at `spot`, or in a schema it references, that
/// the check can't compare exactly, or `None` when it compares each one exactly.
fn inexact_at(reach: &Reach, spot: &Spot) -> Option<String> {
    Some(outside(&match numbers::inexact(reach, spot)? {
        Inexact::Number(text, at) => format!(
            "the number `{text}` at `{}`, which this check can't compare exactly",
            reach.at(&at)
        ),
        Inexact::Step(text, at) => format!(
            "the step `{text}` at `{}`, which isn't a whole number, so this check can't decide \
             its multiples exactly",
            reach.at(&at)
        ),
    }))
}

/// A finding for the file that holds `spot`, which follows a draft other than JSON Schema
/// 2020-12 or gives a node an `$id`, either of which changes what its keywords and references
/// mean.
fn unplain(reach: &Reach, spot: &Spot) -> String {
    outside(&format!(
        "a schema file, `{}`, that follows a draft other than JSON Schema 2020-12 or gives a \
         node an `$id`",
        reach.shown(&spot.doc)
    ))
}

/// A finding for a schema reference, `reference` at `at`, that the check doesn't follow.
fn unfollowed(reference: &str, at: &str, refused: &Refused) -> String {
    match refused {
        Refused::NotPlain => format!(
            "names a schema reference, `{reference}` at `{at}`, whose file part isn't a plain \
             relative path"
        ),
        Refused::Outside => format!(
            "names a schema reference, `{reference}` at `{at}`, to a file outside the folder \
             that holds the workflow's folder"
        ),
        Refused::Missing => UNRESOLVED.into(),
    }
}

/// Follows the `$ref` chain from `here`, up to eight references deep, and checks each node it
/// meets as a node of `role`. A reference whose fragment isn't a JSON pointer, such as an anchor
/// or a percent-encoded name, isn't followed. A file reference is read only when its file part
/// is a plain relative path, `/`-separated names of letters, digits, `.`, `_`, and `-`, read from
/// the referring file's folder, and that file, its links resolved, is in the folder that holds
/// the workflow's folder.
fn follow(reach: &Reach, mut here: Located, role: Role) -> Result<Located, String> {
    for _ in 0..8 {
        if let Some(found) = unread(&here, role, "") {
            return Err(outside(&found));
        }
        let Some(Value::String(reference)) = here.node.get("$ref").cloned() else {
            return Ok(here);
        };
        let fragment = reference
            .split_once('#')
            .map_or("", |(_, fragment)| fragment);
        let pointer = fragment.is_empty() || fragment.starts_with('/');
        let target = match reach.resolve(&here.spot, &reference) {
            Ok(Some(target)) if pointer && !fragment.contains('%') => target,
            Err(refused) if pointer && !fragment.contains('%') => {
                return Err(unfollowed(&reference, &here.at, &refused));
            }
            _ => {
                let at = &here.at;
                let what = format!(
                    "`$ref` to `{reference}` at `{at}`, whose fragment isn't a JSON pointer"
                );
                return Err(outside(&what));
            }
        };
        if !reach.plain(&target.doc) {
            return Err(unplain(reach, &target));
        }
        here.node = reach.value(&target).ok_or(UNRESOLVED)?;
        here.at = reach.at(&target);
        here.spot = target;
    }
    Err(UNRESOLVED.into())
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

/// Whether a schema node's `type` allows values of the JSON Schema type `kind`. A node without a
/// `type` allows every kind, unless it is `false`.
fn typed(node: &Value, kind: &str) -> bool {
    match node.get("type") {
        None => node != &Value::Bool(false),
        Some(Value::String(named)) => named == kind,
        Some(Value::Array(list)) => list.iter().any(|named| named == kind),
        Some(_) => false,
    }
}

/// Whether a schema node allows `value` by its `type`, `const`, and `enum`.
fn takes(node: &Value, value: &Value) -> bool {
    kind_takes(node, value)
        && allowed(node).is_none_or(|values| values.iter().any(|known| same(known, value)))
}

/// Whether `values` lists `value`, as JSON Schema compares values.
fn listed_in(values: &[Value], value: &Value) -> bool {
    values.iter().any(|known| same(known, value))
}

/// Whether a schema node admits a value of one of `kinds`: its `type` allows that kind and, when
/// it has a `const` or an `enum`, one of the values they allow is of that kind and `readable`.
fn admits(node: &Value, kinds: &[&str], readable: impl Fn(&Value) -> bool) -> bool {
    let Some(values) = allowed(node) else {
        return kinds.iter().any(|kind| typed(node, kind));
    };
    let fits = |value: &Value| {
        kinds.contains(&type_of(value)) && typed(node, type_of(value)) && readable(value)
    };
    values.into_iter().any(fits)
}

/// The values that a schema node's `const` and `enum` both allow, or `None` when it has neither.
/// Values compare as JSON Schema compares them, numbers by their exact value.
fn allowed(node: &Value) -> Option<Vec<&Value>> {
    let (only, listed) = (node.get("const"), node.get("enum"));
    if only.is_none() && listed.is_none() {
        return None;
    }
    let listed = listed.map(|all| all.as_array().map_or(&[][..], Vec::as_slice));
    let allowed = |value: &&Value| {
        only.is_none_or(|only| same(only, value)) && listed.is_none_or(|all| listed_in(all, value))
    };
    let values = only.into_iter().chain(listed.into_iter().flatten());
    Some(values.filter(allowed).collect())
}

/// How a schema on the way to a block differs from an object, as a finding names it: it allows
/// an array, whose items a hold never reads through `properties`, or it can't be an object.
/// `None` when its `type` allows `object` and not `array`.
fn unlike_object(node: &Value) -> Option<&'static str> {
    if admits(node, &["array"], |_| true) {
        Some("allows an array")
    } else if admits(node, &["object"], |_| true) {
        None
    } else {
        Some("can't be an object")
    }
}

/// Why the hold `pointer`, followed through `schema`, the output schema at `root`, doesn't name a
/// block the runner can read, or `None` when it does. The schemas on the way, the block, and its
/// fields use only the keywords this check reads. `resumable` lists the workflow inputs the step
/// reads.
fn unfit_hold(
    reach: &Reach,
    schema: &Value,
    root: &Spot,
    pointer: &str,
    resumable: &[&str],
) -> Option<String> {
    let Some(tokens) = decoded(pointer) else {
        return Some(NOT_A_PROPERTY.into());
    };
    if !reach.plain(&root.doc) {
        return Some(unplain(reach, root));
    }
    let mut here = Located {
        spot: root.clone(),
        node: schema.clone(),
        at: reach.at(root),
    };
    for token in &tokens {
        if let Some(found) = unread(&here, Role::Path, token) {
            return Some(outside(&found));
        }
        if let Some(kind) = unlike_object(&here.node) {
            return Some(format!(
                "passes through `{}`, which {kind}; {OBJECTS}",
                here.at
            ));
        }
        let Some(node) = here.node.get("properties").and_then(|all| all.get(token)) else {
            return Some(NOT_A_PROPERTY.into());
        };
        if let Some(found) = forbids(reach, &here, token) {
            return Some(found);
        }
        let next = here.property(token, node);
        here = next;
    }
    match follow(reach, here, Role::Block) {
        Err(problem) => Some(problem),
        Ok(block) => unfit_block(reach, &block, resumable),
    }
}

/// The fields of a block that the runner reads.
const FIELDS: [&str; 3] = ["cause", "clears", "input"];

/// Why the block at `block` can't hold the run, or `None` when it can: whether its schema allows
/// an object the runner holds the run with, one whose `cause` and `clears` are strings and whose
/// `input` is absent, null, or in `resumable`, a workflow input that the step reads, so that its
/// new version resumes the run. When the block has a `const` or an `enum`, a JSON Schema
/// evaluator tests each value listed against the block, and one of them has to be such an
/// object. Otherwise its `type` allows an object; when it closes its properties, it declares
/// `cause`, `clears`, and every property it requires; each of `cause` and `clears` that it
/// declares allows a string; an `input` that it requires allows null or a name in `resumable`;
/// and each other property it requires and declares has a schema that allows a value, which
/// `exists` decides. Its properties constrain separate values, so such an object exists exactly
/// when each of them does. `pattern`, `minLength`, `maxLength`, and `format` stand only in a
/// `cause` or `clears` that is free text, never in `input` or beside a `const` or an `enum` on
/// the field or the block.
fn unfit_block(reach: &Reach, block: &Located, resumable: &[&str]) -> Option<String> {
    let node = &block.node;
    let required: Vec<&str> = node
        .get("required")
        .and_then(Value::as_array)
        .map(|all| all.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let properties = node.get("properties").and_then(Value::as_object);
    let declared = |name: &str| properties.and_then(|all| all.get(name));
    let closed = node.get("additionalProperties") == Some(&Value::Bool(false));
    let lacks = closed && (declared("cause").is_none() || declared("clears").is_none());
    let fields: Vec<_> = FIELDS
        .into_iter()
        .map(|field| {
            let here = declared(field);
            let here = here.map(|schema| follow(reach, block.property(field, schema), Role::Field));
            (field, here)
        })
        .collect();
    let listed = allowed(node).is_some();
    if listed {
        if let Some((reference, at, refused)) = unreadable(reach, &block.spot) {
            return Some(unfollowed(&reference, &reach.at(&at), &refused));
        }
        if let Some(finding) = inexact_at(reach, &block.spot) {
            return Some(finding);
        }
        if reach.verify(&block.spot, &Value::Null).is_none() {
            return Some(outside(&format!(
                "a schema at `{}` that a JSON Schema evaluator can't compile",
                block.at
            )));
        }
    }
    let measured = fields.iter().find_map(|(field, here)| match here {
        Some(Ok(here)) => untested(field, here, listed),
        _ => None,
    });
    if let Some(found) = measured {
        return Some(outside(&found));
    }
    let holds = |value: &Value| {
        Hold::check(value).is_ok() && reach.verify(&block.spot, value) == Some(true)
    };
    if !admits(node, &["object"], holds) || lacks {
        return Some(CANT_HOLD.into());
    }
    if let Some(name) = required
        .iter()
        .find(|name| closed && declared(name).is_none())
    {
        return Some(format!(
            "names a block that requires `{name}` and closes its properties without declaring \
             it, so no output can hold the run"
        ));
    }
    if !listed && let Some(problem) = unfit_required(reach, block, &required) {
        return Some(problem);
    }
    let resumed = |value: &Value| {
        let input = value.get("input").and_then(Value::as_str);
        holds(value) && input.is_none_or(|input| resumable.contains(&input))
    };
    if !admits(node, &["object"], resumed) {
        return Some(
            "names a block whose `const` or `enum` lists only blocks whose `input` isn't a \
             workflow input that the step reads"
                .into(),
        );
    }
    let required = required.contains(&"input");
    fields.into_iter().find_map(|(field, here)| {
        let here = match here? {
            Err(problem) => return Some(problem),
            Ok(here) => here,
        };
        if field == "input" {
            return (required && !resumes(&here.node, resumable)).then(|| {
                "names a block whose required `input` can be neither null nor a workflow input \
                 that the step reads"
                    .into()
            });
        }
        if let Some((reference, at, refused)) = unreadable(reach, &here.spot) {
            return Some(unfollowed(&reference, &reach.at(&at), &refused));
        }
        match exists(reach, &here.spot, STRING) {
            Verdict::Possible => None,
            Verdict::Impossible => Some(format!("names a block whose `{field}` can't be a string")),
            Verdict::Undecided => Some(neither(&here.at)),
        }
    })
}

/// Why no output has every property other than `cause`, `clears`, and `input` that the block at
/// `block` requires and declares, or `None` when some output can: a schema that allows no value
/// proves none can, before any schema the check doesn't follow or decides neither way.
fn unfit_required(reach: &Reach, block: &Located, required: &[&str]) -> Option<String> {
    let mut refusal = None;
    for name in required.iter().filter(|name| !FIELDS.contains(name)) {
        let Some(schema) = block.node.get("properties").and_then(|all| all.get(*name)) else {
            continue;
        };
        let what = if schema == &Value::Bool(false) {
            "whose schema is `false`"
        } else {
            let spot = block.spot.child(&["properties", name]);
            if let Some((reference, at, refused)) = unreadable(reach, &spot) {
                refusal.get_or_insert_with(|| unfollowed(&reference, &reach.at(&at), &refused));
                continue;
            }
            if let Some(finding) = inexact_at(reach, &spot) {
                refusal.get_or_insert(finding);
                continue;
            }
            match exists(reach, &spot, exists::ALL) {
                Verdict::Possible => continue,
                Verdict::Impossible => "whose schema allows no value",
                Verdict::Undecided => {
                    refusal.get_or_insert_with(|| neither(&reach.at(&spot)));
                    continue;
                }
            }
        };
        return Some(format!(
            "names a block that requires `{name}`, {what}, so no output can hold the run"
        ));
    }
    refusal
}

/// The first of `pattern`, `minLength`, `maxLength`, and `format` in the block's `field` at
/// `here` that stands where the hold check doesn't read it, as a finding names it: any of them
/// in `input`, whose value is null or a workflow input name, and in a `cause` or `clears` that
/// has a `const` or an `enum`, or whose block has one, when `listed`.
fn untested(field: &str, here: &Located, listed: bool) -> Option<String> {
    let tested = field == "input" || listed || allowed(&here.node).is_some();
    let object = here.node.as_object().filter(|_| tested)?;
    let keyword = ["pattern", "minLength", "maxLength", "format"]
        .into_iter()
        .find(|keyword| object.contains_key(*keyword))?;
    Some(format!("`{keyword}` at `{}`", here.at))
}

/// Whether an `input` schema node allows null or the name of an input in `resumable`, by its
/// `type`, `const`, and `enum`.
fn resumes(node: &Value, resumable: &[&str]) -> bool {
    let named = |name: &&str| takes(node, &Value::from(*name));
    takes(node, &Value::Null) || resumable.iter().any(named)
}

/// Follows a JSON pointer through the schema's `properties` and reports whether its `type` is
/// `kind`.
fn typed_property(schema: &Value, pointer: &str, kind: &str) -> bool {
    property(schema, pointer).is_some_and(|node| node.get("type") == Some(&Value::from(kind)))
}

/// Checks the step's transitions. `schema` is the output schema with its root node in `reach`.
fn transitions(
    workflow: &Workflow,
    step: &Step,
    schema: Option<(&Value, &Spot)>,
    reach: &Reach,
) -> Vec<String> {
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
    match rules.output_failure.as_deref() {
        Some(COMPLETE) => {
            findings.push("an output failure transition cannot complete the workflow".into());
        }
        Some(to) if to != step.id && to != BLOCKED => findings.push(format!(
            "an output failure transition returns to its own step `{}` or to `{BLOCKED}`, not \
             `{to}`",
            step.id
        )),
        _ => {}
    }
    let targets = rules
        .success
        .iter()
        .chain(&rules.failure)
        .chain(&rules.output_failure);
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
        let Some((schema, root)) = schema else {
            continue;
        };
        let read = step.inputs.iter().flatten();
        let resumable: Vec<&str> = read
            .filter(|input| workflow.inputs.contains(input))
            .map(String::as_str)
            .collect();
        if let Some(problem) = unfit_hold(reach, schema, root, hold, &resumable) {
            findings.push(format!("branch hold `{hold}` {problem}"));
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
    success.map(|to| (to.as_str(), true)).chain(
        rules
            .failure
            .iter()
            .chain(&rules.output_failure)
            .map(|to| (to.as_str(), false)),
    )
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
