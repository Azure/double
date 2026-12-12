//! `prompts --run-acceptance` runs the acceptance check on the package the evaluation built.
use crate::{
    stand_in,
    support::{Tree, fixture},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

/// The suite the evaluation fixture names, relative to the service worktree.
pub(crate) const SUITE: &str = "services/resource-groups/acceptance/suite.toml";

/// Puts the `acceptance` stand-in on the tree's `PATH`, writes the suite file, and scripts the
/// stand-in to exit with `exit` and report `report`. Returns the suite's path.
pub(crate) fn script_acceptance(tree: &Tree, exit: u8, report: &Value) -> PathBuf {
    stand_in::install_acceptance(&tree.root.join("bin"));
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
