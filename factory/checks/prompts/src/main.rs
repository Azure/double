//! Checks the output a service-build step returned: the step's output schema from the workflow,
//! then the rules that tie the output to the inputs it was built from.
//!
//! Usage: `prompts --workflow FILE --step ID --output FILE [--input NAME FILE]...`
//! Exit status 0 means the output passes; 1 lists every failure on standard error.
use boon::{Compiler, Schemas};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use yaml_rust2::YamlLoader;

mod rules;

struct Arguments {
    workflow: PathBuf,
    step: String,
    output: PathBuf,
    inputs: BTreeMap<String, PathBuf>,
}

fn arguments() -> Result<Arguments, String> {
    let mut args = std::env::args().skip(1);
    let (mut workflow, mut step, mut output) = (None, None, None);
    let mut inputs = BTreeMap::new();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("`{flag}` needs a value"));
        match flag.as_str() {
            "--workflow" => workflow = Some(PathBuf::from(value()?)),
            "--step" => step = Some(value()?),
            "--output" => output = Some(PathBuf::from(value()?)),
            "--input" => {
                let name = value()?;
                let path = args.next().ok_or("`--input` needs a name and a file")?;
                inputs.insert(name, PathBuf::from(path));
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(Arguments {
        workflow: workflow.ok_or("`--workflow` is required")?,
        step: step.ok_or("`--step` is required")?,
        output: output.ok_or("`--output` is required")?,
        inputs,
    })
}

/// The output schema the workflow names for `step`, resolved against the workflow's directory.
fn output_schema(workflow: &Path, step: &str) -> Result<PathBuf, String> {
    let text = fs::read_to_string(workflow)
        .map_err(|error| format!("cannot read {}: {error}", workflow.display()))?;
    let documents = YamlLoader::load_from_str(&text).map_err(|error| error.to_string())?;
    let steps = documents
        .first()
        .and_then(|document| document["steps"].as_vec())
        .ok_or("the workflow has no steps")?;
    let found = steps
        .iter()
        .find(|candidate| candidate["id"].as_str() == Some(step))
        .ok_or(format!("the workflow has no step `{step}`"))?;
    let schema = found["output_schema"]
        .as_str()
        .ok_or(format!("step `{step}` names no output schema"))?;
    Ok(workflow.parent().unwrap_or(Path::new(".")).join(schema))
}

/// A `file:` URL for a local path, so relative `$ref`s resolve beside the schema.
fn file_url(path: &Path) -> Result<String, String> {
    let full = fs::canonicalize(path)
        .map_err(|error| format!("cannot find {}: {error}", path.display()))?;
    let text = full.display().to_string();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).replace('\\', "/");
    Ok(if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    })
}

fn read_json(path: &Path) -> Result<Value, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("{} is not one JSON value: {error}", path.display()))
}

fn check(arguments: &Arguments) -> Result<Vec<String>, String> {
    let output = read_json(&arguments.output)?;
    let schema = output_schema(&arguments.workflow, &arguments.step)?;
    let mut schemas = Schemas::new();
    let mut compiler = Compiler::new();
    compiler.enable_format_assertions();
    let index = compiler
        .compile(&file_url(&schema)?, &mut schemas)
        .map_err(|error| format!("cannot compile {}: {error:#}", schema.display()))?;
    if let Err(error) = schemas.validate(&output, index) {
        return Ok(vec![format!(
            "the output does not match {}:\n{error:#}",
            schema.display()
        )]);
    }
    let mut inputs = BTreeMap::new();
    for (name, path) in &arguments.inputs {
        inputs.insert(name.clone(), read_json(path)?);
    }
    Ok(rules::check(&arguments.step, &output, &inputs))
}

fn main() -> ExitCode {
    let result = arguments().and_then(|arguments| check(&arguments));
    match result {
        Ok(failures) if failures.is_empty() => ExitCode::SUCCESS,
        Ok(failures) => {
            let unique: BTreeSet<_> = failures.into_iter().collect();
            for failure in unique {
                eprintln!("{failure}");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
