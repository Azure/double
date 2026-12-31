//! The consolidated report of the review-triage workflow. It reports an item as settled, a fix,
//! or a follow-up only when the second check agreed, and as a decision for a person otherwise.
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write as _};

/// The outcomes in the order the report gives them, with each one's heading.
const SECTIONS: [(&str, &str); 4] = [
    ("human", "Decisions for you"),
    ("settled", "Settled"),
    ("fix", "Fixes for the author or an agent"),
    ("follow-up", "Non-blocking, with a follow-up issue to file"),
];

/// The report and its counts, from the waiting pull requests, the sorted items, and the second
/// check's verdicts.
pub(crate) fn render(waiting: &Value, sorted: &Value, confirmed: &Value) -> Result<Value, String> {
    let repository = text(waiting, "repository");
    let items = sorted["items"]
        .as_array()
        .ok_or("the sorted items have no `items` array")?;
    let verdicts: BTreeMap<u64, &Value> = confirmed["verdicts"]
        .as_array()
        .ok_or("the second check has no `verdicts` array")?
        .iter()
        .filter_map(|verdict| Some((verdict["id"].as_u64()?, verdict)))
        .collect();
    let mut sections: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    // The first open decision of each pull request.
    let mut open: BTreeMap<u64, String> = BTreeMap::new();
    for item in items {
        let number = item["pull_request"].as_u64().unwrap_or_default();
        let verdict = item["id"].as_u64().and_then(|id| verdicts.get(&id));
        let agreed = verdict.is_some_and(|verdict| verdict["agrees"] == true);
        let proposed = text(item, "outcome");
        let outcome = SECTIONS
            .iter()
            .find(|(outcome, _)| *outcome == proposed && agreed)
            .map_or("human", |(outcome, _)| *outcome);
        let head = text(item, "head");
        let mut entry = format!(
            "### [#{number}](https://github.com/{repository}/pull/{number}) at `{head}`: {}\n\n{}\n\nSource: {}\n",
            line(item, "question"),
            line(item, "reason"),
            source(waiting, repository, &line(item, "citation")),
        );
        if outcome != proposed && proposed != "human" {
            let why = verdict.map_or_else(
                || "It gave no verdict.".to_owned(),
                |verdict| line(verdict, "reason"),
            );
            let _ = write!(
                entry,
                "\nProposed as `{proposed}`, but the second check didn't agree: {why}\n"
            );
        }
        if outcome == "human" {
            open.entry(number).or_insert_with(|| line(item, "question"));
            let others = item["also_waiting"].as_array().into_iter().flatten();
            for other in others.filter_map(Value::as_u64) {
                open.entry(other).or_insert_with(|| line(item, "question"));
                let _ = write!(
                    entry,
                    "\nAlso waits on this answer: [#{other}](https://github.com/{repository}/pull/{other})\n"
                );
            }
            brief(&mut entry, &item["brief"]);
        }
        if outcome == "follow-up" {
            let _ = write!(
                entry,
                "\nFollow-up issue: **{}**. {}\n",
                line(&item["follow_up"], "title"),
                line(&item["follow_up"], "body"),
            );
        }
        sections.entry(outcome).or_default().push(entry);
    }
    let count = |outcome: &str| sections.get(outcome).map_or(0, Vec::len);
    let mut report = format!(
        "# Review triage\n\n{} items: {} decisions for a person, {} settled, {} fixes, {} follow-ups.\n\nNothing was approved, merged, dismissed, posted, or filed. To accept the report, approve it as a whole or name the items you reject.\n",
        items.len(),
        count("human"),
        count("settled"),
        count("fix"),
        count("follow-up"),
    );
    for (outcome, heading) in SECTIONS {
        if let Some(entries) = sections.get(outcome) {
            let _ = write!(report, "\n## {heading}\n\n{}", entries.join("\n"));
        }
    }
    labelled(&mut report, waiting, &open);
    Ok(json!({
        "report": report,
        "human": count("human"),
        "settled": count("settled"),
        "fix": count("fix"),
        "follow_up": count("follow-up"),
    }))
}

/// The citation. GitHub CLI gives a review no link, only an id that a reader can't open, so the
/// pull request's link and the review's author and time go beside it.
fn source(waiting: &Value, repository: &str, citation: &str) -> String {
    let review = ["items", "context"]
        .iter()
        .filter_map(|name| waiting[*name].as_array())
        .flatten()
        .find_map(|pull| {
            let entries = pull["entries"].as_array()?;
            let entry = entries.iter().find(|entry| entry["id"] == citation)?;
            Some((pull["number"].as_u64()?, entry))
        });
    match review {
        Some((number, entry)) if !citation.starts_with("https://") => format!(
            "{citation} (review by {} at {} on https://github.com/{repository}/pull/{number})",
            line(entry, "author"),
            line(entry, "time"),
        ),
        _ => citation.to_owned(),
    }
}

/// Says for each pull request with the `needs human review` label whether a decision is open,
/// so that a maintainer can remove the label from the others.
fn labelled(report: &mut String, waiting: &Value, open: &BTreeMap<u64, String>) {
    let numbers: Vec<u64> = waiting["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|pull| pull["labelled"] == true)
        .filter_map(|pull| pull["number"].as_u64())
        .collect();
    if numbers.is_empty() {
        return;
    }
    report.push_str("\n## Pull requests labelled `needs human review`\n\n| PR | Open human decision | Why |\n|---|---|---|\n");
    for number in numbers {
        let (answer, why) = open.get(&number).map_or_else(
            || {
                (
                    "no",
                    "Every item was settled, a fix, or a follow-up.".to_owned(),
                )
            },
            |question| ("yes", question.replace('|', "\\|")),
        );
        let _ = writeln!(report, "| #{number} | {answer} | {why} |");
    }
}

/// The plain-language brief of a decision. An item the second check returned to a person can
/// come without one.
fn brief(entry: &mut String, brief: &Value) {
    let Some(options) = brief["options"].as_array() else {
        return;
    };
    let _ = write!(entry, "\n{}\n\nOptions:\n\n", line(brief, "what"));
    for option in options {
        let _ = writeln!(entry, "- {}", one_line(option.as_str().unwrap_or_default()));
    }
    let _ = write!(
        entry,
        "\nRecommendation: {}\n",
        line(brief, "recommendation")
    );
}

fn text<'v>(value: &'v Value, name: &str) -> &'v str {
    value[name].as_str().unwrap_or_default()
}

/// A field on one line, so that an agent's text can't add headings to the report.
fn line(value: &Value, name: &str) -> String {
    one_line(text(value, name))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
