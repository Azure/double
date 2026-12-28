//! The watcher's GitHub CLI calls: a pull request, its comments, and the comments the watcher
//! posts, edits, and deletes.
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

/// Every comment on the pull request `number`, oldest first.
pub(crate) fn comments(number: u64) -> Result<Vec<Comment>, String> {
    let pages: Vec<Vec<Comment>> = gh::json(&[
        "api",
        "--paginate",
        "--slurp",
        &format!("repos/{REPOSITORY}/issues/{number}/comments"),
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

/// Replaces the text of comment `id` with `body`, a JSON file with a `body` field.
pub(crate) fn edit(id: u64, body: &Path) -> Result<(), String> {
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
    .map(drop)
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
