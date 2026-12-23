use std::collections::{BTreeMap, BTreeSet};

use azure_double_provider::Bytes;
use serde_json::{Value, json};

use super::segment;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Read,
    Write,
}

impl Scope {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Read => "vso.code",
            Self::Write => "vso.code_write",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placement {
    Tab,
    Repos,
    Settings,
}

impl Placement {
    fn parse(contribution: &Value) -> Result<Self, String> {
        let target = contribution["targets"]
            .as_array()
            .filter(|targets| targets.len() == 1)
            .and_then(|targets| targets[0].as_str());
        match (contribution["type"].as_str(), target) {
            (Some("ms.vss-web.tab"), Some("ms.vss-code-web.pr-tabs")) => Ok(Self::Tab),
            (Some("ms.vss-web.hub"), Some("ms.vss-code-web.code-hub-group")) => Ok(Self::Repos),
            (Some("ms.vss-web.hub"), Some("ms.vss-web.project-admin-hub-group")) => {
                Ok(Self::Settings)
            }
            _ => Err("The VSIX contribution type and target aren't supported locally.".to_owned()),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Tab => "tab",
            Self::Repos => "repos",
            Self::Settings => "settings",
        }
    }
}

#[derive(Debug)]
pub(super) struct Contribution {
    pub(super) id: String,
    pub(super) placement: Placement,
    pub(super) name: String,
    uri: String,
}

impl Contribution {
    pub(super) fn url(&self, base: &str) -> String {
        format!("{base}{}", self.uri)
    }

    pub(super) fn metadata(&self, base: &str) -> Value {
        json!({
            "id": self.id,
            "kind": self.placement.name(),
            "name": self.name,
            "uri": self.url(base),
        })
    }
}

pub(super) fn asset_path(path: &str) -> bool {
    path.split('/').count() <= 3 && path.split('/').all(segment)
}

pub(super) fn parse(
    manifest: &Value,
    extension: &str,
    assets: &BTreeMap<String, Bytes>,
) -> Result<(Scope, Vec<Contribution>), String> {
    let scope = match manifest["scopes"].as_array().map(Vec::as_slice) {
        Some([value]) if value == Scope::Read.name() => Scope::Read,
        Some([value]) if value == Scope::Write.name() => Scope::Write,
        _ => {
            return Err(
                "The local VSIX needs exactly the vso.code or vso.code_write scope.".into(),
            );
        }
    };
    if manifest["manifestVersion"] != 1
        || manifest
            .get("contributionTypes")
            .is_some_and(|types| !types.as_array().is_some_and(Vec::is_empty))
    {
        return Err("Use manifest version 1 without custom contribution types.".into());
    }
    let declarations = manifest["contributions"]
        .as_array()
        .filter(|items| !items.is_empty() && items.len() <= 64)
        .ok_or("The local VSIX needs between 1 and 64 contributions.")?;
    let mut ids = BTreeSet::new();
    let mut contributions = Vec::new();
    for declaration in declarations {
        let contribution = parse_contribution(declaration, extension, assets)?;
        if !ids.insert(contribution.id.clone()) {
            return Err("VSIX contributions must have distinct IDs.".into());
        }
        contributions.push(contribution);
    }
    if scope == Scope::Write
        && !matches!(contributions.as_slice(), [tab] if tab.placement == Placement::Tab)
    {
        return Err("A vso.code_write VSIX supports exactly one PR tab.".into());
    }
    Ok((scope, contributions))
}

fn parse_contribution(
    declaration: &Value,
    extension: &str,
    assets: &BTreeMap<String, Bytes>,
) -> Result<Contribution, String> {
    let placement = Placement::parse(declaration)?;
    let id = declaration["id"]
        .as_str()
        .filter(|id| segment(id))
        .ok_or("The VSIX contribution needs a URL-safe ID.")?;
    let props = &declaration["properties"];
    let name = props["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .ok_or("The VSIX contribution needs a display name.")?;
    if declaration
        .get("constraints")
        .is_some_and(|constraints| !constraints.as_array().is_some_and(Vec::is_empty))
    {
        return Err("Contribution constraints aren't supported locally.".into());
    }
    let uri = props["uri"]
        .as_str()
        .filter(|path| asset_path(path) && assets.contains_key(*path))
        .filter(|path| {
            path.rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("html"))
        })
        .ok_or("The VSIX contribution needs an addressable local HTML asset.")?;
    Ok(Contribution {
        id: format!("{extension}.{id}"),
        placement,
        name: name.to_owned(),
        uri: uri.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab_manifest() -> Value {
        json!({
            "manifestVersion": 1, "scopes": ["vso.code"],
            "contributions": [{
                "id": "reviewers", "type": "ms.vss-web.tab",
                "targets": ["ms.vss-code-web.pr-tabs"],
                "properties": {"uri": "dist/tab.html", "name": "Reviewers"},
            }],
        })
    }

    fn assets() -> BTreeMap<String, Bytes> {
        [(
            "dist/tab.html".to_owned(),
            Bytes::from_static(b"<p>Reviewers</p>"),
        )]
        .into()
    }

    #[test]
    fn rejects_contribution_constraints() {
        let mut manifest = tab_manifest();
        manifest["contributions"][0]["constraints"] = json!([{
            "name": "Feature", "properties": {"featureId": "demo.review.reviewers"},
        }]);
        let reason = parse(&manifest, "demo.review", &assets()).unwrap_err();
        assert!(reason.contains("constraints aren't supported"));
    }

    #[test]
    fn rejects_duplicate_ids_and_unsupported_placements() {
        let mut manifest = tab_manifest();
        let duplicate = manifest["contributions"][0].clone();
        manifest["contributions"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
        assert!(
            parse(&manifest, "demo.review", &assets())
                .unwrap_err()
                .contains("distinct IDs")
        );
        manifest["contributions"][1]["targets"][0] = json!("ms.vss-web.project-admin-hub-group");
        assert!(
            parse(&manifest, "demo.review", &assets())
                .unwrap_err()
                .contains("type and target")
        );
    }

    #[test]
    fn rejects_undeclared_entrypoints_and_extra_write_contributions() {
        let mut manifest = tab_manifest();
        assert!(
            parse(&manifest, "demo.review", &BTreeMap::new())
                .unwrap_err()
                .contains("addressable local HTML")
        );
        manifest["scopes"] = json!(["vso.code_write"]);
        manifest["contributions"][0]["type"] = json!("ms.vss-web.hub");
        manifest["contributions"][0]["targets"][0] = json!("ms.vss-code-web.code-hub-group");
        assert!(
            parse(&manifest, "demo.review", &assets())
                .unwrap_err()
                .contains("one PR tab")
        );
    }
}
