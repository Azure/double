//! Each action's commit must be one the pull request adds.

use crate::support::{Case, fails_with};
use serde_json::json;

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
