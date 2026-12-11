use crate::{
    Result, git,
    record::{Layer, Record, head},
};
use serde_json::{Value, json};
use std::path::Path;

pub(crate) fn clean(tree: &Path) -> Result<()> {
    if !git(tree, &["status", "--porcelain", "--untracked-files=all"])?.is_empty() {
        return Err("worktree contains local edits".into());
    }
    Ok(())
}

pub(crate) fn artifacts(
    tree: &Path,
    base: &str,
    sha: &str,
    scope: &str,
    selection: &[&str],
) -> Result<()> {
    let mut args = vec![
        "diff",
        "--name-status",
        "--no-renames",
        "-z",
        base,
        sha,
        "--",
    ];
    args.extend_from_slice(selection);
    let paths = git(tree, &args)?;
    let prefix = format!("{scope}/");
    let (mut code, mut test, mut docs) = (false, false, false);
    let mut fields = paths.split_terminator('\0');
    while let Some(status) = fields.next() {
        let path = fields.next().ok_or("missing changed path")?;
        let rel = path
            .strip_prefix(&prefix)
            .ok_or("change outside layer scope")?;
        if status == "D" {
            continue;
        }
        if rel.starts_with("tests/") && Path::new(rel).extension().is_some_and(|e| e == "rs") {
            test = true;
        } else if Path::new(rel)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            docs = true;
        } else if Path::new(rel).extension().is_some_and(|e| e == "rs") {
            code = true;
        }
    }
    if !code {
        return Err("missing service changes".into());
    }
    if !test {
        return Err("missing tests".into());
    }
    if !docs {
        return Err("missing docs".into());
    }
    Ok(())
}

pub(crate) fn verify_pr(
    record: &Record,
    name: &str,
    layer: &Layer,
    sha: &str,
    pr: u64,
) -> Result<()> {
    let pull = record.source.pull(pr)?;
    if pull["state"] != "open"
        || pull["head"]["ref"] != name
        || pull["head"]["sha"] != sha
        || pull["base"]["ref"] != layer.parent
        || ["head", "base"].iter().any(|side| {
            !pull[*side]["repo"]["full_name"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("Azure/double"))
        })
    {
        return Err("open pull request base or head differs".into());
    }
    Ok(())
}

pub(crate) fn prepare(record: &Record, dir: &Path, name: &str) -> Result<Value> {
    let chain = record.chain(name)?;
    // Report edits before other blockers. Never clear or stash them.
    for key in &chain {
        clean(&dir.join(key))?;
    }
    for key in chain {
        let layer = &record.layers[&key];
        let tree = dir.join(&key);
        let sha = head(&tree, &key)?;
        let base = git(
            &tree,
            &["rev-parse", &format!("refs/heads/{}", layer.parent)],
        )?;
        git(&tree, &["merge-base", "--is-ancestor", &base, &sha])
            .map_err(|e| format!("reconcile dependent worktree with parent: {e}"))?;
        if let Some(pr) = layer.pr {
            if layer.handoff.is_some() {
                return Err(format!("confirm outstanding transport for {key}").into());
            }
            let published = layer
                .published
                .as_deref()
                .ok_or("missing published lease; verify and attach the published head")?;
            verify_pr(record, &key, layer, published, pr)?;
            if key != name && sha != published {
                return Err(format!("parent {key} has unpublished corrections").into());
            }
        } else if key != name {
            return Err("parent is unpublished".into());
        }
        if layer
            .feedback
            .values()
            .any(|o| o.decision.as_ref().is_none_or(|d| d.head != sha))
        {
            return Err(format!("unresolved feedback on {key}").into());
        }
        artifacts(&tree, &base, &sha, &layer.scope, &[])?;
        if layer.check.as_ref().is_none_or(|(s, _)| *s != sha) {
            return Err(format!("check required on {key}").into());
        }
        if key == name {
            return Ok(
                json!({"base":layer.parent,"base_sha":base,"head":name,"sha":sha,"scope":layer.scope,"pr":layer.pr,"lease":layer.published}),
            );
        }
    }
    Err("unknown layer".into())
}
