//! The REST calls that the pull request watcher and `human-review` share: reading every page of a
//! list, and removing the label of a pull request that needs a maintainer. Both programs include
//! this file.
use crate::gh::{self, REPOSITORY};
use serde::de::DeserializeOwned;

/// The host every API call goes to, whatever `GH_HOST` or the current repository says.
pub(crate) const HOST: [&str; 2] = ["--hostname", "github.com"];

/// The label of a pull request whose latest review needs a maintainer.
pub(crate) const LABEL: &str = "needs human review";

/// The first line of each decision and answer that `human-review` posts, which GitHub doesn't
/// show. It says that a person decided, though an agent posted it.
pub(crate) const DECISION: &str = "<!-- human-review -->";

/// Every item that the repository's `list` holds, from all its pages.
pub(crate) fn pages<T: DeserializeOwned>(list: &str) -> Result<Vec<T>, String> {
    let pages: Vec<Vec<T>> = gh::json(&[
        "api",
        "--paginate",
        "--slurp",
        &format!("repos/{REPOSITORY}/{list}"),
        HOST[0],
        HOST[1],
    ])?;
    Ok(pages.into_iter().flatten().collect())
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
