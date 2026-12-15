//! Only the evidence under the run's own heading counts, however the description's Markdown
//! is written.

use crate::support::{Case, fails_with};

/// Evidence under another run's heading doesn't count for this run.
#[test]
fn another_runs_evidence_does_not_count() {
    let case = Case::new("other-run");
    let other = "### Workflow run `queue-messages-2`\n\nTerminal state: completed.\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace("## Checklist", &format!("{other}## Checklist"));
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// Another run's heading ends this run's section even when it's indented, so the evidence under
/// it doesn't count.
#[test]
fn evidence_under_an_indented_heading_does_not_count() {
    let case = Case::new("indented-heading");
    let other = "  ### Workflow run `queue-messages-2`\n\nTerminal state: completed.\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace("## Checklist", &format!("{other}## Checklist"));
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A heading underlined with `-` ends the run's section too, so the evidence under it doesn't
/// count.
#[test]
fn evidence_under_an_underlined_heading_does_not_count() {
    let case = Case::new("underlined-heading");
    let other = "Notes on run `queue-messages-2`\n---\n\nTerminal state: completed.\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace("## Checklist", &format!("{other}## Checklist"));
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// Another run's heading ends this run's section even inside a fenced code block.
#[test]
fn evidence_under_another_runs_heading_in_a_code_block_does_not_count() {
    let case = Case::new("fenced-heading");
    let other =
        "```markdown\n### Workflow run `queue-messages-2`\n\nTerminal state: completed.\n```\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace("## Checklist", &format!("{other}## Checklist"));
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A `#` comment inside a fenced code block isn't a heading, so the run's evidence after it still
/// counts.
#[test]
fn a_comment_in_a_code_block_keeps_the_section() {
    let case = Case::new("code-comment");
    let block = "```sh\n# printed with\nrunner summary --state \"~/factory state\" --run queue-messages-1\n```\n\n";
    let body = case.body().replace(
        "Commands, in the order they ran:",
        &format!("{block}Commands, in the order they ran:"),
    );
    assert_ne!(body, case.body());
    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
}

/// A fence left open inside a list item ends with the item, so a heading after it still ends the
/// run's section, and the run's evidence under that heading doesn't count.
#[test]
fn evidence_after_an_unclosed_fence_in_a_list_does_not_count() {
    let case = Case::new("unclosed-fence");
    let list = "- Printed with:\n  ```sh\n  runner summary --state \"~/factory state\" --run queue-messages-1\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace(
            "## Checklist\n\n",
            &format!("{list}## Checklist\n\nTerminal state: completed.\n\n"),
        );
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A fence closed by a line indented less than its opening line still ends there, so a heading
/// after it ends the run's section, and the run's evidence under that heading doesn't count.
#[test]
fn evidence_after_a_less_indented_closing_fence_does_not_count() {
    let case = Case::new("outdented-close");
    let fence =
        " ```sh\n runner summary --state \"~/factory state\" --run queue-messages-1\n```\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace(
            "## Checklist\n\n",
            &format!("{fence}## Checklist\n\nTerminal state: completed.\n\n"),
        );
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A fence that opens on a list item's first line still belongs to the item, so a heading later
/// in the item ends the run's section, and the run's evidence under it doesn't count.
#[test]
fn evidence_after_a_fence_on_a_list_item_line_does_not_count() {
    let case = Case::new("item-fence");
    let item = "- ```sh\n  runner summary --state \"~/factory state\" --run queue-messages-1\n  ```\n\n  ## Checklist\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace(
            "## Checklist\n\n",
            &format!("{item}Terminal state: completed.\n\n## Checklist\n\n"),
        );
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}
