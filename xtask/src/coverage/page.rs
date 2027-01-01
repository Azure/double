//! Writes the operations block of a service page and the coverage table of every pinned service.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt::Write;

use azure_double_service_registry::coverage::{
    COMPLETE, COMPLETE_BEFORE, END as COVERAGE_END, START as COVERAGE_START,
};

use super::pins::Pin;
use super::snapshot::{Spec, api_title};
use super::sources::Marker;

/// The comment before the generated table.
pub(crate) const START: &str = "<!-- operations:start -->";
/// The comment after the generated table.
pub(crate) const END: &str = "<!-- operations:end -->";

/// The page on GitHub of the repository of `spec` at its commit: `tree` for its folders, or the
/// start of the URL of a file for `blob`.
pub(super) fn on_github(spec: &Spec, view: &str) -> String {
    format!(
        "https://github.com/{}/{view}/{}",
        spec.repository, spec.commit
    )
}

/// The text between the markers: the summary sentence and the tables of the operations of `spec`.
/// `named` holds the operations that the service's routes name, and `markers` the service's
/// test markers. When the pinned files carry more than one API version, the sentence counts
/// each file's operations at its own version and names the surface that serves them. When the pin
/// counts by area, the sentence counts the listed operations, not all of the API's. The last
/// sentences name the APIs that the counts leave out and the last version at which the service was
/// complete, when it isn't now.
pub(crate) fn render(pin: &Pin, spec: &Spec, named: &BTreeSet<&str>, markers: &[Marker]) -> String {
    let (implemented, total) = counted(spec, named, None);
    let short = &spec.commit[..7];
    let repository = spec.repository.rsplit('/').next().unwrap_or_default();
    let source = format!("[{repository} at {short}]({})", on_github(spec, "tree"));
    let versions: BTreeSet<&str> = spec.files.iter().map(|file| spec.version(file)).collect();
    let mut text = if versions.len() > 1 {
        let parts: Vec<String> = spec
            .files
            .iter()
            .map(|file| {
                let (implemented, total) = counted(spec, named, Some(file));
                let name = file.rsplit('/').next().unwrap_or(file);
                let version = spec.version(file);
                format!(
                    "{implemented} of {total} operations of `{name}` at {version}{}",
                    Surface::of(file).map_or("", Surface::phrase)
                )
            })
            .collect();
        format!(
            "Azure Double implements {implemented} of {total} operations of {}, from {source}: {}.",
            pin.name,
            joined(&parts),
        )
    } else if !pin.areas.is_empty() {
        format!(
            "Azure Double implements {implemented} of the {total} listed operations of {} {}, from {source}.",
            pin.name, spec.api_version,
        )
    } else {
        // An area's folder doesn't say whether its file is a preview, so the sentence gives the
        // file's declared version there.
        let version = match versions.first() {
            Some(version) if !spec.info_versions.is_empty() => version,
            _ => spec.api_version.as_str(),
        };
        format!(
            "Azure Double implements {implemented} of {total} operations of {} {version}, from {source}.",
            pin.name,
        )
    };
    for sentence in outdated(spec)
        .chain(pin.uncounted())
        .chain(complete_before(pin, spec, named))
    {
        let _ = write!(text, " {sentence}");
    }
    text.push_str("\n\n");
    text.push_str(&super::operations::tables(spec, named, markers));
    text
}

/// A sentence for each file that the pin leaves out of a newer stable version of a pinned API.
fn outdated(spec: &Spec) -> impl Iterator<Item = String> {
    spec.newer_stable.iter().map(|file| {
        let name = file.rsplit('/').next().unwrap_or(file);
        let version = spec.version(file);
        format!("`{name}` at the newer stable version {version} isn't pinned.")
    })
}

/// Whether all of the service is implemented: every operation of every API it has, at the newest
/// stable version of each API at the pinned commit.
fn complete(pin: &Pin, spec: &Spec, named: &BTreeSet<&str>) -> bool {
    let (implemented, total) = counted(spec, named, None);
    total > 0 && implemented == total && spec.newer_stable.is_empty() && pin.uncounted().is_none()
}

/// The sentence that names the last version at which the service was complete, or `None` when it
/// is complete now or never was.
fn complete_before(pin: &Pin, spec: &Spec, named: &BTreeSet<&str>) -> Option<String> {
    pin.complete_as_of
        .as_ref()
        .filter(|_| !complete(pin, spec, named))
        .map(|version| format!("Complete as of API version {version}."))
}

/// How many operations of `spec` the service's routes name, and how many it has, in `file` or in
/// every file.
fn counted(spec: &Spec, named: &BTreeSet<&str>, file: Option<&str>) -> (usize, usize) {
    let mut implemented = 0;
    let mut total = 0;
    for operation in &spec.operations {
        if file.is_none_or(|file| operation.file == file) {
            total += 1;
            implemented += usize::from(named.contains(operation.id.as_str()));
        }
    }
    (implemented, total)
}

/// A row of the coverage table: a service, and the count of its operations in every pinned file.
pub(crate) struct Coverage {
    service: String,
    implemented: usize,
    total: usize,
    /// Each pinned file's API, with the count of its operations alone, then the sentences about
    /// newer stable versions, about the files counted in part, and about the APIs that no pinned
    /// file holds.
    apis: Vec<String>,
    /// Whether all of the service is implemented.
    complete: bool,
    /// The sentence that names the last version at which the service was complete, when it isn't
    /// now.
    complete_before: Option<String>,
}

impl Coverage {
    /// The icon for whether all, some, or none of the service is implemented, or all of it was at
    /// an earlier version.
    const fn icon(&self) -> &'static str {
        if self.complete {
            COMPLETE
        } else if self.complete_before.is_some() {
            COMPLETE_BEFORE
        } else if self.implemented == 0 {
            "❌"
        } else {
            "🟡"
        }
    }

    /// Orders the row with the larger implemented share first. A row without operations has a
    /// share of zero.
    fn by_share(&self, other: &Self) -> Ordering {
        (other.implemented * self.total.max(1)).cmp(&(self.implemented * other.total.max(1)))
    }
}

/// The coverage table's row for one pinned service.
pub(crate) fn coverage_row(pin: &Pin, spec: &Spec, named: &BTreeSet<&str>) -> Coverage {
    let (implemented, total) = counted(spec, named, None);
    let apis = spec
        .files
        .iter()
        .map(|file| {
            let (implemented, total) = counted(spec, named, Some(file));
            format!(
                "[{}]({}/{file}) {}{}: {implemented} of {total}",
                api_title(file).unwrap_or_else(|| pin.name.clone()),
                on_github(spec, "blob"),
                spec.version(file),
                Surface::of(file).map_or("", Surface::label),
            )
        })
        .chain(outdated(spec))
        .chain(pin.uncounted())
        .collect();
    Coverage {
        service: format!("[{}](services/{}/README.md)", pin.service, pin.short),
        implemented,
        total,
        apis,
        complete: complete(pin, spec, named),
        complete_before: complete_before(pin, spec, named),
    }
}

/// The text between the coverage markers: the table with `rows`, the most implemented first.
pub(crate) fn coverage(mut rows: Vec<Coverage>) -> String {
    rows.sort_by(Coverage::by_share);
    crate::pages::table(
        ["", "Service", "Implemented operations", "By API"],
        rows.into_iter().map(|row| {
            let count = format!("{} of {}", row.implemented, row.total);
            [
                row.icon().to_owned(),
                row.service,
                row.complete_before
                    .map_or_else(|| count.clone(), |note| format!("{count}<br>{note}")),
                row.apis.join("<br>"),
            ]
        }),
    )
}

/// The surface that serves the operations of a specification file.
#[derive(Clone, Copy)]
pub(super) enum Surface {
    ResourceManager,
    DataPlane,
}

impl Surface {
    /// The surface of `file`, from its path, or none when the path names neither.
    pub(super) fn of(file: &str) -> Option<Self> {
        if file.contains("/resource-manager/") {
            Some(Self::ResourceManager)
        } else if file.contains("/data-plane/") {
            Some(Self::DataPlane)
        } else {
            None
        }
    }

    /// The surface as it follows an API's version in the coverage table.
    const fn label(self) -> &'static str {
        match self {
            Self::ResourceManager => " (Resource Manager)",
            Self::DataPlane => " (data plane)",
        }
    }

    /// The surface as a phrase that follows a file's version.
    const fn phrase(self) -> &'static str {
        match self {
            Self::ResourceManager => " through the Resource Manager",
            Self::DataPlane => " on the data plane",
        }
    }
}

/// `parts` joined as an English list: `a and b`, or `a, b, and c`.
pub(super) fn joined(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// The page with `block` between its markers, or `None` when the page lacks either marker.
pub(crate) fn replace(page: &str, block: &str) -> Option<String> {
    crate::pages::between(page, START, END, block)
}

/// The title of the section that holds the operations table of `pin`'s service page.
pub(crate) fn section(pin: &Pin) -> String {
    let service = pin.service.strip_prefix("Azure ").unwrap_or(&pin.service);
    format!("Full {service} Operation Reference")
}

/// Whether the last heading of `page` before its [`START`] marker is a level-2 heading titled
/// `section`. A page without the marker has no table outside its section.
pub(crate) fn in_section(page: &str, section: &str) -> bool {
    let Some((before, _)) = page.split_once(START) else {
        return true;
    };
    let marker = before.matches('\n').count() + 1;
    azure_double_markdown::headings(page)
        .into_iter()
        .filter(|heading| heading.line < marker)
        .max_by_key(|heading| heading.line)
        .is_some_and(|heading| heading.level == 2 && heading.title == section)
}

/// The page with `block` between its coverage markers, or `None` when it lacks either marker.
pub(crate) fn replace_coverage(page: &str, block: &str) -> Option<String> {
    crate::pages::between(page, COVERAGE_START, COVERAGE_END, block)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::snapshot::Operation;
    use super::*;

    /// A specification whose file has the newer stable version `newest`, unless that is its own.
    fn spec(newest: &str) -> Spec {
        let operation = |id: &str, method: &str, line| Operation {
            id: id.to_owned(),
            method: method.to_owned(),
            path: "/secrets/{name}".to_owned(),
            file: "specification/vault/stable/7.5/secrets.json".to_owned(),
            line,
        };
        Spec {
            short: "vault".to_owned(),
            repository: azure_double_service_registry::SPECS.to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "7.5".to_owned(),
            files: vec!["specification/vault/stable/7.5/secrets.json".to_owned()],
            only_paths: BTreeMap::new(),
            areas: BTreeMap::new(),
            newer_stable: (newest != "7.5")
                .then(|| format!("specification/vault/stable/{newest}/secrets.json"))
                .into_iter()
                .collect(),
            info_versions: BTreeMap::new(),
            operations: vec![
                operation("SetSecret", "PUT", 5),
                operation("GetSecret", "GET", 8),
            ],
        }
    }

    fn pin() -> Pin {
        Pin {
            short: "vault".to_owned(),
            service: "Vault".to_owned(),
            name: "Vault secrets".to_owned(),
            repository: azure_double_service_registry::SPECS.to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "7.5".to_owned(),
            files: Vec::new(),
            only_paths: BTreeMap::new(),
            areas: BTreeMap::new(),
            optional_version: Vec::new(),
            endpoint_paths: Vec::new(),
            unpinned: Some(Vec::new()),
            complete_as_of: None,
            owns: Vec::new(),
        }
    }

    fn marker(operation: &str, file: &str, test: &str) -> Marker {
        Marker {
            service: "vault".to_owned(),
            operation: operation.to_owned(),
            file: file.to_owned(),
            line: 1,
            test: test.to_owned(),
        }
    }

    fn row(service: &str, implemented: usize, total: usize) -> Coverage {
        Coverage {
            service: service.to_owned(),
            implemented,
            total,
            apis: vec!["Secrets".to_owned()],
            complete: total > 0 && implemented == total,
            complete_before: None,
        }
    }

    #[test]
    fn the_coverage_table_starts_with_the_most_implemented_service() {
        let text = coverage(vec![
            row("none", 0, 3),
            row("a fifth", 2, 10),
            row("none, later", 0, 9),
            row("half", 1, 2),
            row("all", 4, 4),
        ]);

        let rows: Vec<&str> = text.lines().skip(2).collect();
        assert_eq!(
            rows,
            [
                "| ✅ | all | 4 of 4 | Secrets |",
                "| 🟡 | half | 1 of 2 | Secrets |",
                "| 🟡 | a fifth | 2 of 10 | Secrets |",
                "| ❌ | none | 0 of 3 | Secrets |",
                "| ❌ | none, later | 0 of 9 | Secrets |",
            ]
        );
    }

    #[test]
    fn a_service_without_operations_sorts_as_not_implemented() {
        let text = coverage(vec![
            row("none", 0, 1),
            row("empty", 0, 0),
            row("all", 1, 1),
        ]);

        let rows: Vec<&str> = text.lines().skip(2).collect();
        assert_eq!(
            rows,
            [
                "| ✅ | all | 1 of 1 | Secrets |",
                "| ❌ | none | 0 of 1 | Secrets |",
                "| ❌ | empty | 0 of 0 | Secrets |",
            ]
        );
    }

    #[test]
    fn a_complete_count_is_partial_until_the_pin_says_it_holds_every_api() {
        let named = BTreeSet::from(["SetSecret", "GetSecret"]);
        let row = |unpinned: Option<&[&str]>| {
            let mut pin = pin();
            pin.unpinned = unpinned.map(|names| names.iter().map(ToString::to_string).collect());
            let row = coverage_row(&pin, &spec("7.5"), &named);
            (row.icon(), row.apis[1..].join(" "))
        };

        assert_eq!(row(Some(&[])), ("✅", String::new()));
        assert_eq!(
            row(Some(&["Keys", "Certificates"])),
            (
                "🟡",
                "More APIs have no pinned specification and aren't counted: Keys, Certificates."
                    .to_owned()
            )
        );
        assert_eq!(
            row(None),
            (
                "🟡",
                "The service may have more APIs, which aren't counted.".to_owned()
            )
        );
    }

    #[test]
    fn a_complete_count_is_partial_while_the_pin_counts_part_of_a_file() {
        let named = BTreeSet::from(["SetSecret", "GetSecret"]);
        let mut pin = pin();
        pin.only_paths = BTreeMap::from([(
            "specification/vault/stable/7.5/secrets.json".to_owned(),
            vec!["/secrets".to_owned()],
        )]);
        let left_out = "Only the operations of `secrets.json` under `/secrets` are counted.";

        let row = coverage_row(&pin, &spec("7.5"), &named);

        assert_eq!(row.icon(), "🟡");
        assert_eq!(row.apis[1..], [left_out]);
        let text = render(&pin, &spec("7.5"), &named, &[]);
        assert!(text.contains(&format!(" {left_out}\n")), "{text}");
    }

    #[test]
    fn a_pin_that_counts_by_area_says_which_areas_and_never_shows_the_service_complete() {
        let named = BTreeSet::from(["SetSecret", "GetSecret"]);
        let mut pin = pin();
        pin.areas = BTreeMap::from([
            ("Secrets".to_owned(), vec!["/secrets/{name}".to_owned()]),
            ("Keys".to_owned(), vec!["/keys".to_owned()]),
        ]);
        let mut spec = spec("7.5");
        spec.files = vec!["openapi/v1.0/openapi.yaml".to_owned()];
        for operation in &mut spec.operations {
            operation.file.clone_from(&spec.files[0]);
        }
        let covers = "The list has selected operations from these areas: Keys, Secrets. The other operations of Vault secrets, including the rest of these areas, aren't listed or counted.";

        let row = coverage_row(&pin, &spec, &named);

        assert_eq!(row.icon(), "🟡");
        assert!(
            row.apis[0].starts_with("[Vault secrets](") && row.apis[0].ends_with(" v1.0: 2 of 2"),
            "{:?}",
            row.apis
        );
        assert_eq!(row.apis[1..], [covers]);
        let text = render(&pin, &spec, &named, &[]);
        assert!(
            text.starts_with(
                "Azure Double implements 2 of the 2 listed operations of Vault secrets"
            ),
            "{text}"
        );
        assert!(text.contains(&format!(" {covers}\n")), "{text}");
    }

    #[test]
    fn a_complete_count_is_partial_while_a_newer_stable_version_exists() {
        let named = BTreeSet::from(["SetSecret", "GetSecret"]);

        let row = coverage_row(&pin(), &spec("7.6"), &named);

        assert_eq!(row.icon(), "🟡");
        assert_eq!(
            row.apis[1..],
            ["`secrets.json` at the newer stable version 7.6 isn't pinned."]
        );
    }

    #[test]
    fn a_service_that_was_complete_names_the_version_until_it_is_complete_again() {
        let all = BTreeSet::from(["SetSecret", "GetSecret"]);
        let mut pin = pin();
        pin.complete_as_of = Some("7.4".to_owned());
        let shown = |pin: &Pin, newest: &str, named: &BTreeSet<&str>| {
            let spec = spec(newest);
            let page = render(pin, &spec, named, &[]);
            let table = coverage(vec![coverage_row(pin, &spec, named)]);
            let row = table.lines().nth(2).expect("a row").to_owned();
            let cells: Vec<String> = row.split(" | ").map(str::to_owned).collect();
            (
                cells[0].clone(),
                cells[2].clone(),
                page.contains(" Complete as of API version 7.4.\n"),
            )
        };
        let before = |count: &str| {
            (
                "| 🚧".to_owned(),
                format!("{count}<br>Complete as of API version 7.4."),
                true,
            )
        };

        assert_eq!(shown(&pin, "7.6", &all), before("2 of 2"));
        assert_eq!(
            shown(&pin, "7.5", &BTreeSet::from(["GetSecret"])),
            before("1 of 2")
        );
        assert_eq!(shown(&pin, "7.5", &BTreeSet::new()), before("0 of 2"));
        assert_eq!(
            shown(&pin, "7.5", &all),
            ("| ✅".to_owned(), "2 of 2".to_owned(), false)
        );

        pin.unpinned = None;
        assert_eq!(shown(&pin, "7.5", &all), before("2 of 2"));
    }

    /// No route may name an ID that several pinned files define, so its operations stay in the
    /// total and out of the implemented count.
    #[test]
    fn an_operation_id_in_two_files_keeps_the_service_partial() {
        let mut spec = spec("7.5");
        let mut other = spec.operations[0].clone();
        other.file = "specification/vault/stable/7.5/other.json".to_owned();
        spec.files.push(other.file.clone());
        spec.operations.push(other);

        let row = coverage_row(&pin(), &spec, &BTreeSet::from(["GetSecret"]));

        assert_eq!((row.icon(), row.implemented, row.total), ("🟡", 1, 3));
    }

    #[test]
    fn the_block_lists_each_operation_with_its_status_and_tests() {
        let named = BTreeSet::from(["SetSecret"]);
        let markers = [marker(
            "SetSecret",
            "crates/server/tests/vault.rs",
            "sets_a_secret",
        )];

        let text = render(&pin(), &spec("7.5"), &named, &markers);

        assert_eq!(
            text,
            "Azure Double implements 1 of 2 operations of Vault secrets 7.5, from [azure-rest-api-specs at 0123456](https://github.com/Azure/azure-rest-api-specs/tree/0123456789abcdef0123456789abcdef01234567).\n\
             \n\
             ✅ Implemented; the icon links to a test. ❌ Not implemented.\n\
             \n\
             ### Other Operations\n\
             \n\
             1 of 2 implemented.\n\
             \n\
             |  | Operation |\n\
             |---|---|\n\
             | [✅](../../../crates/server/tests/vault.rs \"sets_a_secret\") | [SetSecret](https://github.com/Azure/azure-rest-api-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json#L5)<br>`PUT /secrets/{name}` |\n\
             | ❌ | [GetSecret](https://github.com/Azure/azure-rest-api-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json#L8)<br>`GET /secrets/{name}` |\n"
        );
    }

    #[test]
    fn every_link_goes_to_the_pins_repository() {
        let mut spec = spec("7.5");
        spec.repository = "Contoso/vault-specs".to_owned();
        let named = BTreeSet::from(["SetSecret"]);

        let page = render(&pin(), &spec, &named, &[]);
        let table = coverage(vec![coverage_row(&pin(), &spec, &named)]);

        assert!(
            page.contains(
                "[vault-specs at 0123456](https://github.com/Contoso/vault-specs/tree/0123456789abcdef0123456789abcdef01234567)"
            ),
            "{page}"
        );
        let file = "](https://github.com/Contoso/vault-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json";
        assert!(page.contains(&format!("[GetSecret{file}#L8)")), "{page}");
        assert!(table.contains(&format!("[Vault{file})")), "{table}");
        assert!(!(page + &table).contains("azure-rest-api-specs"));
    }

    #[test]
    fn files_at_two_versions_are_counted_at_each_version_and_surface() {
        let mut spec = spec("7.5");
        let secrets = "specification/vault/data-plane/stable/7.5/secrets.json";
        let vaults = "specification/vault/resource-manager/stable/2026-05-15/vaults.json";
        spec.files = vec![secrets.to_owned(), vaults.to_owned()];
        for operation in &mut spec.operations {
            operation.file = secrets.to_owned();
        }
        spec.operations.push(Operation {
            id: "Vaults_Get".to_owned(),
            method: "GET".to_owned(),
            path: "/vaults/{name}".to_owned(),
            file: vaults.to_owned(),
            line: 3,
        });
        let named = BTreeSet::from(["SetSecret", "Vaults_Get"]);

        let text = render(&pin(), &spec, &named, &[]);

        assert!(
            text.starts_with(
                "Azure Double implements 2 of 3 operations of Vault secrets, from [azure-rest-api-specs at 0123456](https://github.com/Azure/azure-rest-api-specs/tree/0123456789abcdef0123456789abcdef01234567): 1 of 2 operations of `secrets.json` at 7.5 on the data plane and 1 of 1 operations of `vaults.json` at 2026-05-15 through the Resource Manager.\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_single_area_file_is_named_at_its_declared_version() {
        let file = "specification/git/7.2/git.json";
        let mut pin = pin();
        pin.name = "Git".to_owned();
        pin.api_version = "7.2".to_owned();
        let mut spec = spec("7.5");
        spec.repository = "Contoso/specs".to_owned();
        spec.api_version = "7.2".to_owned();
        spec.files = vec![file.to_owned()];
        spec.info_versions = BTreeMap::from([(file.to_owned(), "7.2-preview".to_owned())]);
        for operation in &mut spec.operations {
            operation.file = file.to_owned();
        }

        let text = render(&pin, &spec, &BTreeSet::new(), &[]);

        assert!(
            text.starts_with(
                "Azure Double implements 0 of 2 operations of Git 7.2-preview, from [specs at 0123456](https://github.com/Contoso/specs/tree/0123456789abcdef0123456789abcdef01234567).\n"
            ),
            "{text}"
        );
        assert!(
            coverage_row(&pin, &spec, &BTreeSet::new()).apis[0].ends_with(" 7.2-preview: 0 of 2"),
        );
    }

    #[test]
    fn a_newer_stable_version_is_noted() {
        let text = render(&pin(), &spec("2026-04-01"), &BTreeSet::new(), &[]);

        assert!(
            text.contains(
                "/tree/0123456789abcdef0123456789abcdef01234567). `secrets.json` at the newer stable version 2026-04-01 isn't pinned.\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_preview_pin_in_an_area_folder_shows_its_own_version_and_a_stable_sibling() {
        let mut pin = pin();
        pin.service = "Git".to_owned();
        pin.short = "git".to_owned();
        pin.repository = "Contoso/specs".to_owned();
        pin.api_version = "7.2-preview".to_owned();
        pin.files = vec!["specification/git/7.2/git.json".to_owned()];
        let fetch = |url: &str| -> Result<String, String> {
            Ok(match url {
                "https://raw.githubusercontent.com/Contoso/specs/0123456789abcdef0123456789abcdef01234567/specification/git/7.2/git.json" => {
                    "{\"info\": {\"version\": \"7.2-preview\"}, \"paths\": {\"/repositories\": {\"get\": {\n\"operationId\": \"Repositories_List\"}}}}"
                }
                "https://raw.githubusercontent.com/Contoso/specs/0123456789abcdef0123456789abcdef01234567/specification/git/7.2/policy.json" => {
                    r#"{"info": {"version": "7.2"}}"#
                }
                "https://api.github.com/repos/Contoso/specs/contents/specification/git?ref=0123456789abcdef0123456789abcdef01234567" => {
                    r#"[{"name":"7.1","type":"dir"},{"name":"7.2","type":"dir"}]"#
                }
                "https://api.github.com/repos/Contoso/specs/contents/specification/git/7.2?ref=0123456789abcdef0123456789abcdef01234567" => {
                    r#"[{"name":"git.json","type":"file"},{"name":"policy.json","type":"file"}]"#
                }
                other => return Err(format!("unexpected {other}")),
            }
            .to_owned())
        };
        let read = super::super::snapshot::refresh(std::slice::from_ref(&pin), &fetch).unwrap();
        let specs =
            super::super::snapshot::from_text(&super::super::snapshot::to_text(&read)).unwrap();

        let row = coverage_row(&pin, &specs[0], &BTreeSet::new());

        assert_eq!(
            row.apis,
            [
                "[Git](https://github.com/Contoso/specs/blob/0123456789abcdef0123456789abcdef01234567/specification/git/7.2/git.json) 7.2-preview: 0 of 1",
                "`policy.json` at the newer stable version 7.2 isn't pinned.",
            ]
        );
    }

    #[test]
    fn the_block_replaces_only_the_text_between_the_markers() {
        let page = "# Vault\n\n<!-- operations:start -->\nold\n<!-- operations:end -->\n\nAfter.\n";

        assert_eq!(
            replace(page, "new\n").unwrap(),
            "# Vault\n\n<!-- operations:start -->\nnew\n<!-- operations:end -->\n\nAfter.\n"
        );
        assert_eq!(replace("# Vault\n", "new\n"), None);
    }
}
