//! The CI workflow calls every `ci-*.yml` file, so that one CI run covers every job, and every CI
//! job has a time limit longer than its steps' own limits.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use yaml_rust2::{Yaml, YamlLoader};

fn load(path: &Path) -> Yaml {
    let text = fs::read_to_string(path).expect("a readable workflow");
    YamlLoader::load_from_str(&text)
        .expect("valid YAML")
        .remove(0)
}

/// A file that the CI workflow doesn't call never runs. A file with a trigger of its own runs
/// outside the CI run, so the release workflow, which follows that run, wouldn't wait for it.
#[test]
fn the_ci_workflow_calls_every_ci_file_and_nothing_else_triggers_them() {
    let workflows = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows");

    let ci = load(&workflows.join("ci.yml"));
    let called: BTreeSet<String> = ci["jobs"]
        .as_hash()
        .unwrap()
        .values()
        .map(|job| job["uses"].as_str().expect("a call").to_owned())
        .collect();

    let mut files = BTreeSet::new();
    for entry in fs::read_dir(&workflows).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if !name.starts_with("ci-") {
            continue;
        }
        let triggers: Vec<_> = load(&workflows.join(&name))["on"]
            .as_hash()
            .unwrap()
            .keys()
            .map(|trigger| trigger.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(triggers, ["workflow_call"], "{name}");
        files.insert(format!("./.github/workflows/{name}"));
    }
    assert_eq!(called, files);
}

/// The workflows whose jobs have time limits: each `ci-*.yml` file, Coverage and Samples.
fn limited_workflows() -> Vec<(String, Yaml)> {
    let workflows = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows");
    let mut names: Vec<String> = fs::read_dir(&workflows)
        .expect("a readable workflows folder")
        .map(|entry| {
            let name = entry.expect("a readable entry").file_name();
            name.into_string().expect("a UTF-8 file name")
        })
        .filter(|name| name.starts_with("ci-"))
        .collect();
    names.extend(["coverage.yml".to_owned(), "samples.yml".to_owned()]);
    names
        .into_iter()
        .map(|name| {
            let workflow = load(&workflows.join(&name));
            (name, workflow)
        })
        .collect()
}

/// A job without a time limit that hangs runs for GitHub's six hours, and a matrix entry without
/// a `timeout` leaves its job with no limit.
#[test]
fn every_ci_job_and_matrix_entry_has_a_time_limit() {
    let mut missing = Vec::new();
    for (name, workflow) in limited_workflows() {
        for (job, definition) in workflow["jobs"].as_hash().unwrap() {
            let job = format!("{name} {}", job.as_str().unwrap());
            match &definition["timeout-minutes"] {
                Yaml::Integer(minutes) if *minutes > 0 => {}
                Yaml::String(expression) if expression == "${{ matrix.entry.timeout }}" => {
                    for entry in definition["strategy"]["matrix"]["entry"]
                        .as_vec()
                        .expect("a matrix of entries")
                    {
                        if !matches!(entry["timeout"], Yaml::Integer(minutes) if minutes > 0) {
                            missing.push(format!("{job} entry {entry:?}"));
                        }
                    }
                }
                other => missing.push(format!("{job}: {other:?}")),
            }
        }
    }
    assert!(missing.is_empty(), "no time limit: {missing:#?}");
}

/// A step's own limit lets the steps after it report its failure, but only when the job's limit
/// is longer. Otherwise GitHub cancels the whole job first, and the later steps never run.
#[test]
fn every_step_limit_is_shorter_than_its_job_limit() {
    let mut too_long = Vec::new();
    for (name, workflow) in limited_workflows() {
        for (job, definition) in workflow["jobs"].as_hash().unwrap() {
            let job_limit = match &definition["timeout-minutes"] {
                Yaml::Integer(minutes) => *minutes,
                Yaml::String(_) => definition["strategy"]["matrix"]["entry"]
                    .as_vec()
                    .expect("a matrix of entries")
                    .iter()
                    .filter_map(|entry| entry["timeout"].as_i64())
                    .min()
                    .expect("an entry with a limit"),
                _ => continue,
            };
            let steps = definition["steps"].as_vec().into_iter().flatten();
            for step in steps.filter(|step| {
                step["timeout-minutes"]
                    .as_i64()
                    .is_some_and(|minutes| minutes >= job_limit)
            }) {
                too_long.push(format!(
                    "{name} {}: step {:?} has {} of the job's {job_limit} minutes",
                    job.as_str().unwrap(),
                    step["name"].as_str().unwrap_or("without a name"),
                    step["timeout-minutes"].as_i64().unwrap(),
                ));
            }
        }
    }
    assert!(
        too_long.is_empty(),
        "a step limit that can't fire: {too_long:#?}"
    );
}
