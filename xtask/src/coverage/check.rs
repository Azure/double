//! Checks the routes and the test markers against the pins and the operations snapshot.

use super::pins::Pin;
use super::snapshot::{Operation, Spec, in_area};
use super::sources::{MARKER, Marker, NamedRoute};

/// The service registry, relative to the workspace root.
pub(crate) const REGISTRY: &str = "docs/services/services.yaml";
/// The operations snapshot, relative to the workspace root.
pub(crate) const SNAPSHOT: &str = "docs/services/specs.json";

/// The group in `endpoint_paths` that stands for every group without its own path.
const EVERY_OTHER: &str = "*";

/// The findings about the snapshot, the routes, and the markers.
pub(crate) fn findings(
    pins: &[Pin],
    specs: &[Spec],
    routes: &[NamedRoute],
    markers: &[Marker],
) -> Vec<String> {
    let mut findings = snapshot_findings(pins, specs);
    for pin in pins {
        let spec = specs.iter().find(|spec| spec.matches(pin));
        for id in &pin.optional_version {
            let defined = spec.is_none_or(|spec| {
                spec.operations.iter().any(|operation| {
                    operation.id == *id && final_capture(without_query(&operation.path))
                })
            });
            if !defined {
                findings.push(format!(
                    "The spec pin of {} lists {id} in `optional_version`, but the pinned files don't define {id} with a path that ends in a capture.",
                    pin.short
                ));
            }
        }
        for (name, _) in &pin.endpoint_paths {
            let used = spec.is_none_or(|spec| {
                spec.operations.iter().any(|operation| {
                    endpoint_path(pin, operation).is_some_and(|(given, _)| given == name)
                })
            });
            if !used && name == EVERY_OTHER {
                findings.push(format!(
                    "The spec pin of {} has the group `{EVERY_OTHER}` in `endpoint_paths`, but every operation in the pinned files has a group with its own path.",
                    pin.short
                ));
            } else if !used {
                findings.push(format!(
                    "The spec pin of {} gives {name} an endpoint path in `endpoint_paths`, but no operation in the pinned files has an ID that starts with `{name}_`.",
                    pin.short
                ));
            }
        }
    }
    let mut uncovered: Vec<(&str, &str)> = Vec::new();
    for route in routes {
        let owners: Vec<&Pin> = pins
            .iter()
            .filter(|pin| pin.contains(&route.file))
            .collect();
        let pin = match owners[..] {
            [pin] => pin,
            [] => {
                findings.push(format!(
                    "{}:{} names the operation {}, but no service with a spec pin in {REGISTRY} contains the file. Pin the service's specification, set `operation: None` in a `Route`, or leave `operation` out of a `#[route]`.",
                    route.file, route.line, route.operation
                ));
                continue;
            }
            _ => {
                let shorts: Vec<&str> = owners.iter().map(|pin| pin.short.as_str()).collect();
                findings.push(format!(
                    "{}:{} names the operation {}, but the services {} with spec pins in {REGISTRY} all contain the file. Give the file to one of them.",
                    route.file,
                    route.line,
                    route.operation,
                    shorts.join(" and ")
                ));
                continue;
            }
        };
        if let Some(spec) = specs.iter().find(|spec| spec.matches(pin)) {
            findings.extend(against_spec(pin, spec, route));
        }
        let covered = markers
            .iter()
            .any(|marker| marker.service == pin.short && marker.operation == route.operation);
        if !covered && !uncovered.contains(&(pin.short.as_str(), route.operation.as_str())) {
            uncovered.push((&pin.short, &route.operation));
            findings.push(format!(
                "{}:{} names the operation {op}, but no test has a `{MARKER} {} {op}` marker. Mark the HTTP test that sends it.",
                route.file, route.line, pin.short, op = route.operation
            ));
        }
    }
    for marker in markers {
        let at = format!("{}:{}", marker.file, marker.line);
        let Some(pin) = pins.iter().find(|pin| pin.short == marker.service) else {
            findings.push(format!(
                "{at} has a `{MARKER}` marker for {}, which has no spec pin in {REGISTRY}. Use a pinned service's short name.",
                marker.service
            ));
            continue;
        };
        let named = routes
            .iter()
            .any(|route| route.operation == marker.operation && pin.contains(&route.file));
        if !named {
            findings.push(format!(
                "{at} has a `{MARKER} {} {}` marker, but no route of {} names that operation. Write one marker per operation, with the ID that its route names.",
                marker.service, marker.operation, marker.service
            ));
        }
    }
    findings
}

/// The findings about the snapshot: each pin needs exactly one entry, read at the pin's commit,
/// version, files, and paths, whose operations come from those files; each path that the pin selects
/// needs an operation; and each entry needs a pin.
fn snapshot_findings(pins: &[Pin], specs: &[Spec]) -> Vec<String> {
    let refresh = "Run `cargo xtask coverage --refresh`.";
    let mut findings = Vec::new();
    for pin in pins {
        let entries: Vec<&Spec> = specs
            .iter()
            .filter(|spec| spec.short == pin.short)
            .collect();
        match entries[..] {
            [] => findings.push(format!(
                "{SNAPSHOT} has no entry for the spec pin of {} in {REGISTRY}. {refresh}",
                pin.short
            )),
            [spec] if !spec.matches(pin) => findings.push(format!(
                "{SNAPSHOT} doesn't match the spec pin of {} in {REGISTRY}. {refresh}",
                pin.short
            )),
            [spec] => {
                for file in &pin.files {
                    if in_area(file) && !spec.info_versions.contains_key(file) {
                        findings.push(format!(
                            "{SNAPSHOT} has no `info_versions` entry for {file} of {}, which sits in an area's version folder. {refresh}",
                            pin.short
                        ));
                    }
                }
                for operation in &spec.operations {
                    if !pin.files.contains(&operation.file) {
                        findings.push(format!(
                            "{SNAPSHOT} gives the operation {} of {} from {}, which the spec pin of {} doesn't list. {refresh}",
                            operation.id, pin.short, operation.file, pin.short
                        ));
                    } else if !pin.counts(&operation.file, &operation.path) {
                        findings.push(format!(
                            "{SNAPSHOT} gives the operation {} of {} at `{}`, a path that the spec pin of {} doesn't count. {refresh}",
                            operation.id, pin.short, operation.path, pin.short
                        ));
                    }
                }
                for (area, path) in pin.empty_areas(&spec.operations) {
                    findings.push(format!(
                        "{SNAPSHOT} has no operation of {} at `{path}`, which the spec pin lists in `areas` under {area}. {refresh}",
                        pin.short
                    ));
                }
                for file in &pin.files {
                    for only in pin.empty_only_paths(file, &spec.operations) {
                        findings.push(format!(
                            "{SNAPSHOT} has no operation of {} under `{only}` from {file}, which the spec pin lists in `only_paths`. {refresh}",
                            pin.short
                        ));
                    }
                }
            }
            _ => findings.push(format!(
                "{SNAPSHOT} has {} entries for {}, but it holds one for each spec pin. {refresh}",
                entries.len(),
                pin.short
            )),
        }
    }
    for spec in specs {
        if !pins.iter().any(|pin| pin.short == spec.short) {
            findings.push(format!(
                "{SNAPSHOT} holds {}, which has no spec pin in {REGISTRY}. {refresh}",
                spec.short
            ));
        }
    }
    findings
}

/// The finding when the pinned specification doesn't define the route's operation, defines it in
/// more than one file, or defines it with another method or path.
fn against_spec(pin: &Pin, spec: &Spec, route: &NamedRoute) -> Option<String> {
    let at = format!("{}:{}", route.file, route.line);
    let Some(operation) = spec
        .operations
        .iter()
        .find(|operation| operation.id == route.operation)
    else {
        let left_out = if !pin.areas.is_empty() {
            " The pin's `areas` may leave it out."
        } else if !pin.only_paths.is_empty() {
            " The pin's `only_paths` may leave it out."
        } else {
            ""
        };
        return Some(format!(
            "{at} names the operation {}, which {} {} at {} doesn't define. Use an operationId from the pinned files.{left_out}",
            route.operation,
            pin.name,
            pin.api_version,
            &pin.commit[..7]
        ));
    };
    // The counts are for each file, and an ID alone doesn't say which file's operation it is.
    let files: Vec<String> = spec
        .operations
        .iter()
        .filter(|other| other.id == operation.id)
        .map(|other| format!("`{}`", other.file))
        .collect();
    if files.len() > 1 {
        return Some(format!(
            "{at} names the operation {}, which the pinned files {} all define, so the check can't tell which one the route answers. Set `operation: None` in a `Route`, or leave `operation` out of a `#[route]`.",
            route.operation,
            files.join(" and ")
        ));
    }
    let (Some(method), Some(path)) = (&route.method, &route.path) else {
        return Some(format!(
            "{at} names the operation {}, but the check can't read its method or its path, so it can't compare them with the specification. Write the path as a string, and the method as `Method::<NAME>` in a `Route` or as `<NAME>` in a `#[route]`.",
            route.operation
        ));
    };
    if path.contains('?') {
        return Some(format!(
            "{at} has the path template `{path}`, but the server matches only the URI path. Remove the query from the template."
        ));
    }
    // Only the operation's own path may lose its final capture, not the endpoint path's.
    let optional = pin.optional_version.contains(&operation.id)
        && final_capture(without_query(&operation.path));
    let sent = Operation {
        path: sent_path(pin, operation),
        ..operation.clone()
    };
    (!answers(method, path, route.any_case, optional, &sent)).then(|| {
        let sends = if sent.path == operation.path {
            String::new()
        } else {
            format!(", which a request sends as `{} {}`", sent.method, sent.path)
        };
        format!(
            "{at} answers `{method} {path}`, but the pinned specification defines {} as `{} {}`{sends}. Name the operation the route answers.",
            operation.id, operation.method, operation.path
        )
    })
}

/// The path a request sends for `operation`: its specification path without the query, after
/// the endpoint path that `pin` gives the operation's group. An empty or `/` specification path
/// sends the endpoint path alone.
fn sent_path(pin: &Pin, operation: &Operation) -> String {
    let rest = without_query(&operation.path);
    let endpoint = endpoint_path(pin, operation).map_or("", |(_, path)| path.as_str());
    match rest {
        "" | "/" if endpoint.is_empty() => "/".to_owned(),
        "" | "/" => endpoint.to_owned(),
        _ => format!("{endpoint}{rest}"),
    }
}

/// The item of the pin's `endpoint_paths` that applies to `operation`: its group's own, or else the
/// one for every other group.
fn endpoint_path<'p>(pin: &'p Pin, operation: &Operation) -> Option<&'p (String, String)> {
    let given = |name: &str| pin.endpoint_paths.iter().find(|(group, _)| group == name);
    given(group(&operation.id)).or_else(|| given(EVERY_OTHER))
}

/// `path` without its query.
fn without_query(path: &str) -> &str {
    path.split('?').next().unwrap_or_default()
}

/// The group of the operation `id`, the text before its first `_`.
fn group(id: &str) -> &str {
    id.split('_').next().unwrap_or_default()
}

/// Whether a route with `method` and `path` answers `operation`. Each segment's literal text must
/// match, and `fold` compares it without regard to ASCII case; a `{capture}` matches a capture at
/// the same place whatever its name. A specification can write quotes around a capture, as in
/// `(appId='{appId}')`. The route can write them too, or leave them for its capture to hold. When
/// `optional` is set, a route may also leave out the final capture of the specification path, or
/// leave it empty with a trailing `/`.
pub(crate) fn answers(
    method: &str,
    path: &str,
    fold: bool,
    optional: bool,
    operation: &Operation,
) -> bool {
    if !method.eq_ignore_ascii_case(&operation.method) {
        return false;
    }
    let route = segments(path, fold);
    let unquoted = operation.path.replace("'{", "{").replace("}'", "}");
    [operation.path.as_str(), &unquoted].iter().any(|path| {
        let spec = segments(path, fold);
        if route == spec {
            return true;
        }
        let latest = &spec[..spec.len() - 1];
        optional
            && final_capture(&operation.path)
            && (route == latest
                || (route.len() == spec.len()
                    && route[..latest.len()] == *latest
                    && route.last().is_some_and(String::is_empty)))
    })
}

/// Whether the last segment of `path` is one whole capture, such as `{secret-version}`.
fn final_capture(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|last| {
        last.starts_with('{') && last.ends_with('}') && last.matches('{').count() == 1
    })
}

/// The segments of `path`, with each `{capture}` written as `{}` and, when `fold` is set, the
/// literal text in lowercase.
pub(super) fn segments(path: &str, fold: bool) -> Vec<String> {
    path.split('/')
        .map(|segment| {
            let mut normal = String::new();
            let mut capture = false;
            for char in segment.chars() {
                match char {
                    '{' => {
                        capture = true;
                        normal.push_str("{}");
                    }
                    '}' if capture => capture = false,
                    _ if capture => {}
                    _ if fold => normal.push(char.to_ascii_lowercase()),
                    _ => normal.push(char),
                }
            }
            normal
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const FILE: &str = "specification/stable/2022-12-01/subscriptions.json";

    fn pin(short: &str) -> Pin {
        Pin {
            short: short.to_owned(),
            service: short.to_owned(),
            name: format!("{short} spec"),
            repository: azure_double_service_registry::SPECS.to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "2022-12-01".to_owned(),
            files: vec![FILE.to_owned()],
            only_paths: BTreeMap::new(),
            areas: BTreeMap::new(),
            optional_version: Vec::new(),
            endpoint_paths: Vec::new(),
            unpinned: Some(Vec::new()),
            complete_as_of: None,
            owns: vec![format!("crates/{short}/**")],
        }
    }

    fn operation(id: &str, file: &str) -> Operation {
        Operation {
            id: id.to_owned(),
            method: "GET".to_owned(),
            path: "/subscriptions".to_owned(),
            file: file.to_owned(),
            line: 1,
        }
    }

    fn defined(id: &str, method: &str, path: &str) -> Operation {
        Operation {
            method: method.to_owned(),
            path: path.to_owned(),
            ..operation(id, FILE)
        }
    }

    fn route(operation: &str, method: &str, path: &str, file: &str) -> NamedRoute {
        NamedRoute {
            operation: operation.to_owned(),
            method: Some(method.to_owned()),
            path: Some(path.to_owned()),
            any_case: true,
            resource_manager: true,
            file: file.to_owned(),
            line: 3,
        }
    }

    fn marker(service: &str, operation: &str) -> Marker {
        Marker {
            service: service.to_owned(),
            operation: operation.to_owned(),
            file: "crates/server/tests/t.rs".to_owned(),
            line: 9,
            test: "sends_it".to_owned(),
        }
    }

    /// A marker for each operation of `routes`, in their services, so that only the routes
    /// themselves can fail.
    fn markers_for(short: &str, routes: &[NamedRoute]) -> Vec<Marker> {
        routes
            .iter()
            .map(|route| marker(short, &route.operation))
            .collect()
    }

    fn subscriptions() -> Spec {
        Spec {
            operations: vec![
                defined("Subscriptions_List", "GET", "/subscriptions"),
                defined(
                    "Subscriptions_Get",
                    "GET",
                    "/subscriptions/{subscriptionId}",
                ),
            ],
            ..spec("arm")
        }
    }

    fn secrets() -> Spec {
        Spec {
            operations: vec![
                defined(
                    "GetSecret",
                    "GET",
                    "/secrets/{secret-name}/{secret-version}",
                ),
                defined(
                    "UpdateSecret",
                    "PATCH",
                    "/secrets/{secret-name}/{secret-version}",
                ),
            ],
            ..spec("vault")
        }
    }

    fn spec(short: &str) -> Spec {
        Spec {
            short: short.to_owned(),
            repository: azure_double_service_registry::SPECS.to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "2022-12-01".to_owned(),
            files: vec![FILE.to_owned()],
            only_paths: BTreeMap::new(),
            areas: BTreeMap::new(),
            newer_stable: Vec::new(),
            info_versions: BTreeMap::new(),
            operations: vec![operation("Subscriptions_List", FILE)],
        }
    }

    #[test]
    fn one_matching_entry_for_each_pin_passes() {
        assert_eq!(
            findings(
                &[pin("arm"), pin("vault")],
                &[spec("arm"), spec("vault")],
                &[],
                &[]
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_snapshot_for_another_pin_is_stale() {
        let mut moved = pin("arm");
        moved.api_version = "2026-04-01".to_owned();

        assert_eq!(
            findings(&[moved], &[spec("arm")], &[], &[]),
            [
                "docs/services/specs.json doesn't match the spec pin of arm in docs/services/services.yaml. Run `cargo xtask coverage --refresh`."
            ]
        );
    }

    #[test]
    fn a_missing_or_duplicate_entry_fails() {
        let mut stale = spec("arm");
        stale.api_version = "2016-06-01".to_owned();

        assert_eq!(
            findings(&[pin("arm"), pin("vault")], &[spec("arm"), stale], &[], &[]),
            [
                "docs/services/specs.json has 2 entries for arm, but it holds one for each spec pin. Run `cargo xtask coverage --refresh`.",
                "docs/services/specs.json has no entry for the spec pin of vault in docs/services/services.yaml. Run `cargo xtask coverage --refresh`.",
            ]
        );
    }

    #[test]
    fn an_entry_without_a_pin_fails() {
        assert_eq!(
            findings(&[pin("arm")], &[spec("arm"), spec("graph")], &[], &[]),
            [
                "docs/services/specs.json holds graph, which has no spec pin in docs/services/services.yaml. Run `cargo xtask coverage --refresh`."
            ]
        );
    }

    #[test]
    fn an_area_file_without_its_info_version_fails() {
        let area = "specification/git/7.2/git.json";
        let mut git = pin("git");
        git.files = vec![area.to_owned()];
        let mut stale = spec("git");
        stale.files = vec![area.to_owned()];
        stale.operations = vec![operation("Repositories_List", area)];

        assert_eq!(
            findings(std::slice::from_ref(&git), &[stale.clone()], &[], &[]),
            [
                "docs/services/specs.json has no `info_versions` entry for specification/git/7.2/git.json of git, which sits in an area's version folder. Run `cargo xtask coverage --refresh`."
            ]
        );
        stale.info_versions = BTreeMap::from([(area.to_owned(), "7.2-preview".to_owned())]);
        assert_eq!(findings(&[git], &[stale], &[], &[]), Vec::<String>::new());
    }

    #[test]
    fn an_operation_from_another_file_fails() {
        let mut other = spec("arm");
        other.operations.push(operation(
            "Tenants_List",
            "specification/stable/2022-12-01/tenants.json",
        ));

        assert_eq!(
            findings(&[pin("arm")], &[other], &[], &[]),
            [
                "docs/services/specs.json gives the operation Tenants_List of arm from specification/stable/2022-12-01/tenants.json, which the spec pin of arm doesn't list. Run `cargo xtask coverage --refresh`."
            ]
        );
    }

    #[test]
    fn routes_that_answer_their_operations_pass() {
        let routes = [
            route(
                "Subscriptions_List",
                "GET",
                "/Subscriptions",
                "crates/arm/src/lib.rs",
            ),
            route(
                "Subscriptions_Get",
                "GET",
                "/subscriptions/{id}",
                "crates/arm/src/lib.rs",
            ),
        ];

        assert_eq!(
            findings(
                &[pin("arm")],
                &[subscriptions()],
                &routes,
                &markers_for("arm", &routes)
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn swapped_operation_ids_fail() {
        let routes = [
            route(
                "Subscriptions_Get",
                "GET",
                "/subscriptions",
                "crates/arm/src/lib.rs",
            ),
            route(
                "Subscriptions_List",
                "GET",
                "/subscriptions/{subscriptionId}",
                "crates/arm/src/lib.rs",
            ),
        ];

        assert_eq!(
            findings(
                &[pin("arm")],
                &[subscriptions()],
                &routes,
                &markers_for("arm", &routes)
            ),
            [
                "crates/arm/src/lib.rs:3 answers `GET /subscriptions`, but the pinned specification defines Subscriptions_Get as `GET /subscriptions/{subscriptionId}`. Name the operation the route answers.",
                "crates/arm/src/lib.rs:3 answers `GET /subscriptions/{subscriptionId}`, but the pinned specification defines Subscriptions_List as `GET /subscriptions`. Name the operation the route answers.",
            ]
        );
    }

    #[test]
    fn captures_match_by_place_and_literal_text_must_match() {
        let item = defined("Items_Get", "GET", "/items(key={id})/values");

        assert!(answers(
            "GET",
            "/items(key={key})/values",
            false,
            false,
            &item
        ));
        assert!(!answers(
            "GET",
            "/items(id={key})/values",
            false,
            false,
            &item
        ));
        assert!(!answers("GET", "/items({key})/values", false, false, &item));
        assert!(!answers(
            "GET",
            "/Items(key={key})/values",
            false,
            false,
            &item
        ));
        assert!(answers(
            "GET",
            "/Items(KEY={key})/Values",
            true,
            false,
            &item
        ));
    }

    #[test]
    fn a_route_template_with_a_query_fails() {
        let routes = [route(
            "Subscriptions_List",
            "GET",
            "/subscriptions?api-version={version}",
            "crates/arm/src/lib.rs",
        )];

        assert_eq!(
            findings(
                &[pin("arm")],
                &[subscriptions()],
                &routes,
                &markers_for("arm", &routes)
            ),
            [
                "crates/arm/src/lib.rs:3 has the path template `/subscriptions?api-version={version}`, but the server matches only the URI path. Remove the query from the template."
            ]
        );
    }

    #[test]
    fn a_declared_route_whose_path_is_not_a_string_fails() {
        let source = r#"
            routes! {
                enum Subscriptions on ResourceManager {
                    #[route(GET, LIST, operation = "Subscriptions_List")]
                    #[route(GET, path::<1, 2>(), operation = "Subscriptions_List")]
                    List = "subscription-list",
                }
            }
        "#;
        let routes = super::super::sources::routes_in("crates/arm/src/lib.rs", source)
            .unwrap()
            .named;

        assert_eq!(
            findings(
                &[pin("arm")],
                &[subscriptions()],
                &routes,
                &markers_for("arm", &routes)
            ),
            [
                "crates/arm/src/lib.rs:4 names the operation Subscriptions_List, but the check can't read its method or its path, so it can't compare them with the specification. Write the path as a string, and the method as `Method::<NAME>` in a `Route` or as `<NAME>` in a `#[route]`.",
                "crates/arm/src/lib.rs:5 names the operation Subscriptions_List, but the check can't read its method or its path, so it can't compare them with the specification. Write the path as a string, and the method as `Method::<NAME>` in a `Route` or as `<NAME>` in a `#[route]`.",
            ]
        );
    }

    #[test]
    fn only_a_listed_operation_may_leave_out_its_final_capture() {
        let mut vault = pin("vault");
        vault.optional_version = vec!["GetSecret".to_owned()];
        let routes = [
            route(
                "GetSecret",
                "GET",
                "/secrets/{name}/{version}",
                "crates/vault/src/lib.rs",
            ),
            route(
                "GetSecret",
                "GET",
                "/secrets/{name}",
                "crates/vault/src/lib.rs",
            ),
            route(
                "GetSecret",
                "GET",
                "/secrets/{name}/",
                "crates/vault/src/lib.rs",
            ),
            route(
                "UpdateSecret",
                "PATCH",
                "/secrets/{name}/",
                "crates/vault/src/lib.rs",
            ),
        ];

        assert_eq!(
            findings(
                &[vault],
                &[secrets()],
                &routes,
                &markers_for("vault", &routes)
            ),
            [
                "crates/vault/src/lib.rs:3 answers `PATCH /secrets/{name}/`, but the pinned specification defines UpdateSecret as `PATCH /secrets/{secret-name}/{secret-version}`. Name the operation the route answers."
            ]
        );
        assert!(!answers(
            "GET",
            "/secrets",
            false,
            true,
            &secrets().operations[0]
        ));
    }

    #[test]
    fn an_optional_version_needs_an_operation_with_a_final_capture() {
        let mut vault = pin("vault");
        vault.optional_version = vec!["GetSecrets".to_owned()];

        assert_eq!(
            findings(&[vault], &[secrets()], &[], &[]),
            [
                "The spec pin of vault lists GetSecrets in `optional_version`, but the pinned files don't define GetSecrets with a path that ends in a capture."
            ]
        );
    }

    /// A Queue Storage pin read from the registry. The specification's host template, `{url}`,
    /// holds the account for the `Service_` operations and the account and the queue for the
    /// `Queue_` operations, and a request sends them first in its path.
    fn queues() -> (Pin, Spec) {
        let registry = r#"
services:
  - short: storage
    name: Storage
    provider_crate: storage
    paths: [docs/services/storage/**]
    spec:
      name: Queue Storage
      commit: 0123456789abcdef0123456789abcdef01234567
      api_version: "2022-12-01"
      files: [specification/stable/2022-12-01/subscriptions.json]
      endpoint_paths:
        Service: /{account}
        Queue: /{account}/{queue}
"#;
        let pin = super::super::pins::read(registry).unwrap().remove(0);
        let spec = Spec {
            operations: vec![
                defined("Service_GetQueues", "GET", "?comp=list"),
                defined("Queue_Create", "PUT", "/"),
                defined("Queue_GetProperties", "GET", "?comp=metadata"),
                defined("Queue_SendMessage", "POST", "/messages"),
                defined("Queue_PeekMessages", "GET", "/messages?peekonly=true"),
                defined("Queue_DeleteMessage", "DELETE", "/messages/{messageId}"),
            ],
            ..spec("storage")
        };
        (pin, spec)
    }

    #[test]
    fn a_route_answers_an_operation_after_its_endpoint_path_without_the_query() {
        let (pin, spec) = queues();
        let file = "crates/storage/src/lib.rs";
        let routes = [
            route("Service_GetQueues", "GET", "/{account}", file),
            route("Queue_Create", "PUT", "/{account}/{queue}", file),
            route("Queue_GetProperties", "GET", "/{account}/{queue}", file),
            route(
                "Queue_SendMessage",
                "POST",
                "/{account}/{queue}/messages",
                file,
            ),
            route(
                "Queue_PeekMessages",
                "GET",
                "/{account}/{queue}/messages",
                file,
            ),
            route(
                "Queue_DeleteMessage",
                "DELETE",
                "/{account}/{queue}/messages/{id}",
                file,
            ),
        ];

        assert_eq!(
            findings(&[pin], &[spec], &routes, &markers_for("storage", &routes)),
            Vec::<String>::new()
        );
    }

    #[test]
    fn an_endpoint_path_for_a_group_without_operations_fails() {
        let (mut pin, spec) = queues();
        pin.endpoint_paths
            .push(("Queues".to_owned(), "/{account}/{queue}".to_owned()));

        assert_eq!(
            findings(&[pin], &[spec], &[], &[]),
            [
                "The spec pin of storage gives Queues an endpoint path in `endpoint_paths`, but no operation in the pinned files has an ID that starts with `Queues_`."
            ]
        );
    }

    #[test]
    fn the_group_for_every_other_operation_gives_way_to_an_operations_own() {
        let (mut pin, spec) = queues();
        let given = |group: &str, path: &str| (group.to_owned(), path.to_owned());
        pin.endpoint_paths = vec![given("*", "/v1.0"), given("Queue", "/{account}/{queue}")];
        let sent = |id: &str| {
            let operation = spec.operations.iter().find(|one| one.id == id).unwrap();
            sent_path(&pin, operation)
        };

        assert_eq!(sent("Service_GetQueues"), "/v1.0");
        assert_eq!(sent("Queue_Create"), "/{account}/{queue}");
        assert_eq!(
            findings(&[pin.clone()], std::slice::from_ref(&spec), &[], &[]),
            Vec::<String>::new()
        );

        pin.endpoint_paths.push(given("Service", "/{account}"));
        assert_eq!(
            findings(&[pin], &[spec], &[], &[]),
            [
                "The spec pin of storage has the group `*` in `endpoint_paths`, but every operation in the pinned files has a group with its own path."
            ]
        );
    }

    #[test]
    fn a_route_can_write_the_specifications_quotes_or_leave_them_to_its_capture() {
        let operation = defined("Get", "GET", "/principals(appId='{appId}')");

        for path in ["/principals(appId='{id}')", "/principals(appId={id})"] {
            assert!(answers("GET", path, false, false, &operation), "{path}");
        }
        assert!(!answers(
            "GET",
            "/principals(name={id})",
            false,
            false,
            &operation
        ));
        assert!(!answers(
            "GET",
            "/principals/{id}",
            false,
            false,
            &operation
        ));
    }

    #[test]
    fn a_pin_without_endpoint_paths_compares_the_path_without_its_query() {
        let spec = Spec {
            operations: vec![defined(
                "Subscriptions_List",
                "GET",
                "/subscriptions?view=all",
            )],
            ..subscriptions()
        };
        let routes = [route(
            "Subscriptions_List",
            "GET",
            "/subscriptions",
            "crates/arm/src/lib.rs",
        )];

        assert_eq!(
            findings(
                &[pin("arm")],
                &[spec],
                &routes,
                &markers_for("arm", &routes)
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn an_endpoint_path_applies_only_to_its_own_operations() {
        let (pin, spec) = queues();
        let file = "crates/storage/src/lib.rs";
        let routes = [
            route("Service_GetQueues", "GET", "/{account}/{queue}", file),
            route("Queue_Create", "PUT", "/{account}", file),
            route("Queue_SendMessage", "POST", "/messages", file),
        ];

        assert_eq!(
            findings(&[pin], &[spec], &routes, &markers_for("storage", &routes)),
            [
                "crates/storage/src/lib.rs:3 answers `GET /{account}/{queue}`, but the pinned specification defines Service_GetQueues as `GET ?comp=list`, which a request sends as `GET /{account}`. Name the operation the route answers.",
                "crates/storage/src/lib.rs:3 answers `PUT /{account}`, but the pinned specification defines Queue_Create as `PUT /`, which a request sends as `PUT /{account}/{queue}`. Name the operation the route answers.",
                "crates/storage/src/lib.rs:3 answers `POST /messages`, but the pinned specification defines Queue_SendMessage as `POST /messages`, which a request sends as `POST /{account}/{queue}/messages`. Name the operation the route answers.",
            ]
        );
    }

    #[test]
    fn a_capture_from_an_endpoint_path_cannot_be_left_out() {
        let (mut pin, spec) = queues();
        pin.optional_version = vec!["Queue_Create".to_owned(), "Queue_DeleteMessage".to_owned()];
        let file = "crates/storage/src/lib.rs";
        let routes = [
            route("Queue_Create", "PUT", "/{account}", file),
            route(
                "Queue_DeleteMessage",
                "DELETE",
                "/{account}/{queue}/messages",
                file,
            ),
        ];

        assert_eq!(
            findings(&[pin], &[spec], &routes, &markers_for("storage", &routes)),
            [
                "The spec pin of storage lists Queue_Create in `optional_version`, but the pinned files don't define Queue_Create with a path that ends in a capture.",
                "crates/storage/src/lib.rs:3 answers `PUT /{account}`, but the pinned specification defines Queue_Create as `PUT /`, which a request sends as `PUT /{account}/{queue}`. Name the operation the route answers.",
            ]
        );
    }

    #[test]
    fn unknown_operations_and_unowned_routes_fail() {
        let routes = [
            route(
                "Tenants_Get",
                "GET",
                "/tenants/{id}",
                "crates/arm/src/lib.rs",
            ),
            route("Groups_List", "GET", "/groups", "crates/graph/src/lib.rs"),
        ];

        assert_eq!(
            findings(
                &[pin("arm")],
                &[subscriptions()],
                &routes,
                &[marker("arm", "Tenants_Get")]
            ),
            [
                "crates/arm/src/lib.rs:3 names the operation Tenants_Get, which arm spec 2022-12-01 at 0123456 doesn't define. Use an operationId from the pinned files.",
                "crates/graph/src/lib.rs:3 names the operation Groups_List, but no service with a spec pin in docs/services/services.yaml contains the file. Pin the service's specification, set `operation: None` in a `Route`, or leave `operation` out of a `#[route]`.",
            ]
        );
    }

    #[test]
    fn an_operation_outside_the_pins_paths_cant_be_marked() {
        let only = BTreeMap::from([(FILE.to_owned(), vec!["/subscriptions".to_owned()])]);
        let mut pin = pin("arm");
        pin.only_paths = only.clone();
        let mut spec = subscriptions();
        spec.only_paths = only;
        let inside = route(
            "Subscriptions_List",
            "GET",
            "/subscriptions",
            "crates/arm/src/lib.rs",
        );
        let outside = route("Tenants_List", "GET", "/tenants", "crates/arm/src/lib.rs");
        let markers = [
            marker("arm", "Subscriptions_List"),
            marker("arm", "Tenants_List"),
        ];
        let checked = |routes: &[NamedRoute], markers: &[Marker]| {
            findings(
                std::slice::from_ref(&pin),
                std::slice::from_ref(&spec),
                routes,
                markers,
            )
        };

        assert_eq!(
            checked(std::slice::from_ref(&inside), &markers[..1]),
            Vec::<String>::new()
        );
        assert_eq!(
            checked(&[inside.clone(), outside], &markers),
            [
                "crates/arm/src/lib.rs:3 names the operation Tenants_List, which arm spec 2022-12-01 at 0123456 doesn't define. Use an operationId from the pinned files. The pin's `only_paths` may leave it out."
            ]
        );
        let unnamed = checked(&[inside], &markers);
        assert_eq!(unnamed.len(), 1);
        assert!(
            unnamed[0].contains(
                "`// covers: arm Tenants_List` marker, but no route of arm names that operation."
            ),
            "{unnamed:?}"
        );
    }

    #[test]
    fn a_selected_path_needs_an_operation_from_its_own_file() {
        let blobs = "specification/stable/2022-12-01/blob.json";
        let paths = vec!["/subscriptions".to_owned()];
        let mut pin = pin("arm");
        pin.files.push(blobs.to_owned());
        pin.only_paths =
            BTreeMap::from([(FILE.to_owned(), paths.clone()), (blobs.to_owned(), paths)]);
        let mut spec = spec("arm");
        spec.files.clone_from(&pin.files);
        spec.only_paths.clone_from(&pin.only_paths);

        assert_eq!(
            findings(&[pin], &[spec], &[], &[]),
            [
                "docs/services/specs.json has no operation of arm under `/subscriptions` from specification/stable/2022-12-01/blob.json, which the spec pin lists in `only_paths`. Run `cargo xtask coverage --refresh`."
            ]
        );
    }

    #[test]
    fn an_operation_that_two_pinned_files_define_fails() {
        let blobs = "specification/stable/2022-12-01/blob.json";
        let mut pin = pin("arm");
        pin.files.push(blobs.to_owned());
        let mut spec = subscriptions();
        spec.files.push(blobs.to_owned());
        spec.operations.push(operation("Subscriptions_List", blobs));
        let routes = [
            route(
                "Subscriptions_List",
                "GET",
                "/subscriptions",
                "crates/arm/src/lib.rs",
            ),
            route(
                "Subscriptions_Get",
                "GET",
                "/subscriptions/{id}",
                "crates/arm/src/lib.rs",
            ),
        ];

        assert_eq!(
            findings(&[pin], &[spec], &routes, &markers_for("arm", &routes)),
            [
                "crates/arm/src/lib.rs:3 names the operation Subscriptions_List, which the pinned files `specification/stable/2022-12-01/subscriptions.json` and `specification/stable/2022-12-01/blob.json` all define, so the check can't tell which one the route answers. Set `operation: None` in a `Route`, or leave `operation` out of a `#[route]`."
            ]
        );
    }

    #[test]
    fn a_file_that_two_pinned_services_contain_fails() {
        let mut shared = pin("vault");
        shared.owns.push("crates/arm/**".to_owned());
        let routes = [route(
            "Subscriptions_List",
            "GET",
            "/subscriptions",
            "crates/arm/src/lib.rs",
        )];

        assert_eq!(
            findings(
                &[pin("arm"), shared],
                &[subscriptions(), spec("vault")],
                &routes,
                &[marker("arm", "Subscriptions_List")]
            ),
            [
                "crates/arm/src/lib.rs:3 names the operation Subscriptions_List, but the services arm and vault with spec pins in docs/services/services.yaml all contain the file. Give the file to one of them."
            ]
        );
    }

    #[test]
    fn markers_count_only_for_their_own_service() {
        let pins = [pin("arm"), pin("other")];
        let specs = [
            subscriptions(),
            Spec {
                short: "other".to_owned(),
                ..subscriptions()
            },
        ];
        let routes = [
            route(
                "Subscriptions_List",
                "GET",
                "/subscriptions",
                "crates/arm/src/lib.rs",
            ),
            route(
                "Subscriptions_List",
                "GET",
                "/subscriptions",
                "crates/other/src/lib.rs",
            ),
        ];
        let markers = [
            marker("arm", "Subscriptions_List"),
            marker("third", "Subscriptions_List"),
        ];

        assert_eq!(
            findings(&pins, &specs, &routes, &markers),
            [
                "crates/other/src/lib.rs:3 names the operation Subscriptions_List, but no test has a `// covers: other Subscriptions_List` marker. Mark the HTTP test that sends it.",
                "crates/server/tests/t.rs:9 has a `// covers:` marker for third, which has no spec pin in docs/services/services.yaml. Use a pinned service's short name.",
            ]
        );
    }

    #[test]
    fn a_marker_for_an_operation_no_route_names_fails() {
        let routes = [route(
            "Subscriptions_List",
            "GET",
            "/subscriptions",
            "crates/arm/src/lib.rs",
        )];
        let markers = [
            marker("arm", "Subscriptions_List"),
            marker("arm", "Subscriptions_Get"),
        ];

        assert_eq!(
            findings(&[pin("arm")], &[subscriptions()], &routes, &markers),
            [
                "crates/server/tests/t.rs:9 has a `// covers: arm Subscriptions_Get` marker, but no route of arm names that operation. Write one marker per operation, with the ID that its route names."
            ]
        );
    }
}
