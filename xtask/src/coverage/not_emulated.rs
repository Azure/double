//! Checks the services page's list of services that Azure Double doesn't emulate.

use azure_double_service_registry::not_emulated::{END, START, listed, same};
use yaml_rust2::Yaml;

/// A finding for each service of `registry` that the list on `page`, the text of `file`, still
/// has, or one finding when the page has no list.
pub(crate) fn findings(registry: &str, file: &str, page: &str) -> Result<Vec<String>, String> {
    let services = azure_double_service_registry::services(registry)
        .map_err(|error| format!("The service registry {error}."))?;
    let Some(names) = listed(page) else {
        return Ok(vec![format!(
            "{file} has no `{START}` and `{END}` markers. Add them around the table of services that Azure Double doesn't emulate."
        )]);
    };
    let registered: Vec<&str> = services
        .iter()
        .filter_map(|service: &Yaml| service["name"].as_str())
        .collect();
    Ok(names
        .into_iter()
        .filter_map(|listed| {
            let service = registered.iter().find(|service| same(service, listed))?;
            Some(format!(
                "{file} lists {listed} as not emulated, but {service} is in the service registry. Remove it from the table under Not Emulated."
            ))
        })
        .collect())
}
