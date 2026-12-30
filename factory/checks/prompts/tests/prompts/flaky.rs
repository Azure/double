//! The `draft-flaky-test-issues` step: the workflow's own command and check, with this test binary
//! as a `gh` first on `PATH` that records whether it ran.
use crate::{
    late::retain,
    support::{CONTRACT, Checked, Tree, WORKFLOW},
};
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf, process::ExitCode};
use yaml_rust2::YamlLoader;

const STEP: &str = "draft-flaky-test-issues";
const LATE: &str = "`tests::late` in `crates/a/tests/late.rs`";
const NEXT: &str = "`next` in `crates/b/src/next.rs` or `crates/c/src/next.rs`";

/// Whether this process was started under the name `gh`.
pub(crate) fn started_as_gh() -> bool {
    env::current_exe()
        .unwrap()
        .file_stem()
        .is_some_and(|stem| stem == "gh")
}

/// Leaves `gh.ran` beside this binary.
pub(crate) fn gh() -> ExitCode {
    fs::write(env::current_exe().unwrap().with_file_name("gh.ran"), "").unwrap();
    ExitCode::SUCCESS
}

/// A run whose record holds the attempts of its build, with a stand-in `gh`.
struct Run {
    tree: Tree,
    build: PathBuf,
}

impl Run {
    /// A run whose build attempts reported `attempts`, each a list of report lines.
    fn new(name: &str, attempts: &[&[&str]]) -> Self {
        let tree = Tree::new(name);
        tree.install_tool(&env::current_exe().unwrap(), "gh");
        let mut results: Vec<Value> = attempts
            .iter()
            .map(|reports| json!({ "step": "build-the-fake", "reports": reports }))
            .collect();
        // Another step's report isn't the build's.
        results.push(json!({ "step": "select-scope", "reports": [flaky("`other` in `o.rs`")] }));
        let record = json!({ "results": results }).to_string();
        retain(&tree, "runs/r1/record/1.json", &record, 1);
        retain(&tree, "runs/r1/steps/build-the-fake/1", "{}", 1);
        let build = tree.root.join("state/runs/r1/steps/build-the-fake/1");
        Self { tree, build }
    }

    /// Runs the step's command.
    fn command(&self) -> Checked {
        let build = self.build.display().to_string();
        let args = step_list("command", "{input:build-the-fake}", &build);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.tree.prompts(&args)
    }

    /// Runs the step's command and then its check on the output, which must both pass. Returns
    /// the drafts.
    fn step(&self) -> Value {
        let ran = self.command();
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        let output: Value = serde_json::from_str(&ran.stdout).unwrap();
        let file = self.tree.write("flaky-tests", &output);
        let args = step_list("validation", "{output}", &file.display().to_string());
        assert_eq!(args.last().map(String::as_str), Some(CONTRACT));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.tree.prompts(&args).passes(STEP);
        output["issues"].clone()
    }

    /// Whether anything ran the stand-in `gh`.
    fn ran_gh(&self) -> bool {
        self.tree.tool_dir().unwrap().join("gh.ran").exists()
    }
}

/// The arguments after the program in the workflow step's `key` list, with `file` for
/// `placeholder`.
fn step_list(key: &str, placeholder: &str, file: &str) -> Vec<String> {
    let text = fs::read_to_string(crate::support::repo().join(WORKFLOW)).unwrap();
    let docs = YamlLoader::load_from_str(&text).unwrap();
    let steps = docs[0]["steps"].as_vec().unwrap();
    let step = steps
        .iter()
        .find(|step| step["id"].as_str() == Some(STEP))
        .expect("the service-build workflow has a draft-flaky-test-issues step");
    let list = step[key].as_vec().unwrap().iter().skip(1);
    list.map(|arg| arg.as_str().unwrap().replace(placeholder, file))
        .collect()
}

/// The report line of a package check that found `tests` flaky.
fn flaky(tests: &str) -> String {
    format!(
        "`cargo test --workspace --locked` failed with exit status: 101 and passed when run again. Flaky tests: {tests}."
    )
}

/// Each test gets one draft, however many attempts reported it, and the step runs no `gh`. The
/// title and body come from the template, and only the test's name and file come from the run, so
/// a draft holds no account name, home path, or machine name. The body says that the failure isn't
/// the person's fault. A report that names anything else gets no draft.
pub(crate) fn drafts_an_issue_for_each_flaky_test_and_files_none() {
    let (late, both) = (flaky(LATE), flaky(&format!("{NEXT}, {LATE}")));
    let shell = flaky("`$(id)` in `crates/a/tests/late.rs`");
    let home = flaky("`tests::late` in `/home/someone/crates/a/tests/late.rs`");
    let first: &[&str] = &[&late, &shell, &home, "Something else."];
    let run = Run::new("flaky-drafts", &[first, &[&both]]);
    let drafts = [NEXT, LATE].map(|test| {
        json!({
            "title": format!("Flaky test: {test}"),
            "body": format!(
                "{test} failed in the package check of a factory run and passed when the same command ran again. The run hadn't added or changed the test when it failed, so the failure isn't the fault of the person who ran the factory.\n\nFind why it fails sometimes and fix the cause.\n\nThe factory drafted this issue, and a person chose to file it."
            ),
        })
    });
    assert_eq!(run.step(), json!(drafts));
    assert!(!run.ran_gh());
}

/// A build whose checks reported no flaky test gets no draft.
pub(crate) fn drafts_nothing_without_a_flaky_test() {
    let failed = "The first run also failed `tests::late` in `crates/a/tests/late.rs`.";
    let run = Run::new("flaky-none", &[&[], &[failed]]);
    assert_eq!(run.step(), json!([]));
    assert!(!run.ran_gh());
}

/// A build whose checks reported no flaky test leaves no draft. When `runner revalidate` then adds a
/// report to that build's result, the command that the operator's instructions give drafts it from
/// the newest record, although the step doesn't run again.
pub(crate) fn drafts_a_flaky_test_that_a_revalidation_reported() {
    let run = Run::new("flaky-revalidated", &[&[]]);
    assert_eq!(run.step(), json!([]));
    let record = json!({
        "results": [{ "step": "build-the-fake", "reports": [flaky(LATE)] }]
    });
    retain(&run.tree, "runs/r1/record/2.json", &record.to_string(), 2);

    let docs = fs::read_to_string(crate::support::repo().join("docs/factory/one-shot.md")).unwrap();
    let (_, steps) = docs
        .split_once("\n## Ask before you file an issue for a flaky test\n")
        .expect("one-shot.md says how to ask about the drafts");
    let command = steps
        .split('`')
        .find_map(|code| code.strip_prefix("prompts --draft-flaky-test-issues "))
        .expect("the steps make the drafts again from the run's current record");
    let build = run.build.display().to_string();
    let mut args = vec!["--draft-flaky-test-issues"];
    args.extend(
        command
            .split(' ')
            .map(|arg| if arg == "FILE" { build.as_str() } else { arg }),
    );
    let ran = run.tree.prompts(&args);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let output: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(output["issues"].as_array().unwrap().len(), 1, "{output}");
    assert_eq!(output["issues"][0]["title"], format!("Flaky test: {LATE}"));
    assert!(!run.ran_gh());
}

/// A workflow that calls the service build, such as a version check, records the build under its
/// call step's name. Its flaky test gets a draft too. A step whose name only ends the same doesn't.
pub(crate) fn drafts_a_flaky_test_of_a_called_build() {
    let mut run = Run::new("flaky-called", &[]);
    let record = json!({
        "results": [
            { "step": "resolve-difference/build-the-fake", "reports": [flaky(LATE)] },
            { "step": "resolve-difference/re-build-the-fake", "reports": [flaky(NEXT)] },
        ]
    });
    let build = "runs/r1/steps/resolve-difference/build-the-fake/1";
    retain(&run.tree, "runs/r1/record/2.json", &record.to_string(), 2);
    retain(&run.tree, build, "{}", 2);
    run.build = run.tree.root.join("state").join(build);
    let drafts = run.step();
    assert_eq!(drafts.as_array().unwrap().len(), 1, "{drafts}");
    assert_eq!(drafts[0]["title"], format!("Flaky test: {LATE}"));
    assert!(!run.ran_gh());
}

/// Without the record of the run, the step can't tell what the checks reported, so its command
/// fails instead of saying that nothing was flaky.
pub(crate) fn needs_the_run_s_record() {
    let mut run = Run::new("flaky-no-record", &[]);
    run.build = run.tree.write("build", &json!({}));
    let ran = run.command();
    assert_eq!(ran.code, Some(2), "{}", ran.stderr);
    assert!(ran.stdout.is_empty(), "{}", ran.stdout);
    assert!(ran.stderr.contains("no run record holds"), "{}", ran.stderr);
}
