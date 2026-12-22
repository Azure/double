//! Validates a step's output against the JSON Schema the workflow names for it.
use crate::{Defect, defect};
use boon::{Compiler, ErrorKind, FileLoader, Schemas, UrlLoader, ValidationError};
use serde_json::Value;
use std::{error::Error, fs, path::Path};

/// The schema path as boon loads it: absolute, so relative `$ref`s resolve beside the schema.
fn location(schema: &Path) -> Result<String, String> {
    let full = fs::canonicalize(schema)
        .map_err(|error| format!("cannot find {}: {error}", schema.display()))?;
    let text = full.to_string_lossy();
    Ok(text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned())
}

/// The keyword that lists, by contract, the properties a schema object's `required` gained in
/// that contract. A run validated under an earlier contract doesn't need them.
const REQUIRED_FROM: &str = "x-required-from-contract";

/// Removes from each `required` list the properties added after `contract`.
fn relax(schema: &mut Value, contract: u8) {
    match schema {
        Value::Object(fields) => {
            let later: Vec<Value> = fields
                .get(REQUIRED_FROM)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter(|(since, _)| since.parse::<u8>().is_ok_and(|since| since > contract))
                .flat_map(|(_, names)| names.as_array().cloned().unwrap_or_default())
                .collect();
            if let Some(Value::Array(required)) = fields.get_mut("required") {
                required.retain(|name| !later.contains(name));
            }
            fields.values_mut().for_each(|value| relax(value, contract));
        }
        Value::Array(entries) => entries.iter_mut().for_each(|value| relax(value, contract)),
        _ => {}
    }
}

/// Loads each schema file a `$ref` names relaxed to the run's contract, as the step's own schema
/// is, so a result another schema embeds, such as the service result's `official`, keeps the
/// fields its contract required.
struct Relaxed(u8);

impl UrlLoader for Relaxed {
    fn load(&self, url: &str) -> Result<Value, Box<dyn Error>> {
        let mut document = FileLoader.load(url)?;
        relax(&mut document, self.0);
        Ok(document)
    }
}

/// The output's schema defects under `contract`: missing evidence, then every other mismatch.
pub(crate) fn validate(schema: &Path, output: &Value, contract: u8) -> Result<Vec<Defect>, String> {
    validate_without(schema, output, contract, None)
}

/// The output's schema defects under `contract`, as `validate` finds them, with the schema's
/// top-level property `omitted` left out, so an output that has it fails as one of a schema
/// without it.
pub(crate) fn validate_without(
    schema: &Path,
    output: &Value,
    contract: u8,
    omitted: Option<&str>,
) -> Result<Vec<Defect>, String> {
    validate_subschema(schema, output, contract, omitted, "")
}

/// Validates `output` against a subschema at `pointer`, independently of the containing result.
pub(crate) fn validate_at(
    schema: &Path,
    pointer: &str,
    output: &Value,
    contract: u8,
) -> Result<Vec<Defect>, String> {
    validate_subschema(schema, output, contract, None, pointer)
}

fn validate_subschema(
    schema: &Path,
    output: &Value,
    contract: u8,
    omitted: Option<&str>,
    pointer: &str,
) -> Result<Vec<Defect>, String> {
    let url = location(schema)?;
    let mut document: Value = serde_json::from_slice(
        &fs::read(schema).map_err(|error| format!("cannot read {}: {error}", schema.display()))?,
    )
    .map_err(|error| format!("{} is not JSON: {error}", schema.display()))?;
    relax(&mut document, contract);
    if let (Some(name), Some(Value::Object(properties))) = (omitted, document.get_mut("properties"))
    {
        properties.remove(name);
    }
    let mut schemas = Schemas::new();
    let mut compiler = Compiler::new();
    compiler.enable_format_assertions();
    compiler.use_loader(Box::new(Relaxed(contract)));
    compiler
        .add_resource(&url, document)
        .map_err(|error| format!("cannot load {}: {error}", schema.display()))?;
    let location = if pointer.is_empty() {
        url.clone()
    } else {
        format!("{url}#{pointer}")
    };
    let index = compiler
        .compile(&location, &mut schemas)
        .map_err(|error| format!("cannot compile {}: {error}", schema.display()))?;
    let Err(error) = schemas.validate(output, index) else {
        return Ok(Vec::new());
    };
    let mut leaves = Vec::new();
    flatten(&error, &mut leaves);
    Ok(leaves
        .into_iter()
        .map(|leaf| {
            let at = leaf.instance_location.to_string();
            let at = if at.is_empty() { "/".to_owned() } else { at };
            let code = if matches!(leaf.kind, ErrorKind::Required { .. }) {
                "evidence-missing"
            } else {
                "schema-invalid"
            };
            defect(code, format!("{at}: {}", leaf.kind))
        })
        .collect())
}

/// How many leaf errors sit under `error`.
fn count(error: &ValidationError<'_, '_>) -> usize {
    if error.causes.is_empty() {
        1
    } else {
        error.causes.iter().map(count).sum()
    }
}

/// Collects the leaf errors under `error`. Of the branches a `oneOf` or `anyOf` tried, only the
/// closest one, with the fewest leaves, explains the mismatch.
fn flatten<'e, 's, 'v>(
    error: &'e ValidationError<'s, 'v>,
    leaves: &mut Vec<&'e ValidationError<'s, 'v>>,
) {
    if error.causes.is_empty() {
        leaves.push(error);
        return;
    }
    if matches!(error.kind, ErrorKind::AnyOf | ErrorKind::OneOf(None))
        && let Some(closest) = error.causes.iter().min_by_key(|cause| count(cause))
    {
        flatten(closest, leaves);
        return;
    }
    for cause in &error.causes {
        flatten(cause, leaves);
    }
}
