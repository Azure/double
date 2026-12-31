//! The open pull requests that wait for a person, as the input of the review-triage workflow.
//!
//! A pull request waits when it carries the `needs human review` label. It also waits when it
//! isn't a draft, GitHub doesn't record it as approved, and either its latest contribution review
//! asks for a maintainer or a review or comment says `Human review required`.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The fields asked of GitHub for each open pull request.
pub(crate) const FIELDS: &str = "author,baseRefName,body,comments,headRefName,headRefOid,isDraft,labels,number,reviewDecision,reviews,title";

/// The label that says a pull request waits for a person.
const LABEL: &str = "needs human review";

const READY: &str = "ready for maintainer review";

/// The results a contribution review report can have.
const RESULTS: [&str; 3] = ["no problems found", "changes needed", READY];

/// The associations of the authors who can maintain the repository, so no other author is looked
/// up. The association alone says nothing about access: every member of the organization is a
/// `MEMBER`.
const ASSOCIATED: [&str; 3] = ["OWNER", "MEMBER", "COLLABORATOR"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pull {
    number: u64,
    title: String,
    body: String,
    author: Author,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    is_draft: bool,
    labels: Vec<Label>,
    review_decision: Option<String>,
    comments: Vec<Remark>,
    reviews: Vec<Remark>,
}

#[derive(Deserialize)]
struct Author {
    login: String,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

/// A comment or a review, as GitHub returns it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Remark {
    id: String,
    url: Option<String>,
    author: Option<Author>,
    author_association: String,
    body: String,
    created_at: Option<String>,
    submitted_at: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Waiting {
    repository: &'static str,
    items: Vec<Item>,
    context: Vec<Item>,
}

/// One pull request. In `context`, a pull request that doesn't wait but holds what a maintainer
/// wrote, so that a question decided in a stack isn't asked again.
#[derive(Serialize)]
struct Item {
    number: u64,
    title: String,
    description: String,
    author: String,
    head: String,
    branch: String,
    base_branch: String,
    labelled: bool,
    entries: Vec<Entry>,
}

#[derive(Serialize)]
struct Entry {
    id: String,
    author: String,
    maintainer: bool,
    time: String,
    body: String,
}

/// Splits the open pull requests into those that wait for a person and the context for them.
///
/// A maintainer is an author for whom `can_write` says they have write access to the repository.
/// It's asked once for each login.
pub(crate) fn select(
    repository: &'static str,
    pulls: Vec<Pull>,
    mut can_write: impl FnMut(&str) -> Result<bool, String>,
) -> Result<Waiting, String> {
    let mut access = BTreeMap::new();
    let mut waiting = Waiting {
        repository,
        items: Vec::new(),
        context: Vec::new(),
    };
    for pull in pulls {
        let mut entries = Vec::new();
        for remark in pull.comments.into_iter().chain(pull.reviews) {
            if remark.body.trim().is_empty() {
                continue;
            }
            let associated = ASSOCIATED.contains(&remark.author_association.as_str());
            let mut entry = entry(remark);
            if associated && !entry.author.is_empty() {
                entry.maintainer = if let Some(&known) = access.get(&entry.author) {
                    known
                } else {
                    let found = can_write(&entry.author)?;
                    access.insert(entry.author.clone(), found);
                    found
                };
            }
            entries.push(entry);
        }
        entries.sort_by(|a, b| a.time.cmp(&b.time));
        let labelled = pull.labels.iter().any(|label| label.name == LABEL);
        let waits = labelled
            || !pull.is_draft
                && pull.review_decision.as_deref() != Some("APPROVED")
                && asks_for_a_person(&entries);
        let latest = entries.iter().rposition(|entry| is_report(&entry.body));
        let mut position = 0;
        entries.retain(|entry| {
            let keep = entry.maintainer && !is_report(&entry.body)
                || waits && (Some(position) == latest || asks_outright(&entry.body));
            position += 1;
            keep
        });
        if !waits && entries.is_empty() {
            continue;
        }
        let item = Item {
            number: pull.number,
            title: pull.title,
            description: if waits { pull.body } else { String::new() },
            author: pull.author.login,
            head: pull.head_ref_oid,
            branch: pull.head_ref_name,
            base_branch: pull.base_ref_name,
            labelled,
            entries,
        };
        if waits {
            waiting.items.push(item);
        } else {
            waiting.context.push(item);
        }
    }
    waiting.items.sort_by_key(|item| item.number);
    waiting.context.sort_by_key(|item| item.number);
    Ok(waiting)
}

fn entry(remark: Remark) -> Entry {
    Entry {
        id: remark.url.unwrap_or(remark.id),
        author: remark.author.map(|author| author.login).unwrap_or_default(),
        maintainer: false,
        time: remark
            .submitted_at
            .or(remark.created_at)
            .unwrap_or_default(),
        body: remark.body,
    }
}

/// The result in the heading of a contribution review report. Any author's report counts.
fn report_result(body: &str) -> Option<&str> {
    body.lines().find_map(|line| {
        let result = line.trim_end().strip_prefix("### Contribution review: ")?;
        RESULTS.contains(&result).then_some(result)
    })
}

fn is_report(body: &str) -> bool {
    report_result(body).is_some()
}

fn asks_outright(body: &str) -> bool {
    body.to_ascii_lowercase().contains("human review required")
}

fn asks_for_a_person(entries: &[Entry]) -> bool {
    let report = entries.iter().rev().find(|entry| is_report(&entry.body));
    report.is_some_and(|report| {
        report_result(&report.body) == Some(READY)
            || report.body.contains("A maintainer needs to review this PR")
    }) || entries.iter().any(|entry| asks_outright(&entry.body))
}
