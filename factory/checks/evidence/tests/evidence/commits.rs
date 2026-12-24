//! Each action's commit must be one the pull request adds, one another layer of its stack adds,
//! one the other pull request of the run adds, or one that a later action replaced with such a
//! commit.

use crate::support::{Case, fails_with, problems};
use serde_json::{Value, json};
use std::fmt::Write as _;

/// An action whose commit the base already contains isn't part of the pull request.
#[test]
fn an_action_commit_in_the_base_fails() {
    let case = Case::new("in-base");
    let mut record = case.record();
    record["actions"][1]["commit"] = json!(case.base);
    case.save(11, &record);
    let body = case.body().replace(&case.docs, &case.base);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "commit",
        "action 2",
        &[&case.base, "base `base` already contains it"],
    );
}

/// An action whose commit the head doesn't contain isn't part of the pull request.
#[test]
fn an_action_commit_outside_the_head_fails() {
    let case = Case::new("outside");
    let side = case.elsewhere();
    let mut record = case.record();
    record["actions"][1]["commit"] = json!(side);
    case.save(11, &record);
    let body = case.body().replace(&case.docs, &side);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "commit",
        "action 2",
        &[&side, "head `HEAD` doesn't contain it"],
    );
}

/// An action whose commit this repository doesn't have fails.
#[test]
fn an_action_commit_missing_from_the_repository_fails() {
    let case = Case::new("unknown");
    let unknown = "0123456789abcdef0123456789abcdef01234567";
    let mut record = case.record();
    record["actions"][0]["commit"] = json!(unknown);
    case.save(11, &record);
    let body = case.body().replace(&case.fix, unknown);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "commit",
        "action 1",
        &[unknown, "isn't a commit in this repository"],
    );
}

const STACK: [&str; 4] = ["--stack-head", "HEAD", "--trunk", "base"];

/// In a stack of two layers, each layer's check passes an action whose commit is in the other
/// layer, and the report says so. Without the stack it fails.
#[test]
fn an_action_commit_in_another_layer_passes_with_the_stack() {
    let case = Case::new("layers");
    let body = case.body();
    let layers = [
        (
            case.fix.as_str(),
            case.docs.as_str(),
            "action 1",
            &case.fix,
            "already contains it",
        ),
        (
            "base",
            case.fix.as_str(),
            "action 2",
            &case.docs,
            "doesn't contain it",
        ),
    ];
    for (base, head, subject, commit, why) in layers {
        fails_with(&case.check(&body, base, head), "commit", subject, &[why]);
        let (code, report) = case.check_with(&body, base, head, &STACK);
        assert_eq!(code, Some(0), "{report:#}");
        assert_eq!(report["stack_head"], json!(case.docs), "{report:#}");
        assert_eq!(report["trunk"], json!(case.base), "{report:#}");
        let [other] = report["other_layers"].as_array().unwrap().as_slice() else {
            panic!("expected one other layer: {report:#}");
        };
        assert_eq!(other["subject"], subject, "{report:#}");
        let message = other["message"].as_str().unwrap();
        for part in [commit.as_str(), "another layer", why] {
            assert!(message.contains(part), "`{part}` isn't in: {message}");
        }
    }
    let (_, report) = case.check(&body, "base", "HEAD");
    for field in ["trunk", "stack_head", "other_layers"] {
        assert_eq!(report.get(field), None, "{report:#}");
    }
}

/// A commit the trunk already contains, or one that isn't in the stack, fails with the stack too.
#[test]
fn an_action_commit_outside_the_stack_fails() {
    let case = Case::new("outside-stack");
    let side = case.elsewhere();
    for commit in [&case.base, &side] {
        let mut record = case.record();
        record["actions"][1]["commit"] = json!(commit);
        case.save(11, &record);
        let body = case.body().replace(&case.docs, commit);
        fails_with(
            &case.check_with(&body, "base", "HEAD", &STACK),
            "commit",
            "action 2",
            &[commit, "isn't in the rest of the stack either"],
        );
    }
}

/// The stack options go together, and the stack head must contain the head.
#[test]
fn a_stack_needs_a_trunk_and_a_head_that_contains_the_head() {
    let case = Case::new("stack-options");
    for option in [["--stack-head", "HEAD"], ["--trunk", "base"]] {
        let (code, report) = case.check_with(&case.body(), "base", "HEAD", &option);
        assert_eq!(code, Some(2), "{report:#}");
    }
    let (code, report) = case.check_with(
        &case.body(),
        "base",
        "HEAD",
        &["--stack-head", &case.fix, "--trunk", "base"],
    );
    assert_eq!(code, Some(1), "{report:#}");
    let error = report["error"].as_str().unwrap();
    assert!(error.contains("doesn't contain head"), "{error}");
    let (code, report) = case.check_with(
        &case.body(),
        "base",
        "HEAD",
        &["--stack-head", "HEAD", "--trunk", "HEAD"],
    );
    assert_eq!(code, Some(1), "{report:#}");
    let error = report["error"].as_str().unwrap();
    assert!(error.contains("already contains head"), "{error}");
}

/// A run delivered in two pull requests that aren't one stack: an action whose commit is only in
/// the other pull request passes with `--other-head`, alone or beside a stack, and the report says
/// so. Without the option it fails.
#[test]
fn an_action_commit_in_the_other_pull_request_passes_with_its_head() {
    let case = Case::new("other-pull-request");
    let side = case.elsewhere();
    let mut record = case.record();
    record["actions"][1]["commit"] = json!(side);
    case.save(11, &record);
    let body = case.body().replace(&case.docs, &side);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "commit",
        "action 2",
        &[&side, "head `HEAD` doesn't contain it"],
    );
    for options in [
        &["--other-head", "side"][..],
        &[
            "--stack-head",
            "HEAD",
            "--trunk",
            "base",
            "--other-head",
            "side",
        ][..],
    ] {
        let (code, report) = case.check_with(&body, "base", "HEAD", options);
        assert_eq!(code, Some(0), "{report:#}");
        assert_eq!(report["other_head"], json!(side), "{report:#}");
        let [other] = report["other_pull_request"].as_array().unwrap().as_slice() else {
            panic!("expected one action in the other pull request: {report:#}");
        };
        assert_eq!(other["subject"], "action 2", "{report:#}");
        let message = other["message"].as_str().unwrap();
        assert!(message.contains("the other pull request"), "{message}");
    }
}

/// A commit neither this pull request nor the other one adds still fails, and a head that this
/// pull request already contains isn't another pull request.
#[test]
fn an_action_commit_outside_both_pull_requests_fails() {
    let case = Case::new("outside-other");
    let side = case.elsewhere();
    let mut record = case.record();
    record["actions"][1]["commit"] = json!(case.base);
    case.save(11, &record);
    let body = case.body().replace(&case.docs, &case.base);
    fails_with(
        &case.check_with(&body, "base", "HEAD", &["--other-head", &side]),
        "commit",
        "action 2",
        &[&case.base, "isn't in the other pull request either"],
    );
    for (head, options) in [
        ("HEAD", &["--other-head", case.fix.as_str()][..]),
        (
            case.fix.as_str(),
            &[
                "--stack-head",
                "HEAD",
                "--trunk",
                "base",
                "--other-head",
                "HEAD",
            ][..],
        ),
    ] {
        let (code, report) = case.check_with(&case.body(), "base", head, options);
        assert_eq!(code, Some(1), "{report:#}");
        let error = report["error"].as_str().unwrap();
        assert!(error.contains("isn't another pull request"), "{error}");
    }
}

/// How the other pull request lands on the trunk.
#[derive(Clone, Copy, Debug)]
enum Landing {
    /// Its commits themselves, as a fast-forward or a merge commit lands them.
    Commits,
    /// A copy of each commit, as a rebase merge lands them.
    Rebased,
    /// One commit with all of its changes.
    Squashed,
}

/// A run split across two pull requests, after the other one landed: `side` adds two commits on
/// `base`, the last of which is action 2's, and lands on `trunk` as `landing` says, after an
/// unrelated commit. This pull request, `pr`, is the case's two commits rebased onto `trunk`.
/// Returns the case, with its commits and record updated, the description, and action 2's commit.
fn landed(name: &str, landing: Landing) -> (Case, String, String) {
    let mut case = Case::new(name);
    case.git(&["switch", "--quiet", "--create", "side", "base"]);
    case.commit("notes.md", "Elsewhere.\n", "Add a note elsewhere");
    let side = case.commit("notes.md", "Elsewhere, twice.\n", "Extend the note");
    case.git(&["switch", "--quiet", "--create", "trunk", "base"]);
    case.commit("LICENSE", "MIT\n", "Add a license");
    match landing {
        Landing::Commits => case.git(&["merge", "--quiet", "--no-edit", "side"]),
        Landing::Rebased => case.git(&["cherry-pick", "base..side"]),
        Landing::Squashed => {
            case.git(&["merge", "--quiet", "--squash", "side"]);
            case.git(&["commit", "--quiet", "--message", "Add a note elsewhere"])
        }
    };
    case.git(&["switch", "--quiet", "--create", "pr", "trunk"]);
    case.git(&["cherry-pick", &case.fix, &case.docs]);
    case.fix = case.git(&["rev-parse", "HEAD~1"]);
    case.docs = case.git(&["rev-parse", "HEAD"]);
    let mut record = case.record();
    record["actions"][1]["commit"] = json!(side);
    case.save(11, &record);
    let body = case.body().replace(&case.docs, &side);
    (case, body, side)
}

/// After the other pull request lands, this one, on the new trunk, still passes with
/// `--other-base`, the base the other one landed on, whether the trunk has its commits, copies of
/// them, or one squashed commit, and when that base is ahead of the other head because it merged
/// while behind. The report says how it landed.
#[test]
fn an_action_commit_the_other_pull_request_landed_passes_with_its_base() {
    for (name, landing, how) in [
        ("landed-commits", Landing::Commits, "as this commit"),
        ("landed-rebased", Landing::Rebased, "with the same changes"),
        ("landed-squashed", Landing::Squashed, "in one commit"),
    ] {
        let (case, body, side) = landed(name, landing);
        let (code, report) = case.check_with(
            &body,
            "trunk",
            "pr",
            &["--other-head", "side", "--other-base", "base"],
        );
        assert_eq!(code, Some(0), "{landing:?}: {report:#}");
        assert_eq!(report["other_base"], json!(case.base), "{report:#}");
        assert_eq!(report["other_fork_point"], json!(case.base), "{report:#}");
        let [other] = report["other_pull_request"].as_array().unwrap().as_slice() else {
            panic!("{landing:?}: expected one action in the other pull request: {report:#}");
        };
        let message = other["message"].as_str().unwrap();
        assert!(
            message.contains(&side) && message.contains(how),
            "{message}"
        );
    }
    let (case, body, _) = landed("landed-behind", Landing::Rebased);
    let (code, report) = case.check_with(
        &body,
        "trunk",
        "pr",
        &["--other-head", "side", "--other-base", "trunk~2"],
    );
    assert_eq!(code, Some(0), "merged while behind: {report:#}");
    let behind = case.git(&["rev-parse", "trunk~2"]);
    assert_eq!(report["other_base"], json!(behind), "{report:#}");
    assert_eq!(report["other_fork_point"], json!(case.base), "{report:#}");
    let (case, body, _) = landed("landed-without-base", Landing::Commits);
    let (code, report) = case.check_with(&body, "trunk", "pr", &["--other-head", "side"]);
    assert_eq!(code, Some(1), "{report:#}");
    let error = report["error"].as_str().unwrap();
    assert!(error.contains("isn't another pull request"), "{error}");
}

/// `--other-base` accepts only the other pull request's commits, and only once the trunk has them:
/// not an unrelated trunk commit, not a commit of the other pull request that hasn't landed, and
/// not a base that shares no history with the other head. Before it lands, `trunk~2` is the trunk.
#[test]
fn an_action_commit_the_other_pull_request_didnt_land_fails() {
    let (case, body, side) = landed("not-landed", Landing::Rebased);
    let landed = ["--other-head", "side", "--other-base", "base"];
    fails_with(
        &case.check_with(&body, "trunk~2", "pr", &landed),
        "commit",
        "action 2",
        &[&side, "doesn't have it"],
    );
    let unrelated = case.git(&["rev-parse", "trunk~2"]);
    let mut record = case.record();
    record["actions"][1]["commit"] = json!(unrelated);
    case.save(12, &record);
    fails_with(
        &case.check_with(
            &case.body().replace(&case.docs, &unrelated),
            "trunk",
            "pr",
            &landed,
        ),
        "commit",
        "action 2",
        &[
            &unrelated,
            "isn't in the other pull request either, between its base `base`",
        ],
    );
    case.git(&["switch", "--quiet", "--orphan", "lone"]);
    case.commit("lone.md", "Alone.\n", "Start elsewhere");
    let (code, report) = case.check_with(
        &body,
        "trunk",
        "pr",
        &["--other-head", "side", "--other-base", "lone"],
    );
    assert_eq!(code, Some(1), "{report:#}");
    let error = report["error"].as_str().unwrap();
    assert!(
        error.contains("shares no history with other base"),
        "{error}"
    );
}

/// The case's record with a first action whose commit the later two actions replace in turn, and
/// the description `runner summary` prints for it.
fn replaced(case: &Case, commits: [&str; 3], supersedes: [&[&str]; 3]) -> (Value, String) {
    let mut record = case.record();
    let template = record["actions"][1].clone();
    let mut actions = Vec::new();
    let mut listed = String::new();
    for (index, (commit, supersedes)) in commits.into_iter().zip(supersedes).enumerate() {
        let mut action = template.clone();
        action["commit"] = json!(commit);
        let mut line = String::new();
        if !supersedes.is_empty() {
            action["supersedes"] = json!(supersedes);
            line = format!("   - Supersedes: {}\n", supersedes.join(", "));
        }
        actions.push(action);
        let _ = write!(
            listed,
            "\n{}. Reviewer, after the run completed:\n   - Action: Documented the visibility timeout\n   - Why: The workflow has no step for service notes\n{line}   - Commit: {commit}",
            index + 1
        );
    }
    record["actions"] = json!(actions);
    let body = case.body();
    let start = body.find("Actions after the run ended:\n").unwrap();
    let end = body.find("## Checklist").unwrap();
    let body = format!(
        "{}Actions after the run ended:\n{listed}\n\n{}",
        &body[..start],
        &body[end..]
    );
    (record, body)
}

/// A replaced commit, even one this repository doesn't have, passes when the commits that
/// replaced it lead to one the pull request adds. The report lists each such commit with the
/// actions that replaced it. The description must show what was replaced.
#[test]
fn a_replaced_commit_passes_when_its_replacement_passes() {
    let case = Case::new("replaced");
    let (gone, side) = ("0123456789abcdef0123456789abcdef01234567", case.elsewhere());
    let (record, body) = replaced(&case, [gone, &side, &case.docs], [&[], &[gone], &[&side]]);
    case.save(11, &record);
    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    let listed: Vec<(&str, &str)> = report["replaced"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["subject"].as_str().unwrap(),
                entry["message"].as_str().unwrap(),
            )
        })
        .collect();
    let [(first, unknown), (second, outside)] = listed.as_slice() else {
        panic!("{report:#}");
    };
    assert_eq!((*first, *second), ("action 1", "action 2"));
    assert!(unknown.contains(gone), "{unknown}");
    assert!(unknown.contains("isn't a commit"), "{unknown}");
    assert!(unknown.ends_with("Replaced by action 2."), "{unknown}");
    assert!(outside.contains("doesn't contain it"), "{outside}");
    assert!(outside.ends_with("Replaced by action 3."), "{outside}");
    let (_, plain) = case_without_supersedes();
    assert_eq!(plain.get("replaced"), None, "{plain:#}");

    let line = format!("   - Supersedes: {side}\n");
    fails_with(
        &case.check(&body.replace(&line, ""), "base", "HEAD"),
        "action",
        "action 3",
        &[&line],
    );
}

/// The report on a record in which no action supersedes another.
fn case_without_supersedes() -> (Option<i32>, Value) {
    let case = Case::new("nothing-superseded");
    case.check(&case.body(), "base", "HEAD")
}

/// When a replacement fails, so does each commit it replaced.
#[test]
fn a_replaced_commit_fails_when_its_replacement_fails() {
    let case = Case::new("replaced-fails");
    let gone = "0123456789abcdef0123456789abcdef01234567";
    let side = case.elsewhere();
    let (record, body) = replaced(&case, [gone, &case.docs, &side], [&[], &[gone], &[gone]]);
    case.save(11, &record);
    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(1), "{report:#}");
    let subjects: Vec<String> = problems(&report).into_iter().map(|p| p.1).collect();
    assert_eq!(subjects, ["action 1", "action 3"], "{report:#}");
}
