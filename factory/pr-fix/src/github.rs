//! The GitHub CLI calls of the fixer.
use crate::claim::{Comment, User};
use crate::classify::Pull;
use crate::{clock, gh};
use serde::Deserialize;
use std::{path::Path, process::Stdio};

/// The open pull requests of an author, with the latest commit and the latest 100 comments and
/// reviews of each, 20 to a page. It's one line, because the tests' stand-in records each call
/// as a line.
const OPEN: &str = "query=query($q: String!, $endCursor: String) { \
    search(query: $q, type: ISSUE, first: 20, after: $endCursor) { \
    pageInfo { hasNextPage endCursor } nodes { ... on PullRequest { \
    number isDraft headRefOid mergeable mergeStateStatus reviewDecision \
    commits(last: 1) { nodes { commit { oid committedDate } } } \
    comments(last: 100) { nodes { databaseId body createdAt authorAssociation author { login } } } \
    reviews(last: 100) { nodes { databaseId body submittedAt state authorAssociation \
    author { login } commit { oid } } } } } } }";

#[derive(Debug, Deserialize)]
struct Page {
    data: Data,
}

#[derive(Debug, Deserialize)]
struct Data {
    search: Nodes<Open>,
}

#[derive(Debug, Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

/// An open pull request, as GitHub's GraphQL API returns it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Open {
    number: u64,
    is_draft: bool,
    head_ref_oid: String,
    mergeable: String,
    merge_state_status: String,
    review_decision: Option<String>,
    commits: Nodes<Pushed>,
    comments: Nodes<Note>,
    reviews: Nodes<Note>,
}

#[derive(Debug, Deserialize)]
struct Pushed {
    commit: Commit,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    committed_date: String,
}

/// A comment, or a review with its state and the commit it's of.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Note {
    database_id: Option<u64>,
    body: String,
    created_at: Option<String>,
    submitted_at: Option<String>,
    state: Option<String>,
    author_association: String,
    /// `None` when the author's account was deleted.
    author: Option<User>,
    commit: Option<Oid>,
}

#[derive(Debug, Deserialize)]
struct Oid {
    oid: String,
}

impl From<Note> for Comment {
    fn from(note: Note) -> Self {
        Self {
            id: note.database_id.unwrap_or(0),
            body: note.body,
            user: note.author,
            author_association: note.author_association,
            created_at: note.submitted_at.or(note.created_at).unwrap_or_default(),
            updated_at: None,
            commit_id: note.commit.map(|commit| commit.oid),
            state: note.state,
        }
    }
}

impl From<Open> for Pull {
    fn from(open: Open) -> Self {
        let committed = open
            .commits
            .nodes
            .iter()
            .filter_map(|pushed| clock::instant(&pushed.commit.committed_date))
            .max()
            .unwrap_or(0);
        let mut notes: Vec<Comment> = open.comments.nodes.into_iter().map(Comment::from).collect();
        notes.extend(open.reviews.nodes.into_iter().map(Comment::from));
        notes.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        Self {
            number: open.number,
            is_draft: open.is_draft,
            head: open.head_ref_oid,
            mergeable: open.mergeable,
            merge_state_status: open.merge_state_status,
            review_decision: open.review_decision,
            committed,
            notes,
        }
    }
}

/// A check, as `gh pr checks --json` gives it.
#[derive(Debug, Deserialize)]
pub(crate) struct Check {
    pub(crate) name: String,
    /// `pass`, `fail`, `pending`, `skipping`, or `cancel`.
    pub(crate) bucket: String,
    /// The job's page, in the workflow run that reports the check, or another page.
    #[serde(default)]
    pub(crate) link: String,
}

/// A workflow run's status and how many times it ran.
#[derive(Debug, Deserialize)]
pub(crate) struct Run {
    pub(crate) status: String,
    pub(crate) attempt: u32,
}

/// The open pull requests of `login` in the repository.
pub(crate) fn open(login: &str) -> Result<Vec<Pull>, String> {
    let search = format!("q=repo:{} is:pr is:open author:{login}", gh::REPOSITORY);
    let pages: Vec<Page> = gh::json(&[
        "api",
        "graphql",
        "--paginate",
        "--slurp",
        "--hostname",
        "github.com",
        "-f",
        OPEN,
        "-f",
        &search,
    ])?;
    Ok(pages
        .into_iter()
        .flat_map(|page| page.data.search.nodes)
        .map(Pull::from)
        .collect())
}

/// The checks of pull request `number` that failed or were cancelled. The repository's rulesets
/// name its required checks, which `gh pr checks --required` doesn't see, so this reads them all.
/// GitHub CLI exits with a failure when a check is pending, and when a pull request has no checks,
/// which this reads as none failed.
pub(crate) fn failed(number: u64) -> Result<Vec<Check>, String> {
    let number = number.to_string();
    let args = [
        "pr",
        "checks",
        &number,
        "--repo",
        gh::REPOSITORY,
        "--json",
        "name,bucket,link",
    ];
    let out = gh::output(Path::new("gh"), &args, Stdio::piped())?;
    let listed: Result<Vec<Check>, String> = gh::parse(&out.stdout);
    if !out.status.success() && listed.is_err() {
        let error = String::from_utf8_lossy(&out.stderr);
        if error.contains("no checks reported") {
            return Ok(Vec::new());
        }
        return Err(format!(
            "GitHub CLI can't list the checks of #{number}: {}",
            error.trim()
        ));
    }
    Ok(listed?
        .into_iter()
        .filter(|check| check.bucket == "fail" || check.bucket == "cancel")
        .collect())
}

/// The status and the attempt of workflow run `id`.
pub(crate) fn run(id: u64) -> Result<Run, String> {
    let id = id.to_string();
    gh::json(&[
        "run",
        "view",
        &id,
        "--repo",
        gh::REPOSITORY,
        "--json",
        "status,attempt",
    ])
}

/// The logs of the failed jobs of workflow run `id`.
pub(crate) fn failed_log(id: u64) -> Result<String, String> {
    let id = id.to_string();
    let out = gh::run(&["run", "view", &id, "--repo", gh::REPOSITORY, "--log-failed"])?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Reruns the failed and cancelled jobs of workflow run `id`.
pub(crate) fn rerun(id: u64) -> Result<(), String> {
    let id = id.to_string();
    gh::run(&["run", "rerun", &id, "--repo", gh::REPOSITORY, "--failed"]).map(drop)
}
