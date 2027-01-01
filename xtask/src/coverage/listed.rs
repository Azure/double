//! Compares the operations that a page lists by hand with the routes that its service declares.

use super::check::segments;
use super::pins::Unpinned;
use super::sources::DeclaredRoute;
use crate::operations::{self, Listed};

/// The status of an operation that the service doesn't implement.
const NOT_IMPLEMENTED: &str = "❌";

/// The findings about the operations tables in `text`, the YAML file at `file` of `service`'s page:
/// a declared route that no entry lists, and an entry that isn't ❌ and that no declared route
/// serves. A file without an operation that has a method and path has none.
///
/// # Errors
///
/// Returns an error when `cargo xtask pages` couldn't read the file's tables.
pub(super) fn findings(
    service: &Unpinned,
    file: &str,
    text: &str,
    declared: &[DeclaredRoute],
) -> Result<Vec<String>, String> {
    let listed = operations::listed(text).map_err(|problem| format!("{file}: {problem}."))?;
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    let routes: Vec<&DeclaredRoute> = declared
        .iter()
        .filter(|route| service.contains(&route.file))
        .collect();
    let mut findings = Vec::new();
    for route in &routes {
        let at = format!("{}:{}", route.file, route.line);
        let Some(path) = &route.path else {
            findings.push(format!(
                "{at} declares a route whose path the check can't read, so it can't compare the route with {file}. Write the path as a string."
            ));
            continue;
        };
        if !listed.iter().any(|entry| lists(entry, route, path)) {
            findings.push(format!(
                "{at} declares `{} {path}`, which {file} doesn't list. Add an entry for it and run `cargo xtask pages`.",
                route.method
            ));
        }
    }
    for entry in &listed {
        if entry.status.as_deref() != Some(NOT_IMPLEMENTED)
            && !routes.iter().any(|route| serves(route, entry))
        {
            findings.push(format!(
                "{file}:{} lists `{} {}`, but no route of {} serves it. Correct the method and path, or give the entry the status {NOT_IMPLEMENTED}.",
                entry.line, entry.method, entry.path, service.short
            ));
        }
    }
    Ok(findings)
}

/// Whether `entry` lists `route`, whose template is `path`: the same method and the same template,
/// whatever the names of its captures.
fn lists(entry: &Listed, route: &DeclaredRoute, path: &str) -> bool {
    entry.method == route.method
        && segments(&entry.path, route.any_case) == segments(path, route.any_case)
}

/// Whether `route` serves the requests of `entry`. An entry can write a value, such as
/// `organizations` or `items(key='a')`, where the route has a capture.
fn serves(route: &DeclaredRoute, entry: &Listed) -> bool {
    let Some(path) = &route.path else {
        return false;
    };
    route.method == entry.method
        && fits(
            &segments(path, route.any_case),
            &segments(&entry.path, route.any_case),
        )
}

/// Whether the path with the segments `path` matches the one with the segments `template`, whose
/// captures take any value.
pub(super) fn fits(template: &[String], path: &[String]) -> bool {
    template.len() == path.len()
        && template
            .iter()
            .zip(path)
            .all(|(ours, theirs)| takes(ours, theirs))
}

/// Whether the template segment `ours`, which has at most one capture, takes the segment `theirs`.
/// As in the server's router, a capture takes the text between the literals around it, which can't
/// be empty.
fn takes(ours: &str, theirs: &str) -> bool {
    match ours.split_once("{}") {
        None => ours == theirs,
        Some((start, end)) => theirs
            .strip_prefix(start)
            .and_then(|rest| rest.strip_suffix(end))
            .is_some_and(|value| !value.is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::sources::routes_in;
    use super::*;

    const PAGE: &str = "docs/services/entra/reference.yaml";
    const SOURCE: &str = "crates/entra/src/routes.rs";

    /// The findings for a page with the operations `items`, each without its summary, and a service
    /// that declares `routes`.
    fn check(items: &str, routes: &str) -> Vec<String> {
        read(items, routes).unwrap()
    }

    fn read(items: &str, routes: &str) -> Result<Vec<String>, String> {
        let service = Unpinned {
            short: "entra".to_owned(),
            owns: vec!["crates/entra/**".to_owned()],
        };
        let source = format!("routes! {{ enum SignIn<'p> on Authority {{ {routes} }} }}");
        let mut declared = routes_in(SOURCE, &source).unwrap().declared;
        declared.extend(
            routes_in(
                "crates/other/src/lib.rs",
                r#"routes! { enum Other on KeyVault { #[route(GET, "/other")] Get = "get" } }"#,
            )
            .unwrap()
            .declared,
        );
        let items: String = items
            .lines()
            .map(|line| match line.strip_prefix("      - ") {
                Some(field) => format!("      - summary: Signs in.\n        {field}\n"),
                None => format!("{line}\n"),
            })
            .collect();
        let text = format!(
            "operations:\n  routes:\n    heading: Operation\n    items:\n{items}statuses:\n  - {{label: served, meaning: Served.}}\n  - {{label: ✅, meaning: Served.}}\n  - {{label: ❌, meaning: Not served.}}\n"
        );
        findings(&service, PAGE, &text, &declared)
    }

    const AUTHORIZE: &str = r#"#[route(GET, "/{tenant}/authorize")] #[route(POST, "/{tenant}/authorize")] Authorize { tenant } = "authorize","#;

    #[test]
    fn a_page_that_lists_each_route_passes() {
        let items = "      - method: [GET, POST]
        path: /{tenant-id}/authorize
        status: served
      - method: GET
        path: /organizations/authorize
        status: served
      - method: GET
        path: /{tenant}/saml2
        status: ❌
      - name: password
        status: ✅
";

        assert_eq!(check(items, AUTHORIZE), Vec::<String>::new());
    }

    #[test]
    fn an_operation_listed_under_also_counts() {
        let items = "      - method: GET
        path: /{tenant}/authorize
        also:
          - method: POST
            path: /{tenant}/authorize
        status: ❌
";

        assert_eq!(check(items, AUTHORIZE), Vec::<String>::new());
    }

    #[test]
    fn a_route_that_the_page_lists_only_for_one_value_fails() {
        let items = "      - method: [GET, POST]
        path: /organizations/authorize
        status: served
      - method: POST
        path: /{tenant}/authorize
        status: served
";

        assert_eq!(
            check(items, AUTHORIZE),
            [
                "crates/entra/src/routes.rs:1 declares `GET /{tenant}/authorize`, which docs/services/entra/reference.yaml doesn't list. Add an entry for it and run `cargo xtask pages`."
            ]
        );
    }

    #[test]
    fn a_listed_operation_without_a_route_fails() {
        let items = "      - method: [GET, POST]
        path: /{tenant}/authorize
        status: served
      - method: GET
        path: /{tenant}/logout
        status: served
      - method: DELETE
        path: /{tenant}/authorize
";

        assert_eq!(
            check(items, AUTHORIZE),
            [
                "docs/services/entra/reference.yaml:9 lists `GET /{tenant}/logout`, but no route of entra serves it. Correct the method and path, or give the entry the status ❌.",
                "docs/services/entra/reference.yaml:13 lists `DELETE /{tenant}/authorize`, but no route of entra serves it. Correct the method and path, or give the entry the status ❌.",
            ]
        );
    }

    #[test]
    fn a_route_path_that_isnt_a_string_fails() {
        let items = "      - method: [GET, POST]
        path: /{tenant}/authorize
        status: served
";
        let routes = format!(r#"{AUTHORIZE} #[route(GET, KEYS)] Keys = "keys","#);

        assert_eq!(
            check(items, &routes),
            [
                "crates/entra/src/routes.rs:1 declares a route whose path the check can't read, so it can't compare the route with docs/services/entra/reference.yaml. Write the path as a string."
            ]
        );
    }

    #[test]
    fn a_listed_value_takes_the_place_of_a_capture_between_literals() {
        let route = r#"#[route(GET, "/v1.0/items(key={key})")] Item { key } = "item","#;
        let listing = |path: &str| {
            format!(
                "      - method: GET\n        path: /v1.0/items(key={{id}})\n      - method: GET\n        path: {path}\n"
            )
        };

        assert_eq!(
            check(&listing("/v1.0/items(key='a')"), route),
            Vec::<String>::new()
        );
        for path in [
            "/v1.0/items(key=)",
            "/v1.0/items(name='a')",
            "/v1.0/items(key='a'",
            "/v1.0/items",
        ] {
            let found = check(&listing(path), route);

            assert_eq!(found.len(), 1, "{path}: {found:?}");
            assert!(
                found[0].contains(&format!(
                    "lists `GET {path}`, but no route of entra serves it"
                )),
                "{found:?}"
            );
        }
    }

    #[test]
    fn case_counts_only_on_a_host_whose_paths_keep_it() {
        let text = "operations:
  routes:
    heading: Operation
    items:
      - method: GET
        path: /Projects/Main
        summary: Gets a project.
      - method: GET
        path: /Projects/{name}
        summary: Gets a project.
";
        let service = Unpinned {
            short: "projects".to_owned(),
            owns: vec!["crates/projects/**".to_owned()],
        };
        for (host, expected) in [("ResourceManager", 0), ("Authority", 3)] {
            let source = format!(
                r#"routes! {{ enum Projects<'p> on {host} {{ #[route(GET, "/projects/{{name}}")] Get {{ name }} = "get" }} }}"#
            );
            let declared = routes_in("crates/projects/src/lib.rs", &source)
                .unwrap()
                .declared;

            let found = findings(&service, PAGE, text, &declared).unwrap();

            assert_eq!(found.len(), expected, "{host}: {found:?}");
        }
    }

    #[test]
    fn an_entry_that_the_pages_task_refuses_is_an_error() {
        for (items, problem) in [
            (
                "      - method: GET\n",
                "an operation needs a `method` and `path`",
            ),
            (
                "      - method: {GET: true}\n        path: /{tenant}/authorize\n",
                "did not match any variant",
            ),
            (
                "      - method: GET\n        path: /{tenant}/authorize\n        also:\n          - path: /{tenant}/authorize\n",
                "missing field `method`",
            ),
            (
                "      - method: GET\n        paths: /{tenant}/authorize\n",
                "unknown field `paths`",
            ),
        ] {
            let error = read(items, AUTHORIZE).unwrap_err();

            assert!(
                error.starts_with("docs/services/entra/reference.yaml: line 5: "),
                "{error}"
            );
            assert!(error.contains(problem), "{error}");
        }
    }

    #[test]
    fn a_page_without_listed_paths_isnt_compared() {
        assert_eq!(
            check("      - name: password\n", AUTHORIZE),
            Vec::<String>::new()
        );
    }
}
