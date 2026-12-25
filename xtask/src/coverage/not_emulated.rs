//! Checks the services page's list of services that Azure Double doesn't emulate.

use yaml_rust2::Yaml;

/// The comment before the list on the services page.
pub(crate) const START: &str = "<!-- not-emulated:start -->";
/// The comment after the list on the services page.
pub(crate) const END: &str = "<!-- not-emulated:end -->";

/// A finding for each service of `registry` that the list on `page`, the text of `file`, still
/// has, or one finding when the page has no list.
///
/// The list is a table whose last column holds service names separated by commas, each
/// of which can be a link.
pub(crate) fn findings(registry: &str, file: &str, page: &str) -> Result<Vec<String>, String> {
    let services = azure_double_service_registry::services(registry)
        .map_err(|error| format!("The service registry {error}."))?;
    let Some((list, _)) = page
        .split_once(START)
        .and_then(|(_, after)| after.split_once(END))
    else {
        return Ok(vec![format!(
            "{file} has no `{START}` and `{END}` markers. Add them around the table of services that Azure Double doesn't emulate."
        )]);
    };
    let registered: Vec<&str> = services
        .iter()
        .filter_map(|service: &Yaml| service["name"].as_str())
        .collect();
    Ok(list
        .lines()
        .filter_map(|line| line.trim().strip_suffix('|')?.rsplit('|').next())
        .flat_map(|cell| cell.split(','))
        .map(text)
        .filter_map(|listed| {
            let service = registered
                .iter()
                .find(|service| bare(service) == bare(listed))?;
            Some(format!(
                "{file} lists {listed} as not emulated, but {service} is in the service registry. Remove it from the table under Not Emulated."
            ))
        })
        .collect())
}

/// The text of `item`, which is a Markdown link or plain text.
fn text(item: &str) -> &str {
    let item = item.trim();
    item.strip_prefix('[')
        .and_then(|link| link.split_once("]("))
        .map_or(item, |(text, _)| text)
}

/// A service's name in lowercase without a leading `Azure` or `Microsoft`, which Microsoft's own
/// pages use for some names and leave out of others.
fn bare(name: &str) -> String {
    let name = name.to_lowercase();
    name.strip_prefix("azure ")
        .or_else(|| name.strip_prefix("microsoft "))
        .unwrap_or(&name)
        .to_owned()
}
