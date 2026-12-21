//! `prompts --run-acceptance` runs the acceptance check on the package the evaluation built.
use crate::{
    stand_in,
    support::{Tree, WORKFLOW, fixture},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use yaml_rust2::YamlLoader;

/// The suite the evaluation fixture names, relative to the service worktree.
pub(crate) const SUITE: &str = "tests/acceptance/resource-groups/suite.toml";

/// Puts the `acceptance` stand-in on the tree's `PATH`, writes the suite file, and scripts the
/// stand-in to exit with `exit` and report `report`. Returns the suite's path.
pub(crate) fn script_acceptance(tree: &Tree, exit: u8, report: &Value) -> PathBuf {
    stand_in::install_acceptance(tree);
    let suite = tree.work().join(SUITE);
    fs::create_dir_all(suite.parent().unwrap()).unwrap();
    fs::write(&suite, "# The required scenarios for resource groups.\n").unwrap();
    let script = json!({ "exit": exit, "report": report });
    fs::write(
        suite.with_extension("toml.stand-in.json"),
        script.to_string(),
    )
    .unwrap();
    suite
}

/// The image the evaluation fixture built.
pub(crate) fn evaluated_image() -> String {
    fixture("check-and-repair")["package"]["image"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub(crate) fn acceptance_runs_on_the_evaluated_package() {
    let tree = Tree::new("adapter-pass");
    let suite = script_acceptance(&tree, 0, &fixture("run-acceptance"));
    let evaluation = tree.write("evaluation", &fixture("check-and-repair"));
    let ran = tree.prompts(&[
        "--run-acceptance",
        "--evaluation",
        evaluation.to_str().unwrap(),
    ]);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let report: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(report["product"], json!(evaluated_image()));
    assert_eq!(report, fixture("run-acceptance"));
    let written = fs::read_to_string(suite.with_extension("toml.report-path")).unwrap();
    assert!(
        !PathBuf::from(written.trim()).exists(),
        "the report file {written} was left behind"
    );
    assert!(ran.stderr.contains("Run ID: stand-in"), "{}", ran.stderr);
}

/// A rejection reaches the runner as a failed command with the report as its output.
pub(crate) fn rejected_acceptance_keeps_its_exit_status() {
    let tree = Tree::new("adapter-reject");
    let mut report = fixture("run-acceptance");
    report["accepted"] = json!(false);
    report["reasons"] = json!(["required scenario rg-delete failed"]);
    script_acceptance(&tree, 1, &report);
    let evaluation = tree.write("evaluation", &fixture("check-and-repair"));
    let ran = tree.prompts(&[
        "--run-acceptance",
        "--evaluation",
        evaluation.to_str().unwrap(),
    ]);
    assert_eq!(ran.code, Some(1), "{}", ran.stderr);
    let printed: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(printed["accepted"], json!(false));

    let mut unsuited = fixture("check-and-repair");
    unsuited["package"].as_object_mut().unwrap().remove("suite");
    let evaluation = tree.write("unsuited", &unsuited);
    let usage = tree.prompts(&[
        "--run-acceptance",
        "--evaluation",
        evaluation.to_str().unwrap(),
    ]);
    assert_eq!(usage.code, Some(2), "{}", usage.stderr);
    assert!(usage.stderr.contains("suite"), "{}", usage.stderr);
}

/// The workflow's acceptance and replay commands pass contract 12, so the acceptance check runs
/// its cargo commands in the pinned build image. `DOUBLE_ACCEPTANCE_HOST_CARGO=1` opts out, and a
/// run pinned to a workflow whose commands pass no contract keeps the host's cargo.
pub(crate) fn workflow_runs_acceptance_cargo_in_the_build_image() {
    let tree = Tree::new("adapter-image");
    let suite = script_acceptance(&tree, 0, &fixture("run-acceptance"));
    let inputs = [
        (
            "{input:check-and-repair}",
            tree.write("evaluation", &fixture("check-and-repair")),
        ),
        (
            "{input:write-service-docs}",
            tree.write("docs", &fixture("write-service-docs")),
        ),
        (
            "{input:run-acceptance}",
            tree.write("acceptance", &fixture("run-acceptance")),
        ),
    ];
    let text = fs::read_to_string(tree.work().join(WORKFLOW)).unwrap();
    let workflow = &YamlLoader::load_from_str(&text).unwrap()[0];
    for (step, record) in [
        ("run-acceptance", "args"),
        ("replay-demonstrations", "replay-args"),
    ] {
        let command = workflow["steps"]
            .as_vec()
            .unwrap()
            .iter()
            .find(|entry| entry["id"].as_str() == Some(step))
            .unwrap()["command"]
            .as_vec()
            .unwrap()
            .iter()
            .skip(1)
            .map(|arg| {
                let arg = arg.as_str().unwrap();
                inputs
                    .iter()
                    .find(|(name, _)| *name == arg)
                    .map_or_else(|| arg.to_owned(), |(_, path)| path.display().to_string())
            })
            .collect::<Vec<_>>();
        let at = command.iter().position(|arg| arg == "--contract").unwrap();
        let pinned = [&command[..at], &command[at + 2..]].concat();
        for (args, vars, image) in [
            (&command, &[][..], true),
            (
                &command,
                &[("DOUBLE_ACCEPTANCE_HOST_CARGO", "1")][..],
                false,
            ),
            (&pinned, &[][..], false),
        ] {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let ran = tree.prompts_env(&args, vars);
            assert_eq!(ran.code, Some(0), "{step}: {}", ran.stderr);
            let recorded = fs::read_to_string(suite.with_extension(format!("toml.{record}")));
            let recorded: Vec<String> = serde_json::from_str(&recorded.unwrap()).unwrap();
            assert_eq!(
                recorded.iter().any(|arg| arg == "--build-image"),
                image,
                "{step} with {vars:?} ran acceptance {recorded:?}"
            );
        }
    }
}
