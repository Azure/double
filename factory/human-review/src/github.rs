//! The GitHub CLI calls of `human-review`: the open pull requests, one pull request, its reviews,
//! the review or comment it posts, and the reviews it dismisses.
use crate::api::{HOST, LABEL, pages};
use crate::gh::{self, REPOSITORY};
use serde::{Deserialize, Serialize};
use std::{fmt, path::Path};

/// Every open pull request, with what `wait` needs to know about it, and the signed-in login.
/// It's one line, because the tests' stand-in records each call as a line.
const OPEN: &str = "query=query($endCursor: String) { viewer { login } \
    repository(owner: \"Azure\", name: \"double\") { \
    pullRequests(states: OPEN, first: 20, after: $endCursor) { \
    pageInfo { hasNextPage endCursor } nodes { \
    number title url isDraft isCrossRepository headRefOid headRefName baseRefName \
    author { __typename login } labels(first: 100) { nodes { name } } \
    closingIssuesReferences(first: 100) { nodes { \
    authorAssociation author { __typename login } } } \
    comments(last: 100) { nodes { url body authorAssociation author { __typename login } } } \
    reviews(last: 100) { nodes { url body authorAssociation author { __typename login } \
    state } } \
    reviewThreads(last: 100) { nodes { isResolved \
    comments(last: 20) { nodes { url body authorAssociation author { __typename login } } } } } } } } }";

/// One page of the answer to [`OPEN`].
#[derive(Debug, Deserialize)]
struct Page {
    data: Data,
}

#[derive(Debug, Deserialize)]
struct Data {
    viewer: User,
    repository: Repository,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    pull_requests: Nodes<Open>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Nodes<T> {
    pub(crate) nodes: Vec<T>,
}

/// An open pull request, as GitHub's GraphQL API returns it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Open {
    pub(crate) number: u64,
    pub(crate) title: String,
    pub(crate) url: String,
    pub(crate) is_draft: bool,
    pub(crate) is_cross_repository: bool,
    pub(crate) head_ref_oid: String,
    pub(crate) head_ref_name: String,
    pub(crate) base_ref_name: String,
    /// `None` when the author's account was deleted, as in [`Issue`] and [`Comment`].
    pub(crate) author: Option<Author>,
    labels: Nodes<Label>,
    pub(crate) closing_issues_references: Nodes<Issue>,
    comments: Nodes<Comment>,
    pub(crate) reviews: Nodes<Verdict>,
    review_threads: Nodes<Thread>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Author {
    #[serde(rename = "__typename")]
    pub(crate) kind: String,
    pub(crate) login: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Issue {
    pub(crate) author_association: String,
    pub(crate) author: Option<Author>,
}

/// A comment, or the text of a review.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Comment {
    pub(crate) url: String,
    pub(crate) body: String,
    pub(crate) author_association: String,
    author: Option<Author>,
}

/// A review, with its state.
#[derive(Debug, Deserialize)]
pub(crate) struct Verdict {
    #[serde(flatten)]
    pub(crate) comment: Comment,
    pub(crate) state: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    is_resolved: bool,
    comments: Nodes<Comment>,
}

impl Comment {
    /// Whether `login` wrote it.
    pub(crate) fn by(&self, login: &str) -> bool {
        is(self.author.as_ref(), login)
    }

    /// The login of its author.
    pub(crate) fn author(&self) -> String {
        name(self.author.as_ref())
    }
}

impl Open {
    /// Whether Dependabot opened it.
    pub(crate) fn by_dependabot(&self) -> bool {
        self.author
            .as_ref()
            .is_some_and(|author| author.kind == "Bot" && author.login == "dependabot")
    }

    /// Whether the pull request has [`LABEL`].
    pub(crate) fn labeled(&self) -> bool {
        labeled(&self.labels.nodes)
    }

    /// Whether `login` opened it.
    pub(crate) fn by(&self, login: &str) -> bool {
        is(self.author.as_ref(), login)
    }

    /// The login of its author.
    pub(crate) fn author(&self) -> String {
        name(self.author.as_ref())
    }

    /// Its comments, the text of its reviews, and the comments in its unresolved threads.
    pub(crate) fn conversation(&self) -> Vec<Comment> {
        let reviews = self.reviews.nodes.iter().map(|review| &review.comment);
        let threads = self
            .review_threads
            .nodes
            .iter()
            .filter(|thread| !thread.is_resolved)
            .flat_map(|thread| &thread.comments.nodes);
        self.comments
            .nodes
            .iter()
            .chain(reviews)
            .chain(threads)
            .cloned()
            .collect()
    }
}

/// Whether `author` is `login`. GitHub logins don't differ by case.
fn is(author: Option<&Author>, login: &str) -> bool {
    author.is_some_and(|author| author.login.eq_ignore_ascii_case(login))
}

/// The login of `author`, or `ghost`, which GitHub shows for a deleted account.
fn name(author: Option<&Author>) -> String {
    author.map_or_else(|| "ghost".to_owned(), |author| author.login.clone())
}

fn labeled(labels: &[Label]) -> bool {
    labels.iter().any(|label| label.name == LABEL)
}

/// What a person read: a head, the branch it merges into, and the commit where the two part. The
/// diff between the last two is what the pull request shows, so while all three are the same, so
/// is the diff, even when the base branch gets other commits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Revision {
    pub(crate) head: String,
    pub(crate) base: String,
    pub(crate) merge_base: String,
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            head,
            base,
            merge_base,
        } = self;
        write!(f, "{head} into `{base}` from {merge_base}")
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct User {
    pub(crate) login: String,
}

/// A pull request, as GitHub's REST API returns it.
#[derive(Debug, Deserialize)]
pub(crate) struct Pull {
    pub(crate) state: String,
    head: Head,
    base: Base,
    /// `None` when the author's account was deleted.
    pub(crate) user: Option<User>,
    labels: Vec<Label>,
}

#[derive(Debug, Deserialize)]
struct Head {
    sha: String,
}

#[derive(Debug, Deserialize)]
struct Base {
    #[serde(rename = "ref")]
    name: String,
}

#[derive(Debug, Deserialize)]
struct Label {
    name: String,
}

impl Pull {
    /// Whether the pull request has [`LABEL`].
    pub(crate) fn labeled(&self) -> bool {
        labeled(&self.labels)
    }

    /// What the pull request holds now.
    pub(crate) fn revision(&self) -> Result<Revision, String> {
        revision(&self.head.sha, &self.base.name)
    }
}

#[derive(Debug, Deserialize)]
struct Comparison {
    merge_base_commit: Parent,
}

#[derive(Debug, Deserialize)]
struct Parent {
    sha: String,
}

/// A submitted review.
#[derive(Debug, Deserialize)]
pub(crate) struct Review {
    pub(crate) id: u64,
    pub(crate) state: String,
}

/// A review or comment that `human-review` posted.
#[derive(Debug, Deserialize)]
pub(crate) struct Submitted {
    pub(crate) html_url: String,
}

/// Every open pull request, and the signed-in login.
pub(crate) fn open() -> Result<(Vec<Open>, String), String> {
    let pages: Vec<Page> = gh::json(&[
        "api",
        "graphql",
        "--paginate",
        "--slurp",
        HOST[0],
        HOST[1],
        "-f",
        OPEN,
    ])?;
    let mut login = String::new();
    let mut pulls = Vec::new();
    for page in pages {
        login = page.data.viewer.login;
        pulls.extend(page.data.repository.pull_requests.nodes);
    }
    if login.is_empty() {
        return Err("GitHub did not return the signed-in login.".to_owned());
    }
    Ok((pulls, login))
}

/// The revision of a pull request whose head is `head` and whose base branch is `base`.
pub(crate) fn revision(head: &str, base: &str) -> Result<Revision, String> {
    // The changed files are only on the first page, so the second one is a short answer.
    let range = format!("{}...{head}?per_page=1&page=2", escape(base));
    let comparison: Comparison = gh::json(&[
        "api",
        &format!("repos/{REPOSITORY}/compare/{range}"),
        HOST[0],
        HOST[1],
    ])?;
    Ok(Revision {
        head: head.to_owned(),
        base: base.to_owned(),
        merge_base: comparison.merge_base_commit.sha,
    })
}

/// Writes a branch name for a URL's path.
fn escape(branch: &str) -> String {
    branch
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'/' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The pull request `number`.
pub(crate) fn pull(number: u64) -> Result<Pull, String> {
    gh::json(&[
        "api",
        &format!("repos/{REPOSITORY}/pulls/{number}"),
        HOST[0],
        HOST[1],
    ])
}

/// Every review submitted on the pull request `number`, oldest first.
pub(crate) fn reviews(number: u64) -> Result<Vec<Review>, String> {
    pages(&format!("pulls/{number}/reviews"))
}

/// Submits the review in `request`, a JSON file, on the pull request `number`, and returns
/// GitHub's answer unread, because the review is posted even when the answer can't be read.
pub(crate) fn submit(number: u64, request: &Path) -> Result<Vec<u8>, String> {
    send(&format!("pulls/{number}/reviews"), request)
}

/// Posts the comment in `request`, as [`submit`] does a review.
pub(crate) fn comment(number: u64, request: &Path) -> Result<Vec<u8>, String> {
    send(&format!("issues/{number}/comments"), request)
}

fn send(list: &str, request: &Path) -> Result<Vec<u8>, String> {
    gh::run(&[
        "api",
        "-X",
        "POST",
        &format!("repos/{REPOSITORY}/{list}"),
        "--input",
        &request.to_string_lossy(),
        HOST[0],
        HOST[1],
    ])
}

/// Dismisses the review `id` on the pull request `number` with `message`.
pub(crate) fn dismiss(number: u64, id: u64, message: &str) -> Result<(), String> {
    gh::run(&[
        "api",
        "-X",
        "PUT",
        &format!("repos/{REPOSITORY}/pulls/{number}/reviews/{id}/dismissals"),
        "-f",
        &format!("message={message}"),
        HOST[0],
        HOST[1],
    ])
    .map(drop)
}
