//! The watcher's GitHub CLI calls: a pull request, its comments, the comments the watcher posts,
//! edits, and deletes, and the label it adds and removes.
use crate::claim::{Comment, User};
use crate::gh::{self, REPOSITORY};
use serde::Deserialize;

/// The host every API call goes to, whatever `GH_HOST` or the current repository says.
const HOST: [&str; 2] = ["--hostname", "github.com"];
use std::path::Path;

/// What the review needs from a pull request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pull {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) base_ref_name: String,
    pub(crate) head_ref_oid: String,
    pub(crate) author: Author,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Author {
    pub(crate) login: String,
}

/// Who opened a pull request, as GitHub's REST API returns it.
#[derive(Debug, Deserialize)]
pub(crate) struct Opener {
    #[serde(default)]
    pub(crate) user: Option<User>,
    #[serde(default)]
    pub(crate) author_association: String,
}

/// The label of a pull request whose latest review needs a maintainer.
pub(crate) const LABEL: &str = "needs human review";

/// A label on a pull request.
#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
struct Created {
    id: u64,
}

/// The pull request `number`.
pub(crate) fn pull(number: u64) -> Result<Pull, String> {
    let number = number.to_string();
    gh::json(&[
        "pr",
        "view",
        &number,
        "--repo",
        &format!("github.com/{REPOSITORY}"),
        "--json",
        "title,body,baseRefName,headRefOid,author",
    ])
}

/// Who opened the pull request `number`, and their association with the repository, which
/// `gh pr view` doesn't report.
pub(crate) fn opener(number: u64) -> Result<Opener, String> {
    gh::json(&[
        "api",
        &format!("repos/{REPOSITORY}/pulls/{number}"),
        HOST[0],
        HOST[1],
    ])
}

#[derive(Deserialize)]
struct Edited {
    updated_at: String,
}

/// Every comment on the pull request `number`, oldest first.
pub(crate) fn comments(number: u64) -> Result<Vec<Comment>, String> {
    pages(&format!("issues/{number}/comments"))
}

/// Every review submitted on the pull request `number`, oldest first.
pub(crate) fn reviews(number: u64) -> Result<Vec<Comment>, String> {
    pages(&format!("pulls/{number}/reviews"))
}

/// Every comment or review that the repository's `list` holds.
fn pages(list: &str) -> Result<Vec<Comment>, String> {
    let pages: Vec<Vec<Comment>> = gh::json(&[
        "api",
        "--paginate",
        "--slurp",
        &format!("repos/{REPOSITORY}/{list}"),
        HOST[0],
        HOST[1],
    ])?;
    Ok(pages.into_iter().flatten().collect())
}

/// Posts the comment in `body`, a JSON file with a `body` field, and returns its ID.
pub(crate) fn post(number: u64, body: &Path) -> Result<u64, String> {
    let created: Created = gh::json(&[
        "api",
        "-X",
        "POST",
        &format!("repos/{REPOSITORY}/issues/{number}/comments"),
        "--input",
        &body.to_string_lossy(),
        HOST[0],
        HOST[1],
    ])?;
    Ok(created.id)
}

/// Replaces the text of comment `id` with `body`, a JSON file with a `body` field, and returns
/// GitHub's answer unread, because the comment has changed even when the answer can't be read.
pub(crate) fn edit(id: u64, body: &Path) -> Result<Vec<u8>, String> {
    gh::run(&[
        "api",
        "-X",
        "PATCH",
        &format!("repos/{REPOSITORY}/issues/comments/{id}"),
        "--input",
        &body.to_string_lossy(),
        HOST[0],
        HOST[1],
    ])
}

/// When GitHub changed a comment, from its `answer` to [`edit`].
pub(crate) fn edited_at(answer: &[u8]) -> Result<String, String> {
    serde_json::from_slice(answer)
        .map(|edited: Edited| edited.updated_at)
        .map_err(|error| format!("cannot read when GitHub posted the review: {error}"))
}

/// Deletes comment `id`.
pub(crate) fn delete(id: u64) -> Result<(), String> {
    gh::run(&[
        "api",
        "-X",
        "DELETE",
        &format!("repos/{REPOSITORY}/issues/comments/{id}"),
        HOST[0],
        HOST[1],
    ])
    .map(drop)
}

/// Whether the pull request `number` has [`LABEL`].
pub(crate) fn labeled(number: u64) -> Result<bool, String> {
    // GitHub allows at most 100 labels on an issue or pull request, so one page holds them all.
    let labels: Vec<Label> = gh::json(&[
        "api",
        &format!("repos/{REPOSITORY}/issues/{number}/labels?per_page=100"),
        HOST[0],
        HOST[1],
    ])?;
    Ok(labels.iter().any(|label| label.name == LABEL))
}

/// Adds [`LABEL`] to the pull request `number`.
pub(crate) fn label(number: u64) -> Result<(), String> {
    gh::run(&[
        "api",
        "-X",
        "POST",
        &format!("repos/{REPOSITORY}/issues/{number}/labels"),
        "-f",
        &format!("labels[]={LABEL}"),
        HOST[0],
        HOST[1],
    ])
    .map(drop)
}

/// Removes [`LABEL`] from the pull request `number`.
pub(crate) fn unlabel(number: u64) -> Result<(), String> {
    gh::run(&[
        "api",
        "-X",
        "DELETE",
        &format!(
            "repos/{REPOSITORY}/issues/{number}/labels/{}",
            LABEL.replace(' ', "%20")
        ),
        HOST[0],
        HOST[1],
    ])
    .map(drop)
}
