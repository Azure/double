use crate::{Result, output};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::PathBuf, process::Command};

#[derive(Serialize, Deserialize)]
pub(crate) enum Source {
    Github,
    Fixture(PathBuf),
}

impl Source {
    pub(crate) fn get(&self, fixture: &str, endpoint: &str) -> Result<Value> {
        let bytes = match self {
            Self::Fixture(dir) => fs::read(dir.join(fixture))?,
            Self::Github => output(Command::new("gh").args([
                "api",
                "--hostname",
                "github.com",
                "--method",
                "GET",
                &format!("repos/Azure/double/{endpoint}"),
            ]))?
            .into_bytes(),
        };
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub(crate) fn pull(&self, pr: u64) -> Result<Value> {
        self.get(&format!("{pr}-pull.json"), &format!("pulls/{pr}"))
    }

    pub(crate) fn items(&self, pr: u64) -> Result<BTreeMap<String, Value>> {
        let mut result = BTreeMap::new();
        for (kind, path) in [
            ("conversation", format!("issues/{pr}/comments")),
            ("reviews", format!("pulls/{pr}/reviews")),
            ("inline", format!("pulls/{pr}/comments")),
        ] {
            for page in 1..=64 {
                let data = self.get(
                    &format!("{pr}-{kind}-{page}.json"),
                    &format!("{path}?per_page=5&page={page}"),
                )?;
                let rows = data.as_array().ok_or("expected feedback array")?;
                for row in rows {
                    let id = row["id"].as_u64().ok_or("missing feedback id")?;
                    if result
                        .insert(format!("{pr}:{kind}:{id}"), row.clone())
                        .is_some()
                    {
                        return Err("feedback moved during pagination; retry".into());
                    }
                }
                if rows.len() < 5 {
                    break;
                }
                if page == 64 {
                    return Err("feedback page limit reached".into());
                }
            }
        }
        Ok(result)
    }
}
