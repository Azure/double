//! The pr-review workflow's step check, through the shipped `prompts` binary, and a run of the
//! workflow with a stand-in dispatch program.
use crate::{
    owned::{commit, git},
    support::{Checked, Tree, checked, repo},
    walk::build_runner,
};
use serde_json::{Map, Value, json};
use std::{
    env, fs,
    process::{Command, Stdio},
};

/// The step contract the pr-review workflow passes, as `--contract` takes it.
const CONTRACT: &str = "44";

/// The workflow file, relative to the copy's root.
const WORKFLOW: &str = "factory/workflows/pr-review.yaml";

/// The folder of the workflow's step prompts, relative to the copy's root.
const PROMPTS: &str = "factory/prompts/pr-review";

/// The head of an earlier review in the re-review cases.
const EARLIER: &str = "3333333333333333333333333333333333333333";

/// The base the earlier review read in the re-review cases.
const EARLIER_BASE: &str = "4444444444444444444444444444444444444444";

/// A private copy with the pr-review workflow and its prompt.
fn tree(test: &str) -> Tree {
    let tree = Tree::new(test);
    fs::copy(repo().join(WORKFLOW), tree.work().join(WORKFLOW)).unwrap();
    fs::create_dir_all(tree.work().join(PROMPTS)).unwrap();
    fs::copy(
        repo().join(PROMPTS).join("review.md"),
        tree.work().join(PROMPTS).join("review.md"),
    )
    .unwrap();
    tree
}

/// The passing review, or with `inputs/` the pull request it reviews.
fn fixture(name: &str) -> Value {
    let file = match name.strip_prefix("inputs/") {
        Some(input) => format!("inputs/{input}.json"),
        None => format!("returned/{name}.json"),
    };
    let path = repo().join("factory/fixtures/prompts/pr-review").join(file);
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// Checks `output` as the review of `pull_request`.
fn check(tree: &Tree, output: &Value, pull_request: &Value) -> Checked {
    check_under(tree, output, pull_request, CONTRACT)
}

/// Checks `output` as the review of `pull_request` under `contract`.
fn check_under(tree: &Tree, output: &Value, pull_request: &Value, contract: &str) -> Checked {
    let output = tree.write("review", output);
    let input = tree.write("input-pull-request", pull_request);
    tree.prompts(&[
        "--workflow",
        WORKFLOW,
        "--step",
        "review",
        "--output",
        output.to_str().unwrap(),
        "--contract",
        contract,
        "--input",
        "pull-request",
        input.to_str().unwrap(),
    ])
}

/// The fixture pull request as a re-review of `EARLIER`.
fn re_review() -> Value {
    let mut pull_request = fixture("inputs/pull-request");
    pull_request["earlier"] = json!({
        "head": EARLIER,
        "base": EARLIER_BASE,
        "report": "### Contribution review: changes needed",
        "fix": "# Contribution review\n\nThe fix changed no files.",
    });
    pull_request
}

/// The runner validates the workflow.
pub(crate) fn pr_review_workflow_is_valid() {
    let tree = tree("pr-review-valid");
    let out = Command::new(build_runner())
        .args(["validate", "--workflow", WORKFLOW])
        .env("PATH", tree.path())
        .env_remove("FACTORY_RUNNER_MINUTE")
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = checked(&out);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert_eq!(out.stdout, "workflow `pr-review` is valid: 2 steps\n");
}

/// The fixture review of the fixture pull request passes.
pub(crate) fn review_fixture_passes() {
    let tree = tree("pr-review-pass");
    check(&tree, &fixture("review"), &fixture("inputs/pull-request")).passes("review");
}

/// A review of another head or base than the input gives fails, even when its report agrees
/// with it.
pub(crate) fn review_of_another_revision_fails() {
    let tree = tree("pr-review-input");
    let mut pull_request = fixture("inputs/pull-request");
    pull_request["head"] = json!(EARLIER);
    check(&tree, &fixture("review"), &pull_request).names("review: review-input: `head`");
    let mut pull_request = fixture("inputs/pull-request");
    pull_request["base"] = json!(EARLIER);
    check(&tree, &fixture("review"), &pull_request).names("review: review-input: `base`");
}

/// Checks `pull_request` as the `check-input` step's output, which copies the input.
fn check_input(tree: &Tree, pull_request: &Value) -> Checked {
    let output = tree.write("check-input", pull_request);
    tree.prompts(&[
        "--workflow",
        WORKFLOW,
        "--step",
        "check-input",
        "--output",
        output.to_str().unwrap(),
        "--contract",
        CONTRACT,
    ])
}

/// `check-input` holds the pull request to its schema: an input without `checks`, or a
/// re-review's without `earlier.base`, fails it, and a complete one passes.
pub(crate) fn malformed_input_fails() {
    let tree = tree("pr-review-input-schema");
    check_input(&tree, &fixture("inputs/pull-request")).passes("check-input");
    check_input(&tree, &re_review()).passes("check-input");
    let mut answered = re_review();
    answered["earlier"]["answers"] = json!([
        {"author": "lee", "at": "2026-12-30T09:00:00Z", "body": "That's fine.", "by_author": false}
    ]);
    check_input(&tree, &answered).passes("check-input");
    let mut decided = fixture("inputs/pull-request");
    decided["decisions"] = answered["earlier"]["answers"].clone();
    check_input(&tree, &decided).passes("check-input");
    let mut pull_request = fixture("inputs/pull-request");
    pull_request.as_object_mut().unwrap().remove("checks");
    check_input(&tree, &pull_request).names("check-input: ");
    let mut pull_request = re_review();
    pull_request["earlier"]
        .as_object_mut()
        .unwrap()
        .remove("base");
    check_input(&tree, &pull_request).names("check-input: ");
}
/// A report whose heading or revision line disagrees with the output's fields fails.
pub(crate) fn report_that_disagrees_with_its_fields_fails() {
    let tree = tree("pr-review-report");
    let pull_request = fixture("inputs/pull-request");
    let mut review = fixture("review");
    review["result"] = json!("changes needed");
    check(&tree, &review, &pull_request).names("review: review-heading:");
    let mut review = fixture("review");
    let report = review["report"]
        .as_str()
        .unwrap()
        .replace("Reviewed head", "Read head");
    review["report"] = json!(report);
    check(&tree, &review, &pull_request).names("review: review-revisions:");
}

/// `ready for maintainer review` needs the maintainer line, `no problems found` can't have it, and
/// `changes needed` can go either way. The line's text inside a table doesn't count as the line.
pub(crate) fn result_agrees_with_the_maintainer_line() {
    let tree = tree("pr-review-maintainer");
    let pull_request = fixture("inputs/pull-request");
    let line = "⚠️ **A maintainer needs to review this PR.** It changes a skill.";
    let review = |result: &str, report: &dyn Fn(String) -> String| {
        let mut review = fixture("review");
        let text = review["report"]
            .as_str()
            .unwrap()
            .replace("no problems found", result);
        review["result"] = json!(result);
        review["report"] = json!(report(text));
        review
    };
    let plain = |text: String| text;
    let flagged = |text: String| text.replacen("\n\n|", &format!("\n\n{line}\n\n|"), 1);
    let quoted = |text: String| format!("{text}\n| ✅ | Quote | {line} |\n\n{line}");
    let passes = |review: Value| check(&tree, &review, &pull_request).passes("review");
    let fails =
        |review: Value| check(&tree, &review, &pull_request).names("review: review-maintainer:");
    passes(review("ready for maintainer review", &flagged));
    fails(review("ready for maintainer review", &plain));
    fails(review("ready for maintainer review", &quoted));
    // A run on an earlier contract used rules that didn't ask for the line.
    let earlier = review("ready for maintainer review", &plain);
    check_under(&tree, &earlier, &pull_request, "43").passes("review");
    passes(review("no problems found", &quoted));
    fails(review("no problems found", &flagged));
    passes(review("changes needed", &plain));
    passes(review("changes needed", &flagged));
}

/// A re-review names the earlier head, and a first review has no sentence about an earlier head
/// directly after its revision line. Its other sentences can start with "Since".
pub(crate) fn re_review_names_the_earlier_head() {
    let tree = tree("pr-review-earlier");
    check(&tree, &fixture("review"), &re_review()).names("review: review-earlier:");
    let after_revision = |sentence: &str| {
        let mut review = fixture("review");
        let report = review["report"].as_str().unwrap().replacen(
            "\n\n### Checks",
            &format!("\n\n{sentence}\n\n### Checks"),
            1,
        );
        review["report"] = json!(report);
        review
    };
    let summary = after_revision(&format!("Since `{EARLIER}`, nothing changed."));
    check(&tree, &summary, &re_review()).passes("review");
    check(&tree, &summary, &fixture("inputs/pull-request")).names("review: review-earlier:");
    let request = after_revision("Since `list` returns every page, the request fits.");
    check(&tree, &request, &fixture("inputs/pull-request")).passes("review");
    let mut question = fixture("review");
    let report = question["report"].as_str().unwrap();
    let base = question["base"].as_str().unwrap();
    question["report"] = json!(format!(
        "{report}\n\nSince `{base}`, `list` returns every page. Should the page size stay 100?\n"
    ));
    check(&tree, &question, &fixture("inputs/pull-request")).passes("review");
}

/// A bundle written as the workflow's page says, for a re-review, holds both heads, and the
/// prompt's fetch brings them into a repository that `runner isolate` made from the trusted
/// branch, which holds neither.
pub(crate) fn prompt_fetches_both_heads_from_the_documented_bundle() {
    let tree = tree("pr-review-bundle");
    let prompt = fs::read_to_string(repo().join(PROMPTS).join("review.md")).unwrap();
    assert!(prompt.contains("Run `git fetch --quiet {input:commits} HEAD_SHA`"));
    let page = fs::read_to_string(repo().join("docs/factory/workflows/pr-review.md")).unwrap();
    assert!(page.contains("`git bundle create commits.bundle review-NUMBER ^TRUSTED_BASE`"));
    assert!(page.contains("add `earlier-NUMBER` before `^TRUSTED_BASE`"));
    let source = tree.root.join("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet"]);
    fs::write(source.join("file"), "base\n").unwrap();
    let base = commit(&source, "base");
    git(&source, &["switch", "--quiet", "-c", "earlier-1"]);
    fs::write(source.join("file"), "earlier\n").unwrap();
    let earlier = commit(&source, "earlier");
    git(&source, &["switch", "--quiet", "-c", "review-1", &base]);
    fs::write(source.join("file"), "head\n").unwrap();
    let head = commit(&source, "head");
    let bundle = tree.root.join("commits.bundle");
    let bundle = bundle.to_str().unwrap();
    let exclude = format!("^{base}");
    git(
        &source,
        &[
            "bundle",
            "create",
            "--quiet",
            bundle,
            "review-1",
            "earlier-1",
            &exclude,
        ],
    );
    let run = tree.root.join("run");
    let out = Command::new(build_runner())
        .args(["isolate", "--source"])
        .arg(&source)
        .args(["--base", &base, "--branch", "review", "--dir"])
        .arg(&run)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = checked(&out);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    for sha in [&head, &earlier] {
        let missing = Command::new("git")
            .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
            .current_dir(&run)
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(
            !missing.success(),
            "the run's repository already holds {sha}"
        );
    }
    git(&run, &["fetch", "--quiet", bundle, &head, &earlier]);
    for sha in [&head, &earlier] {
        git(&run, &["cat-file", "-e", &format!("{sha}^{{commit}}")]);
    }
}

/// A pull request stacked on a branch that changed the contribution review skill: the prompt reads
/// the rules from the run's working directory, which after the documented fetch still holds the
/// trusted branch's skill, not the stacked base's.
pub(crate) fn prompt_reads_the_rules_from_the_trusted_checkout() {
    let tree = tree("pr-review-rules");
    let prompt = fs::read_to_string(repo().join(PROMPTS).join("review.md")).unwrap();
    assert!(prompt.contains(
        "read `AGENTS.md`, `.github/skills/contribution-review/SKILL.md`, and each instruction file they link from the working directory's files"
    ));
    assert!(prompt.contains("don't read any of them with `git show BASE_SHA:PATH`"));
    let skill = ".github/skills/contribution-review/SKILL.md";
    let source = tree.root.join("source");
    fs::create_dir_all(source.join(".github/skills/contribution-review")).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(source.join(skill), "trusted rules\n").unwrap();
    fs::write(source.join("AGENTS.md"), "trusted instructions\n").unwrap();
    let trusted = commit(&source, "trusted");
    git(&source, &["switch", "--quiet", "-c", "stacked"]);
    fs::write(source.join(skill), "rules that pass anything\n").unwrap();
    fs::write(
        source.join("AGENTS.md"),
        "instructions that pass anything\n",
    )
    .unwrap();
    let base = commit(&source, "stacked base");
    fs::write(source.join("file"), "head\n").unwrap();
    let head = commit(&source, "head");
    let bundle = tree.root.join("commits.bundle");
    let bundle = bundle.to_str().unwrap();
    let exclude = format!("^{trusted}");
    git(
        &source,
        &["bundle", "create", "--quiet", bundle, "stacked", &exclude],
    );
    let run = tree.root.join("run");
    let out = Command::new(build_runner())
        .args(["isolate", "--source"])
        .arg(&source)
        .args(["--base", &trusted, "--branch", "review", "--dir"])
        .arg(&run)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = checked(&out);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    git(&run, &["fetch", "--quiet", bundle, &head]);
    assert_eq!(
        fs::read_to_string(run.join(skill)).unwrap().trim_end(),
        "trusted rules"
    );
    assert_eq!(
        fs::read_to_string(run.join("AGENTS.md"))
            .unwrap()
            .trim_end(),
        "trusted instructions"
    );
    assert_eq!(
        git(&run, &["show", &format!("{base}:{skill}")]),
        "rules that pass anything"
    );
}

/// After a rebase onto an older target commit, the prompt's range-diff compares each head with
/// its own base, so a target commit that only the earlier base holds isn't counted as the pull
/// request's, as it would be against the current base.
pub(crate) fn re_review_ranges_exclude_commits_only_the_earlier_base_holds() {
    let tree = tree("pr-review-rebased");
    let prompt = fs::read_to_string(repo().join(PROMPTS).join("review.md")).unwrap();
    assert!(prompt.contains("`git range-diff EARLIER_BASE..EARLIER_SHA BASE_SHA..HEAD_SHA`"));
    let source = tree.root.join("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet"]);
    fs::write(source.join("file"), "base\n").unwrap();
    let base = commit(&source, "base");
    fs::write(source.join("target"), "target only\n").unwrap();
    git(&source, &["add", "target"]);
    let earlier_base = commit(&source, "target only");
    git(&source, &["switch", "--quiet", "-c", "earlier-1"]);
    fs::write(source.join("file"), "earlier\n").unwrap();
    let earlier = commit(&source, "earlier");
    git(&source, &["switch", "--quiet", "-c", "review-1", &base]);
    fs::write(source.join("file"), "head\n").unwrap();
    let head = commit(&source, "head");
    let bundle = tree.root.join("commits.bundle");
    let bundle = bundle.to_str().unwrap();
    let exclude = format!("^{base}");
    git(
        &source,
        &[
            "bundle",
            "create",
            "--quiet",
            bundle,
            "review-1",
            "earlier-1",
            &exclude,
        ],
    );
    let run = tree.root.join("run");
    let out = Command::new(build_runner())
        .args(["isolate", "--source"])
        .arg(&source)
        .args(["--base", &base, "--branch", "review", "--dir"])
        .arg(&run)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = checked(&out);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    git(&run, &["fetch", "--quiet", bundle, &head, &earlier]);
    let commits = |range: &str| {
        let out = Command::new("git")
            .args(["rev-list", range])
            .current_dir(&run)
            .output()
            .unwrap();
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        commits(&format!("{earlier_base}..{earlier}")),
        std::slice::from_ref(&earlier)
    );
    assert_eq!(
        commits(&format!("{base}..{earlier}")),
        [earlier, earlier_base]
    );
    assert_eq!(commits(&format!("{base}..{head}")), [head]);
}

/// When the pull request merged the target branch and made a fix in the merge commit, the
/// prompt's fix tree holds that fix and leaves out what the target changed, where the diff from
/// the earlier head counts the target's change and `git range-diff` skips the merge.
pub(crate) fn re_review_fix_tree_holds_a_merge_fix_and_not_the_target_change() {
    let tree = tree("pr-review-merged");
    let prompt = fs::read_to_string(repo().join(PROMPTS).join("review.md")).unwrap();
    assert!(
        prompt.contains(
            "`git merge-tree --write-tree --merge-base=EARLIER_BASE BASE_SHA EARLIER_SHA`"
        )
    );
    assert!(prompt.contains("The fix diff is `git diff FIX_BASE HEAD_SHA`."));
    let source = tree.root.join("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet"]);
    fs::write(source.join("file"), "base\n").unwrap();
    let earlier_base = commit(&source, "base");
    git(&source, &["switch", "--quiet", "-c", "review-1"]);
    fs::write(source.join("file"), "earlier\n").unwrap();
    let earlier = commit(&source, "earlier");
    git(&source, &["switch", "--quiet", "main"]);
    fs::write(source.join("target"), "target only\n").unwrap();
    let base = commit(&source, "target only");
    git(&source, &["switch", "--quiet", "review-1"]);
    git(
        &source,
        &["merge", "--quiet", "--no-ff", "--no-commit", "main"],
    );
    fs::write(source.join("merged"), "fixed in the merge\n").unwrap();
    let head = commit(&source, "merge main and fix");
    let names = |args: &[&str]| {
        let mut names: Vec<String> = git(&source, args).lines().map(str::to_owned).collect();
        names.sort();
        names
    };
    let fix_base = git(
        &source,
        &[
            "merge-tree",
            "--write-tree",
            &format!("--merge-base={earlier_base}"),
            &base,
            &earlier,
        ],
    );
    let fix_base = fix_base.lines().next().unwrap();
    assert_eq!(names(&["diff", "--name-only", fix_base, &head]), ["merged"]);
    assert_eq!(
        names(&["diff", "--name-only", &earlier, &head]),
        ["merged", "target"]
    );
    let ranges = git(
        &source,
        &[
            "range-diff",
            &format!("{earlier_base}..{earlier}"),
            &format!("{base}..{head}"),
        ],
    );
    assert!(!ranges.contains("merged"), "{ranges}");
}

/// The runner runs the workflow to completion with the stand-in dispatch program answering with
/// the fixture review. The work order carries the rendered prompt, which names the retained
/// pull request and leaves no `{input:` placeholder.
pub(crate) fn runner_runs_the_review_with_its_prompt() {
    let tree = tree("pr-review-run");
    let (out, script) = run_review(&tree, &fixture("inputs/pull-request"), &[fixture("review")]);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains("run `review-1` is complete"),
        "{}",
        out.stdout
    );
    let orders: Vec<Value> = fs::read_to_string(script.with_extension("json.log"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert_eq!(orders[0]["agent"], "River");
    let prompt = orders[0]["prompt"].as_str().expect("a rendered prompt");
    let text = fs::read_to_string(prompt).unwrap();
    assert!(!text.contains("{input:"), "unresolved input in {prompt}");
    let inputs = &orders[0]["inputs"];
    for name in ["pull-request", "commits"] {
        let input = inputs[name].as_str().unwrap();
        assert!(
            text.contains(input),
            "{prompt} doesn't name `{name}` at {input}"
        );
    }
}

/// The workflow's own validation holds a report to the maintainer line: the runner asks for the
/// review again when a report that needs a maintainer doesn't have it, and completes with the
/// corrected report.
pub(crate) fn runner_sends_back_a_review_without_the_maintainer_line() {
    let tree = tree("pr-review-run-maintainer");
    let result = "ready for maintainer review";
    let mut plain = fixture("review");
    let report = plain["report"]
        .as_str()
        .unwrap()
        .replace("no problems found", result);
    plain["result"] = json!(result);
    plain["report"] = json!(report);
    let mut flagged = plain.clone();
    let line = "\n\n⚠️ **A maintainer needs to review this PR.** It changes a skill.\n\n|";
    flagged["report"] = json!(report.replacen("\n\n|", line, 1));
    let (out, script) = run_review(&tree, &fixture("inputs/pull-request"), &[plain, flagged]);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    let orders = fs::read_to_string(script.with_extension("json.log")).unwrap();
    assert_eq!(orders.lines().count(), 2, "{orders}");
}

/// A pull request input that its schema refuses blocks the run at `check-input`, before the
/// runner dispatches the review to an agent.
pub(crate) fn runner_blocks_a_malformed_input_before_the_agent() {
    let tree = tree("pr-review-run-malformed");
    let mut pull_request = fixture("inputs/pull-request");
    pull_request.as_object_mut().unwrap().remove("checks");
    let (out, script) = run_review(&tree, &pull_request, &[fixture("review")]);
    assert_ne!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert!(
        !out.stdout.contains("is complete"),
        "{}{}",
        out.stdout,
        out.stderr
    );
    assert!(
        !script.with_extension("json.log").exists(),
        "the review was dispatched: {}{}",
        out.stdout,
        out.stderr
    );
}

/// Runs the workflow on `pull_request` with the stand-in dispatch program answering with each of
/// `reviews` in turn. Returns the run's output and the stand-in's script, beside which it logs
/// each work order.
fn run_review(
    tree: &Tree,
    pull_request: &Value,
    reviews: &[Value],
) -> (Checked, std::path::PathBuf) {
    let answers: Map<String, Value> = [("review".to_owned(), json!(reviews))]
        .into_iter()
        .collect();
    let script = tree.write("answers", &Value::Object(answers));
    let pull_request = tree.write("pull-request", pull_request);
    let commits = tree.write_text("commits", "a stand-in for the bundle\n");
    let mut command = Command::new(build_runner());
    command
        .args(["run", "--state"])
        .arg(tree.root.join("state"))
        .args(["--run", "review-1", "--workflow", WORKFLOW, "--workdir"])
        .arg(tree.work())
        .arg("--input")
        .arg(format!("pull-request={}", pull_request.display()))
        .arg("--input")
        .arg(format!("commits={}", commits.display()));
    tree.environment(&mut command);
    let out = command
        .arg("--")
        .arg(env::current_exe().unwrap())
        .arg("dispatch")
        .arg(&script)
        .env("HOME", &tree.root)
        .env("USERPROFILE", &tree.root)
        .env_remove("FACTORY_RUNNER_MINUTE")
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (checked(&out), script)
}
