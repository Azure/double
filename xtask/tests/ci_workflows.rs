//! The CI workflow calls every `ci-*.yml` file, so that one CI run covers every job, and every CI
//! job has a time limit.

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

/// A job without a time limit that hangs runs for GitHub's six hours, and a matrix entry without
/// a `timeout` leaves its job with no limit.
#[test]
fn every_ci_job_and_matrix_entry_has_a_time_limit() {
    let workflows = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows");
    let mut names: Vec<String> = fs::read_dir(&workflows)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("ci-"))
        .collect();
    names.extend(["coverage.yml".to_owned(), "samples.yml".to_owned()]);

    let mut missing = Vec::new();
    for name in &names {
        let workflow = load(&workflows.join(name));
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
