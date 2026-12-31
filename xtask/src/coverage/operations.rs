//! Writes the operations tables of a service page: one for each group of operations that share a
//! surface and the start of their path, or an area.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::page::{Surface, on_github};
use super::snapshot::{Operation, Spec, area, folder_title, is_yaml};
use super::sources::Marker;

/// The path from a service page to the workspace root.
const ROOT: &str = "../../../";
/// The most characters of a method and path that one line of a cell shows.
const WIDTH: usize = 85;
/// The start of a subscription's path in a Resource Manager specification.
const SUBSCRIPTION: &str = "/subscriptions/{subscriptionId}";
/// The rest of a resource group's path, after its subscription.
const RESOURCE_GROUP: &str = "/resourceGroups/{resourceGroupName}";

/// The operations that one table lists, in the order the page shows the tables. A group with a
/// base path holds the start that all its paths share.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Section<'a> {
    DataPlane,
    InResourceGroup(&'a str),
    InSubscription(&'a str),
    ResourceManager,
    /// The operations of one area, from its folder, such as `specification/git`.
    Area(&'a str),
    /// The operations of one area that the pin names.
    Named(&'a str),
    Other,
}

impl<'a> Section<'a> {
    fn of(spec: &'a Spec, operation: &'a Operation) -> Self {
        if let Some(name) = spec.area_of(&operation.path) {
            return Self::Named(name);
        }
        match Surface::of(&operation.file) {
            Some(Surface::DataPlane) => Self::DataPlane,
            Some(Surface::ResourceManager) => Self::under_provider(&operation.path),
            None => area(&operation.file).map_or(Self::Other, Self::Area),
        }
    }

    /// The group of a Resource Manager path, from what comes before its resource provider's name.
    fn under_provider(path: &'a str) -> Self {
        let Some(scoped) = path.strip_prefix(SUBSCRIPTION) else {
            return Self::ResourceManager;
        };
        let in_group = scoped.strip_prefix(RESOURCE_GROUP);
        let Some((_, rest)) = in_group
            .unwrap_or(scoped)
            .strip_prefix("/providers/")
            .and_then(|named| named.split_once('/'))
        else {
            return Self::ResourceManager;
        };
        let base = &path[..path.len() - rest.len() - 1];
        if in_group.is_some() {
            Self::InResourceGroup(base)
        } else {
            Self::InSubscription(base)
        }
    }

    /// The start that the group's paths share, which its table shortens to `...`.
    const fn base(&self) -> Option<&'a str> {
        match self {
            Self::InResourceGroup(base) | Self::InSubscription(base) => Some(base),
            Self::DataPlane
            | Self::ResourceManager
            | Self::Area(_)
            | Self::Named(_)
            | Self::Other => None,
        }
    }

    /// The group's heading. `shortened` tells whether another table of the page has a base path.
    fn title(&self, shortened: bool) -> String {
        match self {
            Self::DataPlane => "Data Plane",
            Self::InResourceGroup(_) => "In a Resource Group",
            Self::InSubscription(_) => "In a Subscription",
            Self::ResourceManager if shortened => "Other Resource Manager Operations",
            Self::ResourceManager => "Resource Manager",
            Self::Area(folder) => return folder_title(folder),
            Self::Named(name) => name,
            Self::Other => "Other Operations",
        }
        .to_owned()
    }
}

/// The legend and one table for each group of the operations of `spec`. `named` holds the
/// operations that the service's routes name, and `markers` the service's test markers.
pub(super) fn tables(spec: &Spec, named: &BTreeSet<&str>, markers: &[Marker]) -> String {
    let groups = grouped(spec);
    let shortened = groups.keys().any(|group| group.base().is_some());
    let mut text = "✅ Implemented; the icon links to a test. ❌ Not implemented.\n".to_owned();
    for (group, operations) in &groups {
        let (done, missing): (Vec<&Operation>, Vec<&Operation>) = operations
            .iter()
            .partition(|operation| named.contains(operation.id.as_str()));
        let _ = write!(
            text,
            "\n### {}\n\n{} of {} implemented.",
            group.title(shortened),
            done.len(),
            operations.len()
        );
        if let Some(base) = group.base() {
            let _ = write!(
                text,
                " In these routes, `...` stands for:\n\n```text\n{base}\n```"
            );
        }
        let rows = done
            .iter()
            .map(|operation| {
                [
                    check_mark(operation, markers),
                    described(spec, operation, group),
                ]
            })
            .chain(
                missing
                    .iter()
                    .map(|operation| ["❌".to_owned(), described(spec, operation, group)]),
            );
        text.push_str("\n\n");
        text.push_str(&crate::pages::table(["", "Operation"], rows));
    }
    text
}

/// The operations of `spec` by group. A base path that only one operation has saves nothing, so that
/// operation joins the Resource Manager operations with full paths.
fn grouped(spec: &Spec) -> BTreeMap<Section<'_>, Vec<&Operation>> {
    let mut sizes = BTreeMap::new();
    for operation in &spec.operations {
        *sizes.entry(Section::of(spec, operation)).or_insert(0) += 1;
    }
    let mut groups: BTreeMap<Section<'_>, Vec<&Operation>> = BTreeMap::new();
    for operation in &spec.operations {
        let group = Section::of(spec, operation);
        let group = if group.base().is_some() && sizes[&group] < 2 {
            Section::ResourceManager
        } else {
            group
        };
        groups.entry(group).or_default().push(operation);
    }
    groups
}

/// A check mark for `operation`, linked to the file of its first test by name and titled with that
/// name.
fn check_mark(operation: &Operation, markers: &[Marker]) -> String {
    markers
        .iter()
        .filter(|marker| marker.operation == operation.id)
        .map(|marker| (marker.test.as_str(), marker.file.as_str()))
        .min()
        .map_or_else(
            || "✅".to_owned(),
            |(test, file)| format!("[✅]({ROOT}{file} \"{test}\")"),
        )
}

/// The operation's name, linked to its specification, above its method and path. The name from a
/// YAML file has no link, because GitHub doesn't show the lines of the one that a pin names, Microsoft
/// Graph's, which is too large.
fn described(spec: &Spec, operation: &Operation, group: &Section<'_>) -> String {
    let route = group
        .base()
        .and_then(|base| operation.path.strip_prefix(base))
        .map_or_else(|| operation.path.clone(), |rest| format!("...{rest}"));
    let mut text = if is_yaml(&operation.file) {
        operation.id.clone()
    } else {
        format!(
            "[{}]({}/{}#L{})",
            operation.id,
            on_github(spec, "blob"),
            operation.file,
            operation.line
        )
    };
    for line in lines(&operation.method, &route) {
        let _ = write!(text, "<br>`{line}`");
    }
    text
}

/// `method` and `route` on lines of at most [`WIDTH`] characters, broken before a `/`. A segment
/// that is longer than a line stays whole.
fn lines(method: &str, route: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = format!("{method} ");
    let mut start = 0;
    let ends = route
        .match_indices('/')
        .map(|(at, _)| at)
        .skip_while(|at| *at == 0);
    for end in ends.chain([route.len()]) {
        let segment = &route[start..end];
        if start > 0 && line.len() + segment.len() > WIDTH {
            lines.push(std::mem::take(&mut line));
        }
        line.push_str(segment);
        start = end;
    }
    lines.push(line);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANAGED: &str = "specification/vault/resource-manager/stable/7.5/vaults.json";
    const IN_GROUP: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Vault";
    const IN_SUBSCRIPTION: &str = "/subscriptions/{subscriptionId}/providers/Contoso.Vault";

    fn spec(operations: &[(&str, &str, &str)]) -> Spec {
        Spec {
            short: "vault".to_owned(),
            repository: azure_double_service_registry::SPECS.to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "7.5".to_owned(),
            files: Vec::new(),
            only_paths: BTreeMap::new(),
            areas: BTreeMap::new(),
            newer_stable: Vec::new(),
            info_versions: BTreeMap::new(),
            operations: operations
                .iter()
                .map(|(id, file, path)| Operation {
                    id: (*id).to_owned(),
                    method: "GET".to_owned(),
                    path: (*path).to_owned(),
                    file: (*file).to_owned(),
                    line: 1,
                })
                .collect(),
        }
    }

    /// The headings and base paths of `text`, in order.
    fn outline(text: &str) -> Vec<&str> {
        text.lines()
            .filter(|line| line.starts_with("### ") || line.starts_with('/'))
            .collect()
    }

    #[test]
    fn operations_are_grouped_by_the_start_of_their_path() {
        let spec = spec(&[
            (
                "Operations_List",
                MANAGED,
                "/providers/Contoso.Vault/operations",
            ),
            ("Vaults_List", MANAGED, &format!("{IN_SUBSCRIPTION}/vaults")),
            ("Skus_List", MANAGED, &format!("{IN_SUBSCRIPTION}/skus")),
            (
                "Vaults_Get",
                MANAGED,
                &format!("{IN_GROUP}/vaults/{{name}}"),
            ),
            (
                "Keys_Get",
                MANAGED,
                &format!("{IN_GROUP}/vaults/{{name}}/keys"),
            ),
            (
                "GetSecret",
                "specification/vault/data-plane/secrets.json",
                "/secrets",
            ),
        ]);

        let text = tables(&spec, &BTreeSet::new(), &[]);

        assert_eq!(
            outline(&text),
            [
                "### Data Plane",
                "### In a Resource Group",
                IN_GROUP,
                "### In a Subscription",
                IN_SUBSCRIPTION,
                "### Other Resource Manager Operations",
            ]
        );
        assert!(text.contains(&format!(
            "0 of 2 implemented. In these routes, `...` stands for:\n\n```text\n{IN_GROUP}\n```\n\n|  | Operation |\n"
        )), "{text}");
        assert!(
            text.contains("<br>`GET .../vaults/{name}/keys` |\n"),
            "{text}"
        );
        assert!(
            text.contains("<br>`GET /providers/Contoso.Vault/operations` |\n"),
            "{text}"
        );
    }

    #[test]
    fn each_area_that_the_pin_names_has_its_own_table() {
        let file = "openapi/v1.0/openapi.yaml";
        let mut spec = spec(&[
            ("places.List", file, "/places"),
            ("people.List", file, "/people"),
            ("people.Get", file, "/people/{id}"),
        ]);
        let paths = |paths: &[&str]| paths.iter().map(ToString::to_string).collect();
        spec.areas = BTreeMap::from([
            ("Places".to_owned(), paths(&["/places"])),
            (
                "Known People".to_owned(),
                paths(&["/people", "/people/{id}"]),
            ),
        ]);

        let text = tables(&spec, &BTreeSet::from(["people.Get"]), &[]);

        assert_eq!(outline(&text), ["### Known People", "### Places"]);
        assert!(
            text.contains("### Known People\n\n1 of 2 implemented.\n"),
            "{text}"
        );
        assert!(
            text.contains("| people.List<br>`GET /people` |\n"),
            "{text}"
        );
    }

    #[test]
    fn each_area_has_its_own_table() {
        let spec = spec(&[
            ("Runs_List", "specification/taskRuns/7.1/runs.json", "/runs"),
            ("Refs_List", "specification/git/7.1/git.json", "/refs"),
            ("Runs_Get", "specification/taskRuns/7.1/run.json", "/run"),
        ]);

        let text = tables(&spec, &BTreeSet::from(["Runs_Get"]), &[]);

        assert_eq!(outline(&text), ["### Git", "### Task Runs"]);
        assert!(text.contains("### Git\n\n0 of 1 implemented.\n"), "{text}");
        assert!(
            text.contains("### Task Runs\n\n1 of 2 implemented.\n"),
            "{text}"
        );
    }

    #[test]
    fn each_provider_has_its_own_base_path() {
        let other = "/subscriptions/{subscriptionId}/providers/Contoso.Lock";
        let spec = spec(&[
            ("Vaults_List", MANAGED, &format!("{IN_SUBSCRIPTION}/vaults")),
            ("Skus_List", MANAGED, &format!("{IN_SUBSCRIPTION}/skus")),
            ("Locks_List", MANAGED, &format!("{other}/locks")),
            ("Keys_List", MANAGED, &format!("{other}/keys")),
        ]);

        assert_eq!(
            outline(&tables(&spec, &BTreeSet::new(), &[])),
            [
                "### In a Subscription",
                other,
                "### In a Subscription",
                IN_SUBSCRIPTION,
            ]
        );
    }

    #[test]
    fn a_base_path_with_one_operation_is_written_in_full() {
        let path = format!("{IN_SUBSCRIPTION}/vaults");
        let spec = spec(&[
            ("Vaults_List", MANAGED, &path),
            ("Subscriptions_Get", MANAGED, SUBSCRIPTION),
        ]);

        let text = tables(&spec, &BTreeSet::new(), &[]);

        assert_eq!(outline(&text), ["### Resource Manager"]);
        assert!(text.contains(&format!("<br>`GET {path}` |\n")), "{text}");
        assert!(!text.contains("..."), "{text}");
    }

    #[test]
    fn implemented_operations_come_first_with_one_link_to_the_first_test() {
        let file = "specification/vault/data-plane/secrets.json";
        let spec = spec(&[
            ("A", file, "/a"),
            ("B", file, "/b"),
            ("C", file, "/c"),
            ("D", file, "/d"),
        ]);
        let marker = |operation: &str, test: &str| Marker {
            service: "vault".to_owned(),
            operation: operation.to_owned(),
            file: "crates/server/tests/vault.rs".to_owned(),
            line: 1,
            test: test.to_owned(),
        };
        let markers = [
            marker("B", "reads"),
            marker("B", "lists"),
            marker("D", "deletes"),
        ];

        let text = tables(&spec, &BTreeSet::from(["B", "D"]), &markers);

        let cells: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("<br>"))
            .filter_map(|line| line.split("](https:").next())
            .collect();
        assert_eq!(
            cells,
            [
                "| [✅](../../../crates/server/tests/vault.rs \"lists\") | [B",
                "| [✅](../../../crates/server/tests/vault.rs \"deletes\") | [D",
                "| ❌ | [A",
                "| ❌ | [C",
            ]
        );
    }

    #[test]
    fn a_long_route_breaks_before_a_segment() {
        let first = format!("/{}", "a".repeat(50));
        let second = format!("/{}", "b".repeat(40));
        assert_eq!(
            lines("GET", &format!("{first}{second}/")),
            [format!("GET {first}"), format!("{second}/")]
        );
        assert_eq!(lines("GET", "/"), ["GET /"]);
        assert_eq!(lines("POST", "/zones/"), ["POST /zones/"]);
        let whole = format!("/{}", "c".repeat(WIDTH));
        assert_eq!(lines("GET", &whole), [format!("GET {whole}")]);
    }
}
