//! Evidence from the deployment wrappers the inventory already walks.
use super::{Result, literal_resource, valid_pointer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InlineDeployment {
    resource_type: String,
    api_version: String,
    path: String,
    pointer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    depends_on: Option<Vec<String>>,
}

impl InlineDeployment {
    pub(super) fn from_template(entry: &Value, path: &str, pointer: &str) -> Option<Self> {
        let resource_type = entry.get("type")?.as_str()?;
        let api_version = entry.get("apiVersion")?.as_str()?;
        if !literal_resource(resource_type, api_version) {
            return None;
        }
        let mode = entry
            .pointer("/properties/mode")
            .and_then(Value::as_str)
            .map(str::to_owned);
        // Copy the original strings in order; never evaluate or resolve ARM expressions.
        let depends_on = entry
            .get("dependsOn")
            .and_then(Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().map(str::to_owned))
                    .collect()
            });
        Some(Self {
            resource_type: resource_type.into(),
            api_version: api_version.into(),
            path: path.into(),
            pointer: pointer.into(),
            mode,
            depends_on,
        })
    }

    pub(super) fn check(&self) -> Result<()> {
        if !self
            .resource_type
            .eq_ignore_ascii_case("Microsoft.Resources/deployments")
            || !literal_resource(&self.resource_type, &self.api_version)
            || !valid_pointer(&self.pointer)
            || self.path.trim().is_empty()
        {
            return Err("invalid inline deployment evidence".into());
        }
        Ok(())
    }
}
