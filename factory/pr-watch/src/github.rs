//! The watcher's GitHub CLI calls: a pull request, its comments, the comments the watcher posts,
//! edits, and deletes, and the label it reads and adds.
use crate::api::{HOST, LABEL, pages};
use crate::claim::{Comment, User};
use crate::gh::{self, REPOSITORY};
use crate::process;
use serde::Deserialize;
use serde_json::Value;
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

/// Where `head` left `base`, a branch or a commit, or `None` when GitHub knows no such base.
pub(crate) fn merge_base(base: &str, head: &str) -> Result<Option<String>, String> {
    // A branch's name can hold these characters, which a URL gives another meaning.
    let base = base.replace('%', "%25").replace('#', "%23");
    let list = format!("repos/{REPOSITORY}/compare/{base}...{head}");
    let (code, out) = process::output(
        "gh",
        &["api", &list, HOST[0], HOST[1]],
        None,
        &[("GH_PROMPT_DISABLED", "1"), ("GH_TELEMETRY", "0")],
    )?;
    let answer: Value = serde_json::from_slice(&out).unwrap_or_default();
    if code != Some(0) {
        return if answer["status"] == "404" {
            Ok(None)
        } else {
            Err(format!("GitHub couldn't compare {base} with {head}"))
        };
    }
    answer["merge_base_commit"]["sha"]
        .as_str()
        .map(|sha| Some(sha.to_owned()))
        .ok_or_else(|| format!("GitHub returned no merge base of {base} and {head}"))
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

/// The names of the labels on the pull request `number`.
pub(crate) fn labels(number: u64) -> Result<Vec<String>, String> {
    // GitHub allows at most 100 labels on an issue or pull request, so one page holds them all.
    let labels: Vec<Label> = gh::json(&[
        "api",
        &format!("repos/{REPOSITORY}/issues/{number}/labels?per_page=100"),
        HOST[0],
        HOST[1],
    ])?;
    Ok(labels.into_iter().map(|label| label.name).collect())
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
