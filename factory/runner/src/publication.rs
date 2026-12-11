use crate::{Result, feedback::Source, gate, output, record::Record};
use serde_json::{Value, json};
use std::{fs::File, path::Path, process::Command};

impl Source {
    pub(crate) fn remote_head(&self, branch: &str) -> Result<Value> {
        self.get(
            &format!("ref-{}.json", branch.replace('/', "~")),
            &format!("git/ref/heads/{branch}"),
        )
    }

    fn draft(&self, name: &str, request: &Value) -> Result<Value> {
        match self {
            Self::Fixture(dir) => {
                serde_json::to_writer(
                    File::create_new(dir.join(format!("request-{name}.json")))?,
                    request,
                )?;
                self.get(&format!("created-{name}.json"), "")
            }
            Self::Github => {
                let mut cmd = Command::new("gh");
                cmd.args([
                    "api",
                    "--hostname",
                    "github.com",
                    "--method",
                    "POST",
                    "repos/Azure/double/pulls",
                    "-F",
                    "draft=true",
                ]);
                for field in ["title", "head", "base", "body"] {
                    cmd.args([
                        "-f",
                        &format!(
                            "{field}={}",
                            request[field].as_str().ok_or("invalid draft field")?
                        ),
                    ]);
                }
                Ok(serde_json::from_str(&output(&mut cmd)?)?)
            }
        }
    }
}

pub(crate) fn open(
    r: &mut Record,
    dir: &Path,
    name: &str,
    base_sha: &str,
    sha: &str,
) -> Result<Value> {
    r.poll(dir, name)?;
    let intent = gate::prepare(r, dir, name)?;
    if intent["base_sha"] != base_sha || intent["sha"] != sha {
        return Err("publication snapshot changed".into());
    }
    let base = intent["base"].as_str().ok_or("missing base")?;
    for (branch, expected) in [(base, base_sha), (name, sha)] {
        if r.source.remote_head(branch)?["object"]["sha"] != expected {
            return Err("published ref differs from prepared snapshot".into());
        }
    }
    if let Some(pr) = r.layers[name].pr {
        if intent["lease"] != sha {
            return Err("use transport and confirm to update an open layer".into());
        }
        return Ok(json!({"pr":pr}));
    }
    let pr = find_or_open(r, dir, name, base, base_sha, sha)?;
    gate::verify_pr(r, name, &r.layers[name], sha, pr)?;
    let l = r.layers.get_mut(name).ok_or("unknown layer")?;
    l.pr = Some(pr);
    l.published = Some(sha.into());
    l.opening = None;
    r.save(dir)?;
    r.poll(dir, name)?;
    let verified = gate::prepare(r, dir, name)?;
    if verified["sha"] != sha
        || verified["base_sha"] != base_sha
        || r.source.remote_head(base)?["object"]["sha"] != base_sha
    {
        return Err("draft exists; publication snapshot changed".into());
    }
    Ok(json!({"pr":pr}))
}

fn find_or_open(
    r: &mut Record,
    dir: &Path,
    name: &str,
    base: &str,
    base_sha: &str,
    sha: &str,
) -> Result<u64> {
    let listed = r.source.get(
        &format!("open-{name}.json"),
        &format!("pulls?state=open&head=Azure:{name}&per_page=2"),
    )?;
    let pr = match listed
        .as_array()
        .ok_or("expected open pull requests")?
        .as_slice()
    {
        [one] => one["number"].as_u64().ok_or("missing PR number")?,
        [] => {
            let l = r.layers.get_mut(name).ok_or("unknown layer")?;
            if l.opening.is_some() {
                return Err("prior draft outcome unknown; inspect before retry".into());
            }
            let body = format!(
                "Scope: `{}`.\n\nBase: `{base}` at `{base_sha}`. Checked head: `{sha}`.",
                l.scope
            );
            let request = json!({"base":base,"head":name,"title":format!("Deliver {}",l.scope),"body":body,"draft":true});
            l.opening = Some((base_sha.into(), sha.into()));
            r.save(dir)?;
            r.source.draft(name, &request)?["number"]
                .as_u64()
                .ok_or("missing created PR number")?
        }
        _ => return Err("ambiguous open pull requests for head".into()),
    };
    Ok(pr)
}
