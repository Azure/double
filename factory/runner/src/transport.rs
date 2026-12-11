use crate::{
    Result, gate,
    record::{Handoff, Record, head},
};
use serde_json::{Value, json};
use std::path::Path;

pub(crate) fn run(record: &mut Record, dir: &Path, op: &str, args: &[String]) -> Result<Value> {
    match (op, args) {
        ("transport", [name, base, sha, lease]) => {
            return handoff(record, dir, name, base, sha, lease);
        }
        ("confirm", [name]) => confirm(record, dir, name)?,
        ("adopt-published", [name, old, remote]) => adopt(record, dir, name, old, remote)?,
        _ => return Err("unknown delivery step or invalid arguments".into()),
    }
    Ok(Value::Null)
}

/// Produces immutable arguments for an independently authorized, lease-checked push.
fn handoff(
    record: &mut Record,
    dir: &Path,
    name: &str,
    base: &str,
    sha: &str,
    lease: &str,
) -> Result<Value> {
    record.poll(dir, name)?;
    let plan = gate::prepare(record, dir, name)?;
    if plan["lease"] != lease || plan["base_sha"] != base || plan["sha"] != sha || sha == lease {
        return Err("transport snapshot differs or has no correction".into());
    }
    let parent = &record.layers[name].parent;
    for (branch, expected) in [(parent.as_str(), base), (name, lease)] {
        if record.source.remote_head(branch)?["object"]["sha"] != expected {
            return Err("remote differs from original transport snapshot".into());
        }
    }
    record.layers.get_mut(name).ok_or("unknown layer")?.handoff = Some(Handoff {
        base: base.into(),
        head: sha.into(),
        lease: lease.into(),
    });
    record.save(dir)?;
    Ok(
        json!({"base_sha":base,"sha":sha,"lease":lease,"lease_arg":format!("--force-with-lease=refs/heads/{name}:{lease}"),"refspec":format!("{sha}:refs/heads/{name}")}),
    )
}

/// Starts a fresh repair from observed remote work, never from a prepared rewrite.
fn adopt(record: &mut Record, dir: &Path, name: &str, old: &str, remote: &str) -> Result<()> {
    let layer = record.layers.get(name).ok_or("unknown layer")?;
    let pr = layer.pr.ok_or("no attached pull request")?;
    let tree = dir.join(name);
    gate::clean(&tree)?;
    if layer.published.as_deref() != Some(old) || old == remote || head(&tree, name)? != remote {
        return Err(
            "preserve local work and reconcile at the changed published commit first".into(),
        );
    }
    if layer.handoff.as_ref().is_some_and(|h| h.head == remote) {
        return Err("confirm the observed transport instead".into());
    }
    if record.source.remote_head(name)?["object"]["sha"] != remote {
        return Err("remote changed during reconciliation".into());
    }
    gate::verify_pr(record, name, layer, remote, pr)?;
    let layer = record.layers.get_mut(name).ok_or("unknown layer")?;
    layer.published = Some(remote.into());
    layer.handoff = None;
    record.save(dir)
}

/// Records an observed effect, independently of any later local edits.
fn confirm(record: &mut Record, dir: &Path, name: &str) -> Result<()> {
    let layer = record.layers.get(name).ok_or("unknown layer")?;
    let pending = layer.handoff.as_ref().ok_or("no outstanding transport")?;
    let pr = layer.pr.ok_or("no attached pull request")?;
    if record.source.remote_head(name)?["object"]["sha"] != pending.head {
        return Err("transport outcome not confirmed; inspect remote".into());
    }
    gate::verify_pr(record, name, layer, &pending.head, pr)?;
    let sha = pending.head.clone();
    let layer = record.layers.get_mut(name).ok_or("unknown layer")?;
    layer.published = Some(sha);
    layer.handoff = None;
    record.save(dir)
}
