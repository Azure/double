//! Checks a workflow definition before the runner executes it.
use crate::run::record::Hold;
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
fn decoded(pointer: &str) -> Option<Vec<String>> {
    crate::pointer::tokens(pointer).filter(|_| pointer.starts_with('/'))
}

/// The keywords of JSON Schema 2020-12, and of the drafts before it, that constrain a value or
/// decide where a reference leads. Any other keyword, such as `title`, `$defs`, `format`, or one
/// JSON Schema doesn't define, only annotates.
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
];

/// The keywords that combine or condition subschemas.
const APPLICATORS: &[&str] = &["allOf", "anyOf", "oneOf", "not", "if", "then", "else"];

/// The subset of JSON Schema that the hold check reads, as each finding outside it lists it.
const SUBSET: &str = "this check reads only `type`, `properties`, `required`, \
                      `additionalProperties` as a boolean, and annotations such as `title` and \
                      `$defs` on the way to the block and in it; `const`, `enum`, and a `$ref` \
                      with only annotations beside it, to a JSON pointer in the file or in a file \
                      beside it, in the block and in its `cause`, `clears`, and `input`; \
                      `pattern`, `minLength`, and `maxLength` in a `cause` or `clears` that is \
                      free text, with no `const` or `enum` on it or on the block; and, on the way \
                      to the block, `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, and `else` \
                      that name the next property only in `required`";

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
        "pattern" | "minLength" | "maxLength" => role == Role::Field,
        _ => false,
    }
}

/// A schema node a hold reaches: the schema file it sits in, as the workflow or a reference
/// names it and as read, the output schema's directory, where every file a reference names
/// sits, the node, and where it is, as `FILE#POINTER`.
#[derive(Clone)]
struct Located {
    file: String,
    root: Value,
    base: PathBuf,
    node: Value,
    at: String,
}

impl Located {
    /// `node`, the schema of this node's property `name`.
    fn property(&self, name: &str, node: &Value) -> Self {
        let token = name.replace('~', "~0").replace('/', "~1");
        let at = format!("{}/properties/{token}", self.at);
        let node = node.clone();
        Self {
            node,
            at,
            ..self.clone()
        }
    }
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
            beside(value, &format!("{at}/{keyword}"), next)
        } else if checks(role, keyword, value) {
            None
        } else {
            Some(format!("`{keyword}` at `{at}`"))
        }
    })
}

/// Where a subschema of an applicator on the way to the block uses a keyword other than
/// `required`, nested applicators, and `properties` that don't name `next`, as the finding names
/// it. Such a subschema decides only which properties are present, never what `next` holds.
fn beside(value: &Value, at: &str, next: &str) -> Option<String> {
    if let Some(list) = value.as_array() {
        let mut items = list.iter().enumerate();
        return items.find_map(|(index, item)| beside(item, &format!("{at}/{index}"), next));
    }
    value.as_object()?.iter().find_map(|(keyword, value)| {
        let (keyword, at) = (keyword.as_str(), format!("{at}/{keyword}"));
        match keyword {
            "required" => None,
            "properties" => value
                .get(next)
                .map(|_| format!("`properties` naming `{next}` at `{at}`")),
            _ if APPLICATORS.contains(&keyword) => beside(value, &at, next),
            _ if CONSTRAINING.contains(&keyword) => Some(format!("`{keyword}` at `{at}`")),
            _ => None,
        }
    })
}

/// Follows the `$ref` chain from `here`, within the schema or to a schema file beside the output
/// schema, up to eight references deep, and checks each node it meets as a node of `role`. A
/// reference whose fragment isn't a JSON pointer, such as an anchor or a percent-encoded name,
/// isn't followed. A file reference is read only when it names a file alone, with no root,
/// drive, server, `.`, `..`, or separator, and that file, its links resolved, is in the output
/// schema's directory.
fn follow(mut here: Located, role: Role) -> Result<Located, String> {
    for _ in 0..8 {
        if let Some(found) = unread(&here, role, "") {
            return Err(outside(&found));
        }
        let Some(Value::String(reference)) = here.node.get("$ref").cloned() else {
            return Ok(here);
        };
        let (file, fragment) = reference.split_once('#').unwrap_or((&*reference, ""));
        if !(fragment.is_empty() || fragment.starts_with('/')) || fragment.contains('%') {
            let at = &here.at;
            let what =
                format!("`$ref` to `{reference}` at `{at}`, whose fragment isn't a JSON pointer");
            return Err(outside(&what));
        }
        if !file.is_empty() {
            let at = &here.at;
            let escapes = format!(
                "names a schema reference, `{reference}` at `{at}`, to a file outside the \
                 directory of its output schema"
            );
            let mut parts = Path::new(file).components();
            let alone = matches!(
                (parts.next(), parts.next()),
                (Some(Component::Normal(_)), None)
            );
            if !alone || file.contains(['/', '\\', ':']) {
                return Err(escapes);
            }
            let base = if here.base.as_os_str().is_empty() {
                Path::new(".")
            } else {
                here.base.as_path()
            };
            let dir = base.canonicalize().ok().ok_or(UNRESOLVED)?;
            let path = dir.join(file).canonicalize().ok().ok_or(UNRESOLVED)?;
            if path.parent() != Some(dir.as_path()) {
                return Err(escapes);
            }
            let text = fs::read_to_string(&path).ok().ok_or(UNRESOLVED)?;
            here.root = serde_json::from_str(&text).ok().ok_or(UNRESOLVED)?;
            file.clone_into(&mut here.file);
        }
        here.node = here.root.pointer(fragment).ok_or(UNRESOLVED)?.clone();
        here.at = format!("{}#{fragment}", here.file);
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
    typed(node, type_of(value)) && allowed(node).is_none_or(|values| values.contains(&value))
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
fn allowed(node: &Value) -> Option<Vec<&Value>> {
    let (only, listed) = (node.get("const"), node.get("enum"));
    if only.is_none() && listed.is_none() {
        return None;
    }
    let listed = listed.map(|all| all.as_array().map_or(&[][..], Vec::as_slice));
    let allowed = |value: &&Value| {
        only.is_none_or(|only| only == *value) && listed.is_none_or(|all| all.contains(value))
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

/// Why the hold `pointer`, followed through `schema`, the output schema at `file` in the directory
/// `base`, where every file its references name sits, doesn't name a block the runner can read,
/// or `None` when it does. The schemas on the way, the block, and its fields use only the
/// keywords this check reads. `resumable` lists the workflow inputs the step reads.
fn unfit_hold(
    schema: &Value,
    file: &str,
    base: &Path,
    pointer: &str,
    resumable: &[&str],
) -> Option<String> {
    let Some(tokens) = decoded(pointer) else {
        return Some(NOT_A_PROPERTY.into());
    };
    let (root, base) = (schema.clone(), base.to_path_buf());
    let (file, at) = (file.to_owned(), format!("{file}#"));
    let node = schema.clone();
    let mut here = Located {
        file,
        root,
        base,
        node,
        at,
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
        let next = here.property(token, node);
        here = next;
    }
    match follow(here, Role::Block) {
        Err(problem) => Some(problem),
        Ok(block) => unfit_block(&block, resumable),
    }
}

/// Why the block at `block` can't hold the run, or `None` when it can. A block is an object
/// that, when its properties are closed, declares `cause` and `clears`, and a `const` or an
/// `enum` on it lists such an object that a hold can read, that fits the block, and whose
/// `input`, when it names one, is in `resumable`. A listed object fits the block when it has
/// every property the block requires, only properties the block declares when it closes them,
/// and a `cause`, `clears`, and `input` that their schemas allow by `type`, `const`, and `enum`.
/// Each of `cause` and `clears` that the block declares admits the string the runner reads, and
/// an `input` it declares admits a string or null. When the block requires an `input` that can
/// only be one of some values, one of them that its `type` allows is null or in `resumable`, a
/// workflow input that the step reads, so that its new version resumes the run. `pattern`,
/// `minLength`, and `maxLength` stand only in a `cause` or `clears` that is free text, never in
/// `input` or beside a `const` or an `enum` on the field or the block, because the check doesn't
/// test values against them.
fn unfit_block(block: &Located, resumable: &[&str]) -> Option<String> {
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
    let read: [(&str, &[&str]); 3] = [
        ("cause", &["string"]),
        ("clears", &["string"]),
        ("input", &["string", "null"]),
    ];
    let fields: Vec<_> = read
        .into_iter()
        .map(|(field, kinds)| {
            let here = declared(field);
            let here = here.map(|schema| follow(block.property(field, schema), Role::Field));
            (field, kinds, here)
        })
        .collect();
    let fits = |value: &Value| {
        let Some(object) = value.as_object() else {
            return false;
        };
        required.iter().all(|name| object.contains_key(*name))
            && (!closed || object.keys().all(|name| declared(name).is_some()))
            && fields
                .iter()
                .all(|(field, _, here)| match (object.get(*field), here) {
                    (Some(value), Some(Ok(here))) => takes(&here.node, value),
                    _ => true,
                })
    };
    let holds = |value: &Value| Hold::check(value).is_ok() && fits(value);
    if !admits(node, &["object"], holds) || lacks {
        return Some(CANT_HOLD.into());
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
    let listed = allowed(node).is_some();
    fields.into_iter().find_map(|(field, kinds, here)| {
        let here = match here? {
            Err(problem) => return Some(problem),
            Ok(here) => here,
        };
        if let Some(found) = untested(field, &here, listed) {
            Some(outside(&found))
        } else if !admits(&here.node, kinds, |_| true) {
            let kinds = kinds.join(" or ");
            Some(format!("names a block whose `{field}` can't be a {kinds}"))
        } else if field == "input" && required && !resumes(&here.node, resumable) {
            Some(
                "names a block whose required `input` lists no workflow input that the step reads"
                    .into(),
            )
        } else {
            None
        }
    })
}

/// The first of `pattern`, `minLength`, and `maxLength` in the block's `field` at `here` that the
/// hold check would have to test values against, as a finding names it: any of them in `input`,
/// whose value is null or a workflow input name, and in a `cause` or `clears` that has a `const`
/// or an `enum`, or whose block has one, when `listed`.
fn untested(field: &str, here: &Located, listed: bool) -> Option<String> {
    let tested = field == "input" || listed || allowed(&here.node).is_some();
    let object = here.node.as_object().filter(|_| tested)?;
    let keyword = ["pattern", "minLength", "maxLength"]
        .into_iter()
        .find(|keyword| object.contains_key(*keyword))?;
    Some(format!("`{keyword}` at `{}`", here.at))
}

/// Whether an `input` schema node can be null or name an input in `resumable`, by the values its
/// `const` and `enum` list that its `type` allows, or isn't limited to a list of values.
fn resumes(node: &Value, resumable: &[&str]) -> bool {
    let resuming = |value: &&Value| {
        typed(node, type_of(value))
            && (value.is_null() || value.as_str().is_some_and(|name| resumable.contains(&name)))
    };
    allowed(node).is_none_or(|values| values.iter().any(resuming))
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
        let file = step.output_schema.as_deref().unwrap_or_default();
        let read = step.inputs.iter().flatten();
        let resumable: Vec<&str> = read
            .filter(|input| workflow.inputs.contains(input))
            .map(String::as_str)
            .collect();
        if let Some(problem) = unfit_hold(schema, file, base, hold, &resumable) {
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
