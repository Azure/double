//! The rules a schema can't state for the pr-review workflow's `review` step: the review reads
//! the head and base its input gives, and its report says so and has the maintainer line when its
//! result needs one.
use crate::{Defect, defect, maintainer};
use serde_json::Value;

/// The first step contract that holds a review's result to its maintainer line.
pub(crate) const FROM: u8 = 44;

/// The defects in a `review` output. `pull_request` is the step's input; a missing input skips
/// the rules that compare with it.
pub(crate) fn check(output: &Value, pull_request: Option<&Value>, contract: u8) -> Vec<Defect> {
    let text = |value: &Value, name: &str| value[name].as_str().unwrap_or_default().to_owned();
    let (head, base, result, report) = (
        text(output, "head"),
        text(output, "base"),
        text(output, "result"),
        text(output, "report"),
    );
    let mut defects = Vec::new();
    if report.lines().next() != Some(format!("### Contribution review: {result}").as_str()) {
        defects.push(defect(
            "review-heading",
            format!("the report starts with `### Contribution review: {result}`, its result"),
        ));
    }
    let line = match (result.as_str(), maintainer::needed(&report)) {
        ("ready for maintainer review", false) => Some("has"),
        ("no problems found", true) => Some("doesn't have"),
        _ => None,
    };
    if contract >= FROM
        && let Some(line) = line
    {
        defects.push(defect(
            "review-maintainer",
            format!("a report whose result is `{result}` {line} the maintainer line before its first table"),
        ));
    }
    let revision = format!("Reviewed head `{head}` against base `{base}`.");
    if !report.lines().any(|line| line == revision) {
        defects.push(defect(
            "review-revisions",
            format!("the report has the line `{revision}`"),
        ));
    }
    let Some(pull_request) = pull_request else {
        return defects;
    };
    for name in ["head", "base"] {
        let given = text(pull_request, name);
        if text(output, name) != given {
            defects.push(defect(
                "review-input",
                format!("`{name}` is `{given}`, the pull request's {name}"),
            ));
        }
    }
    let earlier = &pull_request["earlier"];
    let has_earlier = report
        .lines()
        .skip_while(|line| *line != revision)
        .skip(1)
        .find(|line| !line.trim().is_empty())
        .is_some_and(names_earlier_head);
    match earlier["head"].as_str() {
        Some(earlier) if !report.contains(&format!("`{earlier}`")) => defects.push(defect(
            "review-earlier",
            format!("the re-review's report names the earlier head `{earlier}`"),
        )),
        None if has_earlier => defects.push(defect(
            "review-earlier",
            "a first review has no sentence directly after its revision line that starts with \"Since\" and an earlier head",
        )),
        _ => {}
    }
    defects
}

/// Whether `line` starts as a re-review's sentence does: "Since" and a full commit SHA in backticks.
fn names_earlier_head(line: &str) -> bool {
    line.strip_prefix("Since `")
        .and_then(|rest| rest.split_once('`'))
        .is_some_and(|(sha, _)| sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
}
