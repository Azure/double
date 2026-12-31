//! The review-triage workflow's step checks, through the shipped `prompts` binary.
use crate::{
    support::{CONTRACT, Checked, Tree, checked, repo},
    walk::build_runner,
};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Stdio},
};

/// The workflow file, relative to the copy's root.
const WORKFLOW: &str = "factory/workflows/review-triage.yaml";

fn tree(test: &str) -> Tree {
    let tree = Tree::new(test);
    fs::copy(repo().join(WORKFLOW), tree.work().join(WORKFLOW)).unwrap();
    fs::create_dir_all(tree.work().join("docs")).unwrap();
    fs::write(tree.work().join("docs/rule.md"), "# Rule\n").unwrap();
    tree
}

fn fixture(file: &str) -> Value {
    let path = repo()
        .join("factory/fixtures/prompts/review-triage")
        .join(file);
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// Checks `output` as `step`'s, with `input` as its input `name`.
fn check(tree: &Tree, step: &str, output: &Value, name: &str, input: &Value) -> Checked {
    let output = tree.write(step, output);
    let input = tree.write(&format!("input-{name}"), input);
    tree.prompts(&[
        "--workflow",
        WORKFLOW,
        "--step",
        step,
        "--output",
        output.to_str().unwrap(),
        "--contract",
        CONTRACT,
        "--input",
        name,
        input.to_str().unwrap(),
    ])
}

/// The runner validates the workflow.
pub(crate) fn review_triage_workflow_is_valid() {
    let tree = tree("review-triage-valid");
    let out = Command::new(build_runner())
        .args(["validate", "--workflow", WORKFLOW])
        .env("PATH", tree.path())
        .env_remove("FACTORY_RUNNER_MINUTE")
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = checked(&out);
    assert_eq!(
        out.stdout, "workflow `review-triage` is valid: 4 steps\n",
        "{}",
        out.stderr
    );
}

/// A sort that drops a pull request, cites nothing, settles on the author's own words, or gives
/// a person no brief is refused.
pub(crate) fn review_triage_refuses_an_unsupported_sort() {
    let tree = tree("review-triage-sort");
    let waiting = fixture("inputs/waiting.json");
    let good = fixture("returned/sort-waiting.json");
    let sort = |output: &Value| check(&tree, "sort-waiting", output, "waiting", &waiting);
    let out = sort(&good);
    assert_eq!(out.code, Some(0), "{}", out.stderr);

    for (change, code) in [
        (json!({ "citation": "docs/absent.md" }), "triage-citation"),
        // The author's own entry.
        (json!({ "citation": "entry-author" }), "triage-citation"),
        (json!({ "outcome": "human" }), "triage-detail"),
        (json!({ "pull_request": 9 }), "triage-missing"),
    ] {
        let mut output = good.clone();
        for (name, value) in change.as_object().unwrap() {
            output["items"][0][name] = value.clone();
        }
        let out = sort(&output);
        assert_eq!(out.code, Some(1), "{change}");
        assert!(out.stderr.contains(code), "{change}: {}", out.stderr);
    }

    // A shared question covers the other waiting pull requests it names, and only a `human`
    // item shares one.
    let mut stack = waiting.clone();
    let mut upper = stack["items"][0].clone();
    upper["number"] = json!(2);
    stack["items"].as_array_mut().unwrap().push(upper);
    let mut shared = good.clone();
    shared["items"][0]["outcome"] = json!("human");
    shared["items"][0]["brief"] = json!({ "what": "w", "options": ["a", "b"],
        "recommendation": "a" });
    for (outcome, also, code) in [
        ("human", json!([2]), None),
        ("human", json!([]), Some("triage-missing")),
        ("human", json!([2, 1]), Some("triage-also-waiting")),
        ("human", json!([2, 9]), Some("triage-also-waiting")),
        ("fix", json!([2]), Some("triage-also-waiting")),
    ] {
        let mut output = shared.clone();
        output["items"][0]["outcome"] = json!(outcome);
        output["items"][0]["also_waiting"] = also.clone();
        let out = check(&tree, "sort-waiting", &output, "waiting", &stack);
        assert_eq!(
            out.code,
            Some(i32::from(code.is_some())),
            "{outcome} {also}: {}",
            out.stderr
        );
        assert!(
            out.stderr.contains(code.unwrap_or_default()),
            "{outcome} {also}: {}",
            out.stderr
        );
    }

    // Entries on another author's pull request, in `context`.
    let entry = |id: &str, author: &str, maintainer: bool| {
        json!({ "id": id, "author": author, "maintainer": maintainer,
            "time": "2030-01-02T00:00:00Z", "body": "Keep it." })
    };
    let mut waiting = waiting.clone();
    let mut other = waiting["items"][0].clone();
    other["number"] = json!(2);
    other["author"] = json!("other");
    other["entries"] = json!([
        entry("entry-maintainer", "keeper", true),
        entry("entry-reader", "reader", false),
        // Written by the author of #1.
        entry("entry-elsewhere", "contributor", true),
    ]);
    waiting["context"] = json!([other]);
    for (change, code) in [
        (json!({ "citation": "entry-maintainer" }), None),
        (
            json!({ "citation": "entry-elsewhere" }),
            Some("triage-citation"),
        ),
        (
            json!({ "citation": "entry-reader" }),
            Some("triage-citation"),
        ),
        (json!({ "head": "2".repeat(40) }), Some("triage-head")),
        (json!({ "outcome": "follow-up" }), Some("triage-detail")),
    ] {
        let mut output = good.clone();
        for (name, value) in change.as_object().unwrap() {
            output["items"][0][name] = value.clone();
        }
        let out = check(&tree, "sort-waiting", &output, "waiting", &waiting);
        assert_eq!(
            out.code,
            Some(i32::from(code.is_some())),
            "{change}: {}",
            out.stderr
        );
        assert!(
            out.stderr.contains(code.unwrap_or_default()),
            "{change}: {}",
            out.stderr
        );
    }
}

/// The second check judges each item that isn't left to a person, and no other.
pub(crate) fn review_triage_needs_a_verdict_for_each_item_that_leaves_the_queue() {
    let tree = tree("review-triage-confirm");
    let sorted = fixture("returned/sort-waiting.json");
    let confirm = |output: &Value| check(&tree, "confirm-settled", output, "sort-waiting", &sorted);
    let out = confirm(&fixture("returned/confirm-settled.json"));
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    let out = confirm(&json!({ "verdicts": [] }));
    assert!(out.stderr.contains("triage-unjudged"), "{}", out.stderr);
    let out = confirm(&json!({ "verdicts": [
        { "id": 1, "agrees": true, "reason": "r" },
        { "id": 7, "agrees": true, "reason": "r" },
    ] }));
    assert!(out.stderr.contains("triage-verdict"), "{}", out.stderr);
}
