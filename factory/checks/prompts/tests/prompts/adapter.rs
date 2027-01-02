//! `prompts --run-acceptance` runs the acceptance check on the package the evaluation built.
use crate::{
    stand_in,
    support::{Tree, WORKFLOW, fixture, repo},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use yaml_rust2::YamlLoader;

const VERSION_UPDATE: &str = "factory/workflows/version-update.yaml";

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

/// The build image's provisioning log, which the acceptance check keeps beside its report and
/// names on standard error before it provisions, stays where the check put it after
/// `--run-acceptance` and `--replay-demonstrations` return: the path standard error names still
/// opens, with what the check wrote, and is the one the report names in `provision_log`. When
/// provisioning fails before any report, that path still opens too.
pub(crate) fn the_provisioning_log_outlives_the_command() {
    let tree = Tree::new("adapter-provision-log");
    let suite = script_acceptance(&tree, 0, &fixture("run-acceptance"));
    let written = "$ provision.sh system\nreached the configured repository\n";
    fs::write(suite.with_extension("toml.provision-log"), written).unwrap();
    let temp = tree.root.join("temp");
    fs::create_dir_all(&temp).unwrap();
    let temp_text = temp.to_str().unwrap();
    let vars = [
        ("TMPDIR", temp_text),
        ("TMP", temp_text),
        ("TEMP", temp_text),
    ];
    let evaluation = tree.write("evaluation", &fixture("check-and-repair"));
    let docs = tree.write("docs", &fixture("write-service-docs"));
    let accepted = tree.write("acceptance", &fixture("run-acceptance"));
    let (evaluation, docs, accepted) = (
        evaluation.to_str().unwrap(),
        docs.to_str().unwrap(),
        accepted.to_str().unwrap(),
    );
    for fails in [false, true] {
        if fails {
            fs::write(suite.with_extension("toml.provision-fails"), "").unwrap();
        }
        for args in [
            vec!["--run-acceptance", "--evaluation", evaluation],
            vec![
                "--replay-demonstrations",
                "--docs",
                docs,
                "--evaluation",
                evaluation,
                "--acceptance",
                accepted,
            ],
        ] {
            let ran = tree.prompts_env(&args, &vars);
            let why = format!("{}, provisioning fails: {fails}", args[0]);
            let expected = if fails { 2 } else { 0 };
            assert_eq!(ran.code, Some(expected), "{why}: {}", ran.stderr);
            let log = stand_in::provisioning_log(&ran.stderr);
            let kept = fs::read_to_string(log)
                .unwrap_or_else(|error| panic!("{why}: {log} is gone: {error}"));
            assert_eq!(kept, written, "{why}");
            if !fails {
                let report: Value = serde_json::from_str(&ran.stdout).unwrap();
                assert_eq!(report["provision_log"], json!(log), "{why}");
            }
        }
    }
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

/// The arguments after the program of the command step `step` in the workflow `file`, with each
/// input placeholder that `inputs` names replaced by its file.
fn step_command(file: &str, step: &str, inputs: &[(&str, PathBuf)]) -> Vec<String> {
    let text = fs::read_to_string(repo().join(file)).unwrap();
    let workflow = &YamlLoader::load_from_str(&text).unwrap()[0];
    workflow["steps"]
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
        .collect::<Vec<_>>()
}

/// Every workflow command that runs acceptance passes a contract from 13, so the acceptance check runs
/// its cargo commands in the pinned build image: the service build's acceptance and replay, the
/// docs workflow's replay, and the version update's acceptance command, which the evaluation
/// fixture stands in for. `DOUBLE_ACCEPTANCE_HOST_CARGO=1` opts out, and a run on an earlier
/// contract, or pinned to a workflow whose commands pass no contract, keeps the host's cargo
/// unless `DOUBLE_ACCEPTANCE_BUILD_IMAGE=1` opts it in. Setting both fails before the check runs.
/// The check keeps `SELinux` labelling unless `DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS=1` asks
/// for the option that turns it off.
pub(crate) fn workflow_runs_acceptance_cargo_in_the_build_image() {
    let tree = Tree::new("adapter-image");
    let suite = script_acceptance(&tree, 0, &fixture("run-acceptance"));
    let inputs = [
        (
            "{input:check-and-repair}",
            tree.write("evaluation", &fixture("check-and-repair")),
        ),
        (
            "{input:prepare-candidate}",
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
    for (file, step, record) in [
        (WORKFLOW, "run-acceptance", "args"),
        (WORKFLOW, "replay-demonstrations", "replay-args"),
        (
            "factory/workflows/service-docs.yaml",
            "replay-demonstrations",
            "replay-args",
        ),
        (VERSION_UPDATE, "exercise-candidate", "args"),
    ] {
        let command = step_command(file, step, &inputs);
        let at = command.iter().position(|arg| arg == "--contract").unwrap();
        let pinned = [&command[..at], &command[at + 2..]].concat();
        let mut earlier = command.clone();
        "10".clone_into(&mut earlier[at + 1]);
        let host = ("DOUBLE_ACCEPTANCE_HOST_CARGO", "1");
        let opt_in = ("DOUBLE_ACCEPTANCE_BUILD_IMAGE", "1");
        let labels = ("DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS", "1");
        for (args, vars, image) in [
            (&command, &[][..], Some(true)),
            (&command, &[labels][..], Some(true)),
            (&command, &[host][..], Some(false)),
            (&command, &[opt_in][..], Some(true)),
            (&pinned, &[][..], Some(false)),
            (&pinned, &[opt_in][..], Some(true)),
            (&earlier, &[][..], Some(false)),
            (&earlier, &[opt_in][..], Some(true)),
            (&earlier, &[host, opt_in][..], None),
            (&command, &[host, opt_in][..], None),
        ] {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let record = suite.with_extension(format!("toml.{record}"));
            let _ = fs::remove_file(&record);
            let ran = tree.prompts_env(&args, vars);
            let Some(image) = image else {
                assert_eq!(
                    ran.code,
                    Some(2),
                    "{file} {step} with {vars:?}: {}",
                    ran.stderr
                );
                assert!(
                    ran.stderr.contains("DOUBLE_ACCEPTANCE_HOST_CARGO=1 and DOUBLE_ACCEPTANCE_BUILD_IMAGE=1 are both set"),
                    "{file} {step} with {vars:?}: {}",
                    ran.stderr
                );
                assert!(
                    !record.exists(),
                    "{file} {step} with {vars:?} ran acceptance"
                );
                continue;
            };
            assert_eq!(
                ran.code,
                Some(0),
                "{file} {step} with {vars:?}: {}",
                ran.stderr
            );
            let recorded: Vec<String> =
                serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
            assert_eq!(
                recorded.iter().any(|arg| arg == "--disable-selinux-labels"),
                vars.contains(&labels),
                "{file} {step} with {vars:?}: {recorded:?}"
            );
            assert_eq!(
                recorded.iter().any(|arg| arg == "--build-image"),
                image,
                "{file} {step} {args:?} with {vars:?} ran acceptance {recorded:?}"
            );
        }
    }
}
