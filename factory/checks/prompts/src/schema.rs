//! Validates a step's output against the JSON Schema the workflow names for it.
use crate::{Defect, defect};
use boon::{Compiler, ErrorKind, Schemas, ValidationError};
use serde_json::Value;
use std::{fs, path::Path};

/// The schema path as boon loads it: absolute, so relative `$ref`s resolve beside the schema.
fn location(schema: &Path) -> Result<String, String> {
    let full = fs::canonicalize(schema)
        .map_err(|error| format!("cannot find {}: {error}", schema.display()))?;
    let text = full.to_string_lossy();
    Ok(text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned())
}

/// The output's schema defects: missing evidence, then every other mismatch.
pub(crate) fn validate(schema: &Path, output: &Value) -> Result<Vec<Defect>, String> {
    let mut schemas = Schemas::new();
    let mut compiler = Compiler::new();
    compiler.enable_format_assertions();
    let index = compiler
        .compile(&location(schema)?, &mut schemas)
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
