//! The open pull requests that wait for a person, as the input of the review-triage workflow.
//!
//! A pull request waits when it carries the `needs human review` label. It also waits when it
//! isn't a draft, GitHub doesn't record it as approved, and either its latest contribution review
//! asks for a maintainer or a review or comment says `Human review required`. It waits too while
//! a question that tags a maintainer has had no word from any maintainer it tags.
use crate::maintainer;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The fields asked of GitHub for each open pull request.
pub(crate) const FIELDS: &str = "author,baseRefName,body,comments,headRefName,headRefOid,isDraft,labels,number,reviewDecision,reviews,title";

/// The label that says a pull request waits for a person.
const LABEL: &str = "needs human review";

const READY: &str = "ready for maintainer review";

/// The team that the pull request instructions tell an author to mention.
const TEAM: &str = "azure/double";

/// How a comment that the pull request watcher writes about its own work starts.
const WATCHER: &str = "<!-- pr-watch ";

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
/// It's asked once for each login. `maintainers` lists every such login, and is asked at most
/// once, only when a question tags someone: a tagged name needn't be a user GitHub knows.
pub(crate) fn select(
    repository: &'static str,
    pulls: Vec<Pull>,
    mut can_write: impl FnMut(&str) -> Result<bool, String>,
    mut maintainers: impl FnMut() -> Result<Vec<String>, String>,
) -> Result<Waiting, String> {
    let mut access = BTreeMap::new();
    let mut writers: Option<BTreeSet<String>> = None;
    let mut waiting = Waiting {
        repository,
        items: Vec::new(),
        context: Vec::new(),
    };
    for pull in pulls {
        let mut entries = Vec::new();
        // Every author and time, because a review without words answers too.
        let mut replies = Vec::new();
        for remark in pull.comments.into_iter().chain(pull.reviews) {
            let associated = ASSOCIATED.contains(&remark.author_association.as_str());
            let empty = remark.body.trim().is_empty();
            let mut entry = entry(remark);
            // An automated post from a maintainer's account isn't the maintainer's answer.
            if !is_report(&entry.body) && !entry.body.starts_with(WATCHER) {
                replies.push((entry.author.to_ascii_lowercase(), entry.time.clone()));
            }
            if empty {
                continue;
            }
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
        let unanswered = unanswered(&entries, &replies, &mut writers, &mut maintainers)?;
        let labelled = pull.labels.iter().any(|label| label.name == LABEL);
        let waits = labelled
            || !unanswered.is_empty()
            || !pull.is_draft
                && pull.review_decision.as_deref() != Some("APPROVED")
                && asks_for_a_person(&entries);
        let latest = entries.iter().rposition(|entry| is_report(&entry.body));
        let mut position = 0;
        entries.retain(|entry| {
            let keep = entry.maintainer && !is_report(&entry.body)
                || waits
                    && (Some(position) == latest
                        || asks_outright(&entry.body)
                        || unanswered.contains(&entry.id));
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

/// The ids of the entries that ask a maintainer a question that none of those it tags has written
/// after. `replies` holds the author and time of each remark a person can answer with, and
/// `writers` keeps the maintainers once they're read.
fn unanswered(
    entries: &[Entry],
    replies: &[(String, String)],
    writers: &mut Option<BTreeSet<String>>,
    maintainers: &mut impl FnMut() -> Result<Vec<String>, String>,
) -> Result<BTreeSet<String>, String> {
    let mut open = BTreeSet::new();
    for entry in entries {
        let mut tagged = tagged_in_question(&entry.body);
        if tagged.is_empty() {
            continue;
        }
        let all = match writers {
            Some(all) => all,
            None => writers.insert(
                maintainers()?
                    .iter()
                    .map(|login| login.to_ascii_lowercase())
                    .collect(),
            ),
        };
        if tagged.contains(TEAM) {
            tagged.extend(all.iter().cloned());
        }
        tagged.retain(|login| all.contains(login));
        tagged.remove(&entry.author.to_ascii_lowercase());
        let answered = replies
            .iter()
            .any(|(author, time)| *time > entry.time && tagged.contains(author));
        if !tagged.is_empty() && !answered {
            open.insert(entry.id.clone());
        }
    }
    Ok(open)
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

/// The lowercase logins that `body` tags, when it also asks a question, with [`TEAM`] for the
/// maintainers' team. Quoted lines, code, and other team names don't count.
fn tagged_in_question(body: &str) -> BTreeSet<String> {
    let mut fenced = false;
    let mut said = String::new();
    for line in body.lines().map(str::trim_start) {
        if line.starts_with("```") {
            fenced = !fenced;
        } else if !fenced && !line.starts_with('>') {
            for text in line.split('`').step_by(2) {
                said.push_str(text);
                said.push(' ');
            }
        }
    }
    // A `?` inside a link's query doesn't end a sentence.
    let asks = said.match_indices('?').any(|(at, _)| {
        said[at + 1..]
            .chars()
            .next()
            .is_none_or(|next| next.is_whitespace() || ")\"*_".contains(next))
    });
    if !asks {
        return BTreeSet::new();
    }
    said.match_indices('@')
        .filter(|&(at, _)| {
            !said[..at].ends_with(|c: char| c.is_alphanumeric() || "._-/".contains(c))
        })
        .filter_map(|(at, _)| {
            let rest = &said[at + 1..];
            let name_end = |text: &str| {
                text.find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                    .unwrap_or(text.len())
            };
            let mut end = name_end(rest);
            if rest[end..].starts_with('/') {
                end += 1 + name_end(&rest[end + 1..]);
                return rest[..end]
                    .eq_ignore_ascii_case(TEAM)
                    .then(|| TEAM.to_owned());
            }
            (end > 0).then(|| rest[..end].to_ascii_lowercase())
        })
        .collect()
}

fn asks_for_a_person(entries: &[Entry]) -> bool {
    let report = entries.iter().rev().find(|entry| is_report(&entry.body));
    report.is_some_and(|report| {
        report_result(&report.body) == Some(READY) || maintainer::needed(&report.body)
    }) || entries.iter().any(|entry| asks_outright(&entry.body))
}
