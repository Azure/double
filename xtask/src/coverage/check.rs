//! Checks the routes and the test markers against the pins and the operations snapshot.

use super::pins::Pin;
use super::snapshot::{Operation, Spec};
use super::sources::{MARKER, Marker, NamedRoute};

/// The service registry, relative to the workspace root.
pub(crate) const REGISTRY: &str = "docs/services/services.yaml";
/// The operations snapshot, relative to the workspace root.
pub(crate) const SNAPSHOT: &str = "docs/services/specs.json";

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
                spec.operations
                    .iter()
                    .any(|operation| operation.id == *id && final_capture(&operation.path))
            });
            if !defined {
                findings.push(format!(
                    "The spec pin of {} lists {id} in `optional_version`, but the pinned files don't define {id} with a path that ends in a capture.",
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
                    "{}:{} names the operation {}, but no service with a spec pin in {REGISTRY} contains the file. Pin the service's specification or set `operation: None`.",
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
                "{at} has a `{MARKER} {} {}` marker, but no route of {} names that operation.",
                marker.service, marker.operation, marker.service
            ));
        }
    }
    findings
}

/// The findings about the snapshot: each pin needs exactly one entry, read at the pin's commit,
/// version, and files, whose operations come from those files; and each entry needs a pin.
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
                for operation in &spec.operations {
                    if !pin.files.contains(&operation.file) {
                        findings.push(format!(
                            "{SNAPSHOT} gives the operation {} of {} from {}, which the spec pin of {} doesn't list. {refresh}",
                            operation.id, pin.short, operation.file, pin.short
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

/// The finding when the pinned specification doesn't define the route's operation, or defines it
/// with another method or path.
fn against_spec(pin: &Pin, spec: &Spec, route: &NamedRoute) -> Option<String> {
    let at = format!("{}:{}", route.file, route.line);
    let Some(operation) = spec
        .operations
        .iter()
        .find(|operation| operation.id == route.operation)
    else {
        return Some(format!(
            "{at} names the operation {}, which {} {} at {} doesn't define. Use an operationId from the pinned files.",
            route.operation,
            pin.name,
            pin.api_version,
            &pin.commit[..7]
        ));
    };
    let (Some(method), Some(path)) = (&route.method, &route.path) else {
        return Some(format!(
            "{at} names the operation {}, but its method and path aren't written as `Method::<NAME>` and a string, so the check can't compare them with the specification.",
            route.operation
        ));
    };
    if path.contains('?') {
        return Some(format!(
            "{at} has the path template `{path}`, but the server matches only the URI path. Remove the query from the template."
        ));
    }
    let optional = pin.optional_version.contains(&operation.id);
    (!answers(method, path, route.resource_manager, optional, operation)).then(|| {
        format!(
            "{at} answers `{method} {path}`, but the pinned specification defines {} as `{} {}`. Name the operation the route answers.",
            operation.id, operation.method, operation.path
        )
    })
}

/// Whether a route with `method` and `path` answers `operation`. Each segment's literal text must
/// match, and `fold` compares it without regard to ASCII case; a `{capture}` matches a capture at
/// the same place whatever its name. When `optional` is set, a route may also leave out the final
/// capture of the specification path, or leave it empty with a trailing `/`.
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
    let spec = segments(&operation.path, fold);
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
}

/// Whether the last segment of `path` is one whole capture, such as `{secret-version}`.
fn final_capture(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|last| {
        last.starts_with('{') && last.ends_with('}') && last.matches('{').count() == 1
    })
}

/// The segments of `path`, with each `{capture}` written as `{}` and, when `fold` is set, the
/// literal text in lowercase.
fn segments(path: &str, fold: bool) -> Vec<String> {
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
    use super::*;

    const FILE: &str = "specification/stable/2022-12-01/subscriptions.json";

    fn pin(short: &str) -> Pin {
        Pin {
            short: short.to_owned(),
            name: format!("{short} spec"),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "2022-12-01".to_owned(),
            files: vec![FILE.to_owned()],
            optional_version: Vec::new(),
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
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "2022-12-01".to_owned(),
            files: vec![FILE.to_owned()],
            newest_stable: "2022-12-01".to_owned(),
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
                "crates/graph/src/lib.rs:3 names the operation Groups_List, but no service with a spec pin in docs/services/services.yaml contains the file. Pin the service's specification or set `operation: None`.",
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
                "crates/server/tests/t.rs:9 has a `// covers: arm Subscriptions_Get` marker, but no route of arm names that operation."
            ]
        );
    }
}
