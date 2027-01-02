//! The service's documentation and Portal screenshots: what the docs step must show.
use crate::digest::sha256;
use crate::guides::head;
use crate::support::{Checked, Tree, WORKFLOW, checked, fixture, repo};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    process::{Command, Stdio},
};

const STEP: &str = "write-service-docs";
const DOC: &str = "docs/services/resource-groups/README.md";
/// The fixture service's tested-clients page, which holds its coverage matrix.
const CLIENTS: &str = "docs/services/resource-groups/clients.md";
/// The fixture service's coverage page.
const REFERENCE: &str = "docs/services/resource-groups/coverage.md";
/// The fixture's Connect a client guide, which names the pinned client.
const CONNECT: &str = "docs/services/resource-groups/connect.md";
/// The fixture's Operations page, whose table links each operation.
const OPERATIONS: &str = "docs/services/resource-groups/operations.md";
/// The fixture's Differences from Azure page.
const DIFFERENCES: &str = "docs/services/resource-groups/differences.md";
/// The fixture guide that shows the command that writes a group.
const SEED: &str = "docs/services/resource-groups/seed.md";
/// The fixture guide that shows the screenshots and the command that lists the groups.
const GUIDE: &str = "docs/services/resource-groups/list.md";
/// The page that holds the coverage table.
const COUNTS: &str = "docs/api-coverage.md";
const LIGHT: &str = "docs/services/resource-groups/images/resource-groups-light.png";

/// The docs fixture with its screenshot list replaced by the one reason `none` accepts.
fn without_screenshots() -> Value {
    let mut docs = fixture(STEP);
    docs["screenshots"] = json!("none: the scope lists no Portal page");
    docs.as_object_mut().unwrap().remove("capture");
    docs
}

/// The scope fixture with `pages` as the Portal pages it lists.
fn scope_with_pages(pages: &[&str]) -> Value {
    let mut scope = fixture("select-scope");
    scope["portal_pages"] = json!(pages);
    scope
}

/// The coverage matrix `prompts --coverage-matrix` prints from the fixture inputs, with each of
/// `replaced` in place of its fixture.
pub(crate) fn generated(tree: &Tree, replaced: &[(&str, &Value)]) -> (Option<i32>, String) {
    let result = matrix_run(tree, replaced);
    (result.code, result.stdout)
}

/// [`generated`] for a run that started under `contract`.
pub(crate) fn generated_under(
    tree: &Tree,
    contract: &str,
    replaced: &[(&str, &Value)],
) -> (Option<i32>, String) {
    let result = matrix_run_with(tree, replaced, &["--contract", contract]);
    (result.code, result.stdout)
}

/// Writes `matrix` into the fixture tested-clients page between its coverage markers, and returns
/// the docs output that records its hash.
pub(crate) fn with_matrix(tree: &Tree, matrix: &str) -> Value {
    let page = fs::read_to_string(tree.work().join(CLIENTS)).unwrap();
    let start = page.find("<!-- coverage-matrix:start -->\n").unwrap() + 31;
    let end = page.find("<!-- coverage-matrix:end -->").unwrap();
    fs::write(
        tree.work().join(CLIENTS),
        format!("{}{matrix}{}", &page[..start], &page[end..]),
    )
    .unwrap();
    let mut docs = fixture(STEP);
    docs["matrix_sha256"] = json!(sha256(matrix.as_bytes()));
    docs
}

/// The full result of `prompts --coverage-matrix` from the fixture inputs, with each of
/// `replaced` in place of its fixture.
fn matrix_run(tree: &Tree, replaced: &[(&str, &Value)]) -> Checked {
    matrix_run_with(tree, replaced, &[])
}

/// [`matrix_run`] with `extra` arguments.
fn matrix_run_with(tree: &Tree, replaced: &[(&str, &Value)], extra: &[&str]) -> Checked {
    let mut args = vec!["--coverage-matrix".to_owned()];
    args.extend(extra.iter().map(|arg| (*arg).to_owned()));
    for name in [
        "select-scope",
        "discover-behavior",
        "write-and-validate-scenarios",
        "build-the-fake",
        "run-acceptance",
    ] {
        let value = replaced
            .iter()
            .find(|(given, _)| *given == name)
            .map_or_else(|| fixture(name), |(_, value)| (*value).clone());
        let path = tree.write(&format!("matrix-{name}"), &value);
        args.extend(["--input".to_owned(), name.to_owned()]);
        args.push(path.display().to_string());
    }
    let out = Command::new(env!("CARGO_BIN_EXE_prompts"))
        .args(&args)
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    checked(&out)
}

/// The matrix copies text from the step outputs, which link repository files from the
/// repository root. Each such link is rewritten to resolve from the service's folder in `docs/services/`;
/// an absolute URL and an anchor in the page stay as they are.
pub(crate) fn coverage_matrix_links_resolve_from_the_page() {
    let tree = Tree::new("docs-matrix-links");
    let mut scope = fixture("select-scope");
    let experience = scope["experiences"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|experience| experience["choice"] == "not-emulated")
        .unwrap();
    let tradeoffs = experience["tradeoffs"].as_str().unwrap().to_owned();
    experience["tradeoffs"] = json!(format!(
        "{tradeoffs} See [P8](docs/design/principles.md#p8-fake-only-what-tests-need), \
         [the delete operation](https://learn.microsoft.com/rest/api/resources/resource-groups/delete), \
         and [the matrix](#coverage)."
    ));
    let mut build = fixture("build-the-fake");
    for entry in build["scenarios"].as_array_mut().unwrap() {
        if entry["status"] != "implemented" {
            entry["reason"] = json!(
                "Open in [the locked scenarios](./factory/fixtures/prompts/service-build/returned/write-and-validate-scenarios.json)."
            );
        }
    }
    let (code, matrix) = generated(
        &tree,
        &[("select-scope", &scope), ("build-the-fake", &build)],
    );
    assert_eq!(code, Some(0), "{matrix}");
    for link in [
        "[P8](../../design/principles.md#p8-fake-only-what-tests-need)",
        "[the delete operation](https://learn.microsoft.com/rest/api/resources/resource-groups/delete)",
        "[the matrix](#coverage)",
        "[the locked scenarios](../../../factory/fixtures/prompts/service-build/returned/write-and-validate-scenarios.json)",
    ] {
        assert!(matrix.contains(link), "`{link}` isn't in:\n{matrix}");
    }
}

/// A row the docs output names in `details` links to the page's detailed evidence table, and
/// only that row. The check regenerates the matrix with the same rows, and a name no row has
/// fails.
pub(crate) fn matrix_rows_link_their_details() {
    let tree = Tree::new("docs-matrix-details");
    let named = ["rg-delete", "bearer-token-after-claims-challenge"];
    let args = named
        .iter()
        .flat_map(|row| ["--details", row])
        .collect::<Vec<_>>();
    let result = matrix_run_with(&tree, &[], &args);
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    let matrix = result.stdout;
    for line in [
        "| `rg-delete` | Supported | Required. Acceptance: passed. [Details](#coverage-details) |",
        "| bearer-token-after-claims-challenge | Unsupported | This build never sends a claims challenge.",
        "| `rg-create-or-update` | Supported | Required. Acceptance: passed. |",
    ] {
        assert!(matrix.contains(line), "`{line}` isn't in:\n{matrix}");
    }
    assert_eq!(
        matrix.matches("[Details](#coverage-details)").count(),
        2,
        "{matrix}"
    );

    let page = fs::read_to_string(tree.work().join(CLIENTS)).unwrap();
    let start = page.find("<!-- coverage-matrix:start -->\n").unwrap() + 31;
    let end = page.find("<!-- coverage-matrix:end -->").unwrap();
    let page = format!("{}{matrix}{}", &page[..start], &page[end..]).replacen(
        "<!-- coverage-matrix:end -->\n",
        "<!-- coverage-matrix:end -->\n\n### Coverage details\n\n| Behavior | Detail |\n|---|---|\n| `rg-delete` | Waits for the poller. |\n",
        1,
    );
    fs::write(tree.work().join(CLIENTS), page).unwrap();
    let mut docs = fixture(STEP);
    docs["matrix_sha256"] = json!(sha256(matrix.as_bytes()));
    docs["details"] = json!(named);
    let passed = tree.check_with(STEP, &docs, &[]);
    assert_eq!(passed.code, Some(0), "{}{}", passed.stdout, passed.stderr);

    // Without `details` the generated matrix has no links, so the page's matrix is stale.
    let mut plain = docs.clone();
    plain.as_object_mut().unwrap().remove("details");
    tree.check(STEP, &plain)
        .names("write-service-docs: matrix-stale: ");

    let unknown = matrix_run_with(&tree, &[], &["--details", "rg-missing"]);
    assert_eq!(unknown.code, Some(1), "{}", unknown.stdout);
    assert!(
        unknown
            .stderr
            .contains("write-service-docs: details-row-unknown: rg-missing"),
        "{}",
        unknown.stderr
    );
    let mut misnamed = docs;
    misnamed["details"] = json!(["rg-missing"]);
    tree.check(STEP, &misnamed)
        .names("write-service-docs: details-row-unknown: rg-missing");
}

/// Only a unique passing result from a runner with the case's required release credits packages.
pub(crate) fn coverage_credits_only_the_observed_runner() {
    let tree = Tree::new("docs-runner-provenance");
    let dotnet = json!({
        "name": "dotnet-secrets",
        "image": format!("sha256:{}", "a".repeat(64)),
        "versions": {"Azure.Security.KeyVault.Secrets": "4.12.0", "Azure.Core": "1.64.0"}
    });
    let python = json!({
        "name": "python-secrets",
        "image": dotnet["image"],
        "versions": {"azure-keyvault-secrets": "4.12.0", "azure-core": "1.41.0"}
    });
    let mut different_release = python.clone();
    different_release["versions"]["azure-keyvault-secrets"] = json!("4.11.0");
    let acceptance = json!({
        "clients": [&dotnet, &python],
        "scenarios": [
            {"id": "dotnet-only", "outcome": "passed", "runner": &dotnet},
            {"id": "python-only", "outcome": "passed", "runner": &python},
            {"id": "wrong-runner", "outcome": "passed", "runner": &python},
            {"id": "wrong-version", "outcome": "passed", "runner": &different_release},
            {"id": "legacy", "outcome": "passed"},
            {"id": "ambiguous", "outcome": "passed", "runner": &dotnet},
            {"id": "ambiguous", "outcome": "passed", "runner": &python},
            {"id": "unresolved-image", "outcome": "passed",
                "runner": {"name": "python-secrets", "image": "latest",
                    "versions": python["versions"]}},
            {"id": "failed", "outcome": "failed", "runner": &python}
        ]
    });
    let cases = [
        ("dotnet-only", "Azure.Security.KeyVault.Secrets"),
        ("python-only", "azure-keyvault-secrets"),
        ("wrong-runner", "Azure.Security.KeyVault.Secrets"),
        ("wrong-version", "azure-keyvault-secrets"),
        ("legacy", "azure-keyvault-secrets"),
        ("ambiguous", "azure-keyvault-secrets"),
        ("unresolved-image", "azure-keyvault-secrets"),
        ("failed", "azure-keyvault-secrets"),
    ];
    let scenarios = json!({"scenarios": cases.map(|(id, package)| json!({
        "locked": true, "required": true,
        "case": {"id": id, "client": {"name": package, "version": "4.12.0"}}
    }))});
    let build =
        json!({"scenarios": cases.map(|(id, _)| json!({"id": id, "status": "implemented"}))});
    let (code, matrix) = generated(
        &tree,
        &[
            ("write-and-validate-scenarios", &scenarios),
            ("build-the-fake", &build),
            ("run-acceptance", &acceptance),
        ],
    );
    assert_eq!(code, Some(0), "{matrix}");
    for (id, evidence) in [
        (
            "dotnet-only",
            "passed with Azure.Security.KeyVault.Secrets 4.12.0 on runner dotnet-secrets; \
             suite dependencies: Azure.Core 1.64.0",
        ),
        (
            "python-only",
            "passed with azure-keyvault-secrets 4.12.0 on runner python-secrets; \
             suite dependencies: azure-core 1.41.0",
        ),
        ("wrong-runner", "passed"),
        ("wrong-version", "passed"),
        ("legacy", "passed"),
        ("ambiguous", "ambiguous result"),
        ("unresolved-image", "passed"),
        ("failed", "failed"),
    ] {
        let expected = format!("| `{id}` | Supported | Required. Acceptance: {evidence}. |");
        assert!(
            matrix.lines().any(|line| line == expected),
            "{expected}\n{matrix}"
        );
    }
}

/// A row credits only its case's client release and the runner that ran it. Other packages on that
/// runner, including another service client, are listed as suite dependencies, not as SDKs the
/// case ran with.
pub(crate) fn coverage_credits_only_the_case_client() {
    let tree = Tree::new("docs-case-client");
    let shared = json!({
        "name": "dotnet-keyvault",
        "image": format!("sha256:{}", "b".repeat(64)),
        "versions": {
            "Azure.Core": "1.64.0",
            "Azure.Security.KeyVault.Keys": "4.8.0",
            "Azure.Security.KeyVault.Secrets": "4.12.0"
        }
    });
    let alone = json!({
        "name": "python-secrets",
        "image": shared["image"],
        "versions": {"azure-keyvault-secrets": "4.12.0"}
    });
    let acceptance = json!({
        "clients": [&shared, &alone],
        "scenarios": [
            {"id": "secret-set", "outcome": "passed", "runner": &shared},
            {"id": "key-create", "outcome": "passed", "runner": &shared},
            {"id": "secret-get", "outcome": "passed", "runner": &alone}
        ]
    });
    let cases = [
        ("secret-set", "Azure.Security.KeyVault.Secrets", "4.12.0"),
        ("key-create", "Azure.Security.KeyVault.Keys", "4.8.0"),
        ("secret-get", "azure-keyvault-secrets", "4.12.0"),
    ];
    let scenarios = json!({"scenarios": cases.map(|(id, package, version)| json!({
        "locked": true, "required": true,
        "case": {"id": id, "client": {"name": package, "version": version}}
    }))});
    let build =
        json!({"scenarios": cases.map(|(id, _, _)| json!({"id": id, "status": "implemented"}))});
    let (code, matrix) = generated(
        &tree,
        &[
            ("write-and-validate-scenarios", &scenarios),
            ("build-the-fake", &build),
            ("run-acceptance", &acceptance),
        ],
    );
    assert_eq!(code, Some(0), "{matrix}");
    for (id, evidence) in [
        (
            "secret-set",
            "passed with Azure.Security.KeyVault.Secrets 4.12.0 on runner dotnet-keyvault; \
             suite dependencies: Azure.Core 1.64.0, Azure.Security.KeyVault.Keys 4.8.0",
        ),
        (
            "key-create",
            "passed with Azure.Security.KeyVault.Keys 4.8.0 on runner dotnet-keyvault; \
             suite dependencies: Azure.Core 1.64.0, Azure.Security.KeyVault.Secrets 4.12.0",
        ),
        (
            "secret-get",
            "passed with azure-keyvault-secrets 4.12.0 on runner python-secrets",
        ),
    ] {
        let expected = format!("| `{id}` | Supported | Required. Acceptance: {evidence}. |");
        assert!(
            matrix.lines().any(|line| line == expected),
            "{expected}\n{matrix}"
        );
    }
}

/// A case whose client name or version is blank credits no release, even when the runner reports
/// the same blank entry; the row shows only the outcome.
pub(crate) fn coverage_credits_no_blank_client_release() {
    let tree = Tree::new("docs-blank-client");
    let image = format!("sha256:{}", "c".repeat(64));
    let blank_package = json!({
        "name": "dotnet-secrets",
        "image": image,
        "versions": {"": "4.12.0", "Azure.Core": "1.64.0"}
    });
    let blank_version = json!({
        "name": "python-secrets",
        "image": image,
        "versions": {"azure-keyvault-secrets": " ", "azure-core": "1.41.0"}
    });
    let acceptance = json!({
        "clients": [&blank_package, &blank_version],
        "scenarios": [
            {"id": "blank-package", "outcome": "passed", "runner": &blank_package},
            {"id": "blank-version", "outcome": "passed", "runner": &blank_version}
        ]
    });
    let cases = [
        ("blank-package", "", "4.12.0"),
        ("blank-version", "azure-keyvault-secrets", " "),
    ];
    let scenarios = json!({"scenarios": cases.map(|(id, package, version)| json!({
        "locked": true, "required": true,
        "case": {"id": id, "client": {"name": package, "version": version}}
    }))});
    let build =
        json!({"scenarios": cases.map(|(id, _, _)| json!({"id": id, "status": "implemented"}))});
    let (code, matrix) = generated(
        &tree,
        &[
            ("write-and-validate-scenarios", &scenarios),
            ("build-the-fake", &build),
            ("run-acceptance", &acceptance),
        ],
    );
    assert_eq!(code, Some(0), "{matrix}");
    for (id, _, _) in cases {
        let expected = format!("| `{id}` | Supported | Required. Acceptance: passed. |");
        assert!(
            matrix.lines().any(|line| line == expected),
            "{expected}\n{matrix}"
        );
    }
}

/// The matrix in the fixture tested-clients page is the one the command generates from the step's
/// inputs, and the output records its hash.
pub(crate) fn coverage_matrix_is_generated() {
    let tree = Tree::new("docs-generated");
    let (code, matrix) = generated(&tree, &[]);
    assert_eq!(code, Some(0), "{matrix}");
    let page = fs::read_to_string(tree.work().join(CLIENTS)).unwrap();
    assert!(page.contains(&matrix), "the fixture page holds:\n{page}");
    for line in [
        "| `rg-delete` | Supported | Required. Acceptance: passed. |",
        "| `rg-created-vs-existing` | Not implemented | Open in the locked scenarios",
        "| Unsupported | The use case deletes an empty group",
    ] {
        assert!(matrix.contains(line), "`{line}` isn't in:\n{matrix}");
    }

    let mut hashed = fixture(STEP);
    hashed["matrix_sha256"] = json!("1".repeat(64));
    tree.check(STEP, &hashed)
        .names("write-service-docs: matrix-hash: ");

    // A rebuilt fake that no longer implements rg-delete makes the page's matrix stale.
    let mut build = fixture("build-the-fake");
    for entry in build["scenarios"].as_array_mut().unwrap() {
        if entry["id"] == "rg-delete" {
            entry["status"] = json!("not-implemented");
            entry["tests"] = json!([]);
            entry["reason"] = json!("Held for scenario review: the poller's terminal state.");
        }
    }
    let checked = tree.check_with(STEP, &fixture(STEP), &[("build-the-fake", &build)]);
    checked.names("write-service-docs: matrix-stale: ");
    checked.names("write-service-docs: matrix-missing-reason: rg-delete");

    // An in-scope item the scenarios mark unsupported gets an Unsupported row with its sources.
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenarios["unsupported"] = json!([{
        "item": "ResourceGroups_List",
        "reason": "No use case lists groups in this build.",
        "sources": ["https://learn.microsoft.com/rest/api/resources/resource-groups/list"]
    }]);
    let (code, matrix) = generated(&tree, &[("write-and-validate-scenarios", &scenarios)]);
    assert_eq!(code, Some(0), "{matrix}");
    let row = "| ResourceGroups_List | Unsupported | No use case lists groups in this build. Sources: https://learn.microsoft.com/rest/api/resources/resource-groups/list |";
    assert!(matrix.contains(row), "`{row}` isn't in:\n{matrix}");
    tree.check_with(
        STEP,
        &fixture(STEP),
        &[("write-and-validate-scenarios", &scenarios)],
    )
    .names("write-service-docs: matrix-missing-unsupported: ResourceGroups_List");
}

/// Discovery that records the scope's `ResourceGroups_List` under `external_operations` as
/// `provider`'s.
fn recorded_as(provider: &str) -> Value {
    let mut discovery = fixture("discover-behavior");
    discovery["external_operations"] = json!([{
        "name": "ResourceGroups_List",
        "method": "GET",
        "path": "/subscriptions/{subscriptionId}/resourcegroups",
        "provided_by": provider,
        "sources": [],
    }]);
    discovery
}

/// Each operation another service provides has one Provided by row, from discovery's
/// `external_operations` or `dependencies`, under the service the scope's `provided_by` agrees
/// on.
pub(crate) fn provided_operations_have_rows() {
    let tree = Tree::new("docs-provided-rows");
    // An operation that select-scope and discovery both leave to another service gets a
    // Provided by row, not an uncovered one.
    let mut scope = fixture("select-scope");
    scope["operations"][2]["provided_by"] = json!("Microsoft Entra ID");
    let agreed = recorded_as("entra");
    let inputs = [("select-scope", &scope), ("discover-behavior", &agreed)];
    let (code, matrix) = generated(&tree, &inputs);
    assert_eq!(code, Some(0), "{matrix}");
    let row = "| `ResourceGroups_List` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |";
    assert!(matrix.contains(row), "`{row}` isn't in:\n{matrix}");
    tree.check_with(STEP, &fixture(STEP), &inputs)
        .names("write-service-docs: matrix-missing-provided: ResourceGroups_List");

    // An operation only select-scope gives a provider stays this service's, so it has no row.
    let (code, matrix) = generated(&tree, &[("select-scope", &scope)]);
    assert_eq!(code, Some(0), "{matrix}");
    assert!(
        !matrix.contains("| `ResourceGroups_List` | Provided by"),
        "{matrix}"
    );

    // One that only discovery records as another service's gets a row, as does every operation
    // discovery records under external_operations, in scope or not.
    let mut discovery = fixture("discover-behavior");
    discovery["external_operations"] = json!([
        {
            "name": "ResourceGroups_List",
            "method": "GET",
            "path": "/subscriptions/{subscriptionId}/resourcegroups",
            "provided_by": "Azure Resource Manager",
            "sources": [],
        },
        {
            "name": "Token",
            "method": "POST",
            "path": "/{tenant}/oauth2/v2.0/token",
            "provided_by": "Microsoft Entra ID",
            "sources": [],
        },
    ]);
    let (code, matrix) = generated(&tree, &[("discover-behavior", &discovery)]);
    assert_eq!(code, Some(0), "{matrix}");
    for row in [
        "| `ResourceGroups_List` | Provided by [Azure Resource Manager](../arm/README.md) |",
        "| `Token` | Provided by [Microsoft Entra ID](../entra/README.md) |",
    ] {
        assert!(matrix.contains(row), "`{row}` isn't in:\n{matrix}");
    }
    assert_eq!(
        matrix.matches("`ResourceGroups_List`").count(),
        1,
        "{matrix}"
    );
    let checked = tree.check_with(STEP, &fixture(STEP), &[("discover-behavior", &discovery)]);
    checked.names("write-service-docs: matrix-missing-provided: ResourceGroups_List");
    checked.names("write-service-docs: matrix-missing-provided: Token");

    // A request the fake itself makes to another service, which discovery records under
    // dependencies, gets the same row.
    let mut dependent = fixture("discover-behavior");
    dependent["dependencies"] = json!([{
        "name": "Keys",
        "method": "GET",
        "path": "/{tenant}/discovery/v2.0/keys",
        "provided_by": "entra",
        "purpose": "Validates the bearer token's signature.",
        "sources": [],
    }]);
    let (code, matrix) = generated(&tree, &[("discover-behavior", &dependent)]);
    assert_eq!(code, Some(0), "{matrix}");
    let row = "| `Keys` | Provided by [Microsoft Entra ID](../entra/README.md) |";
    assert!(matrix.contains(row), "`{row}` isn't in:\n{matrix}");
    tree.check_with(STEP, &fixture(STEP), &[("discover-behavior", &dependent)])
        .names("write-service-docs: matrix-missing-provided: Keys");

    // A scope written before operations had a method and path names them in the operation's
    // name. Its operation and the discovery entry it joins to share one row.
    let mut scope = fixture("select-scope");
    let operation = scope["operations"][2].as_object_mut().unwrap();
    operation.remove("method");
    operation.remove("path");
    operation.insert(
        "name".to_owned(),
        json!("List groups GET /subscriptions/{subscriptionId}/resourcegroups"),
    );
    let (code, matrix) = generated(
        &tree,
        &[("select-scope", &scope), ("discover-behavior", &discovery)],
    );
    assert_eq!(code, Some(0), "{matrix}");
    assert_eq!(
        matrix
            .matches("Provided by [Azure Resource Manager]")
            .count(),
        1,
        "{matrix}"
    );
}

/// The coverage matrix belongs on the service's tested-clients page, `clients.md`, beside its
/// root page: a matrix on the root page alone is missing.
pub(crate) fn matrix_belongs_on_the_evidence_page() {
    let tree = Tree::new("docs-matrix-page");
    tree.check(STEP, &fixture(STEP)).passes(STEP);
    let evidence = tree.work().join(CLIENTS);
    let text = fs::read_to_string(&evidence).unwrap();
    let block = &text[text.find("<!-- coverage-matrix:start -->").unwrap()..];
    tree.edit(DOC, "## Reference", &format!("{block}\n## Reference"));
    fs::write(&evidence, text.replace(block, "")).unwrap();
    tree.check(STEP, &fixture(STEP))
        .names(&format!("write-service-docs: matrix-missing: {CLIENTS}"));
}

/// The tested-clients page with the coverage matrix generated from `inputs`, and the docs output
/// that records it and `links`.
fn page_with(tree: &Tree, inputs: &[(&str, &Value)], links: &[&str]) -> Value {
    let (code, matrix) = generated(tree, inputs);
    assert_eq!(code, Some(0), "{matrix}");
    let page = fs::read_to_string(tree.work().join(CLIENTS)).unwrap();
    let start = page.find("<!-- coverage-matrix:start -->\n").unwrap() + 31;
    let end = page.find("<!-- coverage-matrix:end -->").unwrap();
    let page = format!("{}{matrix}{}", &page[..start], &page[end..]);
    fs::write(tree.work().join(CLIENTS), page).unwrap();
    let mut docs = fixture(STEP);
    docs["matrix_sha256"] = json!(sha256(matrix.as_bytes()));
    for target in links {
        docs["links"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "target": target, "kind": "relative" }));
    }
    docs
}

/// A provider resolves through `docs/services/services.yaml` by its short name, display name, or
/// a listed alias. Its row shows the display name and links `../<short>/README.md`, which needn't exist
/// yet: the stack-top link check proves it. An unregistered provider fails.
pub(crate) fn provided_rows_use_the_registry() {
    let tree = Tree::new("docs-provided");
    let mut scope = fixture("select-scope");
    scope["operations"][2]["provided_by"] = json!(" microsoft graph EMULATOR ");
    let discovery = recorded_as("graph");
    let inputs = [("select-scope", &scope), ("discover-behavior", &discovery)];
    let (code, matrix) = generated(&tree, &inputs);
    assert_eq!(code, Some(0), "{matrix}");
    let row = "| `ResourceGroups_List` | Provided by [Microsoft Graph](../graph/README.md) | Microsoft Graph serves this operation; this service's build doesn't implement it. |";
    assert!(matrix.contains(row), "`{row}` isn't in:\n{matrix}");
    assert!(!tree.work().join("docs/services/graph/README.md").exists());
    let docs = page_with(&tree, &inputs, &["../graph/README.md"]);
    let passed = tree.check_with(STEP, &docs, &inputs);
    assert_eq!(passed.code, Some(0), "{}{}", passed.stdout, passed.stderr);

    scope["operations"][2]["provided_by"] = json!("arm");
    let discovery = recorded_as("Azure Resource Manager");
    let (code, matrix) = generated(
        &tree,
        &[("select-scope", &scope), ("discover-behavior", &discovery)],
    );
    assert_eq!(code, Some(0), "{matrix}");
    assert!(
        matrix.contains(
            "| `ResourceGroups_List` | Provided by [Azure Resource Manager](../arm/README.md) |"
        ),
        "{matrix}"
    );

    // A name the registry doesn't list fails, in the matrix and in the check.
    scope["operations"][2]["provided_by"] = json!("Contoso Directory");
    let discovery = recorded_as("Contoso Directory");
    let inputs = [("select-scope", &scope), ("discover-behavior", &discovery)];
    let unregistered = matrix_run(&tree, &inputs);
    unregistered
        .names("write-service-docs: provider-unregistered: ResourceGroups_List: Contoso Directory");
    tree.check_with(STEP, &fixture(STEP), &inputs)
        .names("write-service-docs: provider-unregistered: ResourceGroups_List: Contoso Directory");

    // Only a registered service's page is left to the stack-top check; another missing page
    // beside this one is still broken.
    let docs = page_with(&tree, &[], &[]);
    let mut page = fs::read_to_string(tree.work().join(DOC)).unwrap();
    page.push_str("\nSee [the old page](resource-group.md).\n");
    fs::write(tree.work().join(DOC), page).unwrap();
    let mut docs = docs;
    docs["links"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "target": "resource-group.md", "kind": "relative" }));
    tree.check(STEP, &docs)
        .names("write-service-docs: link-broken: resource-group.md");
}

/// `prompts --service-links DIR` fails on any link in a service's pages whose target file or
/// heading is missing, on a folder the registry doesn't name or that has no root page, on a page
/// left beside the folders, and on a name the registry gives two services. The
/// repository's own service pages pass, so the top of a published stack proves every Provided
/// by link.
pub(crate) fn service_links_resolve() {
    let tree = Tree::new("docs-service-links");
    let dir = tree.root.join("files").join("services");
    fs::create_dir_all(dir.join("entra").join("images")).unwrap();
    fs::create_dir_all(dir.join("graph")).unwrap();
    fs::write(
        dir.join("services.yaml"),
        "services:\n  - short: entra\n    name: Microsoft Entra ID\n    source: https://learn.microsoft.com/en-us/entra/fundamentals/what-is-entra\n    aliases: []\n  - short: graph\n    name: Microsoft Graph\n    source: https://learn.microsoft.com/en-us/graph/overview\n    aliases: [Microsoft Graph emulator]\n",
    )
    .unwrap();
    fs::write(dir.join("entra").join("images").join("sign-in.png"), b"png").unwrap();
    fs::write(
        dir.join("entra").join("README.md"),
        "# Microsoft Entra ID\n\n![Sign-in](images/sign-in.png) [Tokens](tokens.md) [Graph](../graph/README.md#users) [Learn](https://learn.microsoft.com/) [Top](#top)\n",
    )
    .unwrap();
    // A page beside the root page covers one aspect of the service, and its links count too.
    fs::write(
        dir.join("entra").join("tokens.md"),
        "# Tokens\n\n[Entra](README.md) [Keys](keys.md)\n",
    )
    .unwrap();
    let dir_arg = dir.display().to_string();
    let broken = tree.prompts(&["--service-links", &dir_arg]);
    broken.names("service-links: link-broken: entra/README.md: ../graph/README.md#users");
    broken.names("service-links: link-broken: entra/tokens.md: keys.md");
    broken.names("service-links: page-missing: graph/README.md");
    assert_eq!(broken.stderr.lines().count(), 3, "{}", broken.stderr);

    fs::write(dir.join("entra").join("keys.md"), "# Keys\n").unwrap();
    fs::write(
        dir.join("graph").join("README.md"),
        "# Microsoft Graph\n\n[Entra](../entra/README.md)\n",
    )
    .unwrap();
    // The Graph page exists now, but it has no heading the fragment names.
    let headless = tree.prompts(&["--service-links", &dir_arg]);
    headless.names("service-links: heading-missing: entra/README.md: ../graph/README.md#users");
    assert_eq!(headless.stderr.lines().count(), 1, "{}", headless.stderr);
    fs::write(
        dir.join("graph").join("README.md"),
        "# Microsoft Graph\n\n[Entra](../entra/README.md) [Groups](#users-and-groups-1)\n\n## Users\n\n```console\n# users-in-a-code-block\n```\n\n## Users and `groups`\n\n## [Users](https://learn.microsoft.com/) and groups\n",
    )
    .unwrap();
    let passed = tree.prompts(&["--service-links", &dir_arg]);
    assert_eq!(passed.code, Some(0), "{}{}", passed.stdout, passed.stderr);

    // A page left beside the folders, such as the page a service had before it had a folder.
    fs::write(dir.join("graph.md"), "# Microsoft Graph\n").unwrap();
    let leftover = tree.prompts(&["--service-links", &dir_arg]);
    leftover.names("service-links: page-misplaced: graph.md");
    assert_eq!(leftover.stderr.lines().count(), 1, "{}", leftover.stderr);
    fs::remove_file(dir.join("graph.md")).unwrap();

    fs::create_dir_all(dir.join("contoso")).unwrap();
    fs::write(dir.join("contoso").join("README.md"), "# Contoso\n").unwrap();
    tree.prompts(&["--service-links", &dir_arg])
        .names("service-links: page-unregistered: contoso");
    fs::remove_dir_all(dir.join("contoso")).unwrap();

    let registry = fs::read_to_string(dir.join("services.yaml")).unwrap();
    fs::write(
        dir.join("services.yaml"),
        registry.replace(
            "aliases: [Microsoft Graph emulator]",
            "aliases: [microsoft entra id]",
        ),
    )
    .unwrap();
    tree.prompts(&["--service-links", &dir_arg])
        .names("service-links: registry-duplicate: microsoft entra id");

    // Two entries with one short name would share one page.
    fs::write(
        dir.join("services.yaml"),
        format!("{registry}  - short: graph\n    name: Graph Two\n    aliases: []\n"),
    )
    .unwrap();
    tree.prompts(&["--service-links", &dir_arg])
        .names("service-links: registry-duplicate: graph");

    let repository = repo().join("docs").join("services").display().to_string();
    let repository = tree.prompts(&["--service-links", &repository]);
    assert_eq!(
        repository.code,
        Some(0),
        "{}{}",
        repository.stdout,
        repository.stderr
    );
}
/// `prompts --service-links DIR` finds a heading by its anchor, as the link rule
/// of `cargo xtask lint-content` does: from the text a reader sees, so emphasis marks, a
/// character reference's letters, and a reference link's label aren't part of it, while
/// underscores that mark no emphasis stay. A heading above a line of `-`, an element's `id`, and
/// a heading in a block quote are anchors too, and a fragment's `%` escapes are decoded before
/// it is compared. A `#` line inside a fence in a block quote is code, not a heading, a fence
/// in a list item ends with the item, a line of `-` after a block quote is no underline for the
/// text above the quote, an `id` in an HTML comment names nothing while one after the comment in
/// the same HTML block does, an `id` with spaces around its `=` counts while `id=` inside another
/// attribute's value doesn't. HTML is read as tags and comments together, so `<!--` inside a
/// quoted attribute value opens no comment and hides neither its element's `id` nor the next
/// line's, while `-->` inside a quoted value in a comment ends the comment. An `id` matches in
/// lowercase, as GitHub writes it, a fragment's `%+A` is no escape, and HTML in an image's
/// description names nothing while an element beside the image does. A repeated heading takes the
/// next suffix that no heading took, as `setup-2` after `Setup` and `Setup-1`, and a slug keeps
/// only Unicode word characters, so `½` is no part of it. A footnote reference in a heading reads
/// as the footnote's number, and its label matches the definition in any case, so `Case[^NOTE]`
/// with a `[^note]` definition is `case1`. A fragment that names no anchor still fails, and so
/// does a suffix that no heading took.
pub(crate) fn service_links_follow_github_anchors() {
    let tree = Tree::new("docs-service-anchors");
    let dir = tree.root.join("files").join("services");
    fs::create_dir_all(dir.join("entra")).unwrap();
    fs::create_dir_all(dir.join("graph")).unwrap();
    fs::write(
        dir.join("services.yaml"),
        "services:\n  - short: entra\n    name: Microsoft Entra ID\n    aliases: []\n  - short: graph\n    name: Microsoft Graph\n    aliases: []\n",
    )
    .unwrap();
    fs::write(
        dir.join("graph").join("README.md"),
        "# Microsoft Graph\n\n## The _emphasized_ users\n\n## Users &amp; groups\n\n## A [reference link][entra] heading\n\nApplications\n------------\n\n<a id=\"pinned\"></a>\n\n## foo__bar\n\n## Caf\u{e9}\n\n> ## Quoted heading\n>\n> ```markdown\n> # Ghost\n> ```\n\n- Item\n\n  ~~~\n  code\n# After a list fence\n\nIntro\n> ~~~\n> code\n> ~~~\n---\n\n<div>\n<!-- <a id=\"noted\"></a> -->\n<span id=\"after-a-comment\"></span>\n</div>\n\n<a id = \"release\"></a>\n<span title=\" id=phantom \"></span>\n\n<div>\n<span title=\"<!--\" id=\"released\"></span>\n<span id=\"next\"></span>\n<!-- <span title=\"-->\" id=\"cut\"></span> -->\n<span id=\"literal%+A\"></span><span id=\"Mixed\"></span>\n</div>\n\nAn ![<span id=\"ghost-icon\">icon</span>](icon.png) and <span id=\"beside-icon\"></span>\n\n## Setup\n\n## Setup-1\n\nSetup\n-----\n\n## \u{bd} off\n\n## Case[^NOTE]\n\n[entra]: ../entra/README.md\n\n[^note]: Body.\n",
    )
    .unwrap();
    fs::write(dir.join("graph").join("icon.png"), b"").unwrap();
    let graph = "../graph/README.md";
    let fragments = [
        "the-emphasized-users",
        "users--groups",
        "a-reference-link-heading",
        "applications",
        "pinned",
        "foo__bar",
        "caf%C3%A9",
        "quoted-heading",
        "ghost",
        "after-a-list-fence",
        "intro",
        "after-a-comment",
        "noted",
        "release",
        "phantom",
        "released",
        "next",
        "cut",
        "literal%+A",
        "mixed",
        "ghost-icon",
        "beside-icon",
        "setup-2",
        "setup-3",
        "-off",
        "case1",
        "casenote",
        "gone",
    ];
    let links: Vec<String> = fragments
        .iter()
        .map(|fragment| format!("[{fragment}]({graph}#{fragment})"))
        .collect();
    fs::write(
        dir.join("entra").join("README.md"),
        format!("# Microsoft Entra ID\n\n{}\n", links.join(" ")),
    )
    .unwrap();

    let checked = tree.prompts(&["--service-links", &dir.display().to_string()]);
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#ghost"
    ));
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#intro"
    ));
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#noted"
    ));
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#phantom"
    ));
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#cut"
    ));
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#ghost-icon"
    ));
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#setup-3"
    ));
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#casenote"
    ));
    checked.names(&format!(
        "service-links: heading-missing: entra/README.md: {graph}#gone"
    ));
    assert_eq!(checked.stderr.lines().count(), 9, "{}", checked.stderr);
}
/// `prompts --service-links DIR` reads a link's path as written: a `%` escape in it names those
/// characters in a file name beside the page, so a path whose escapes spell an absolute path, or
/// a path that starts with two separators as a network path does, is a missing file next to the
/// page and nothing outside the folder is read. A fragment's escapes are still decoded.
pub(crate) fn service_links_keep_escaped_paths_relative() {
    let tree = Tree::new("docs-service-escaped-paths");
    let dir = tree.root.join("files").join("services");
    fs::create_dir_all(dir.join("entra")).unwrap();
    fs::create_dir_all(dir.join("graph")).unwrap();
    fs::write(
        dir.join("services.yaml"),
        "services:\n  - short: entra\n    name: Microsoft Entra ID\n    aliases: []\n  - short: graph\n    name: Microsoft Graph\n    aliases: []\n",
    )
    .unwrap();
    fs::write(
        dir.join("graph").join("README.md"),
        "# Microsoft Graph\n\n## Caf\u{e9}\n",
    )
    .unwrap();
    let outside = tree.root.join("outside.md");
    fs::write(&outside, "# Secret\n").unwrap();
    let outside = fs::canonicalize(&outside).unwrap().display().to_string();
    // On Windows the canonical path is already `\\?\C:\...`.
    let network = if outside.starts_with(r"\\") {
        outside.clone()
    } else {
        format!("/{outside}")
    };
    let escaped = |path: &str| {
        path.bytes().fold(String::new(), |mut escaped, byte| {
            write!(escaped, "%{byte:02X}").unwrap();
            escaped
        })
    };
    let absolute = escaped(&outside);
    let network = format!("{}#secret", escaped(&network));
    fs::write(
        dir.join("entra").join("README.md"),
        format!(
            "# Microsoft Entra ID\n\n[a]({absolute}) [b]({network}) [c](../graph/README.md#caf%C3%A9)\n"
        ),
    )
    .unwrap();

    let checked = tree.prompts(&["--service-links", &dir.display().to_string()]);
    checked.names(&format!(
        "service-links: link-broken: entra/README.md: {absolute}"
    ));
    checked.names(&format!(
        "service-links: link-broken: entra/README.md: {network}"
    ));
    assert_eq!(checked.stderr.lines().count(), 2, "{}", checked.stderr);
}
/// Every implemented scenario has a Supported row, and every unimplemented one shows the
/// build's reason.
pub(crate) fn matrix_covers_every_scenario() {
    let tree = Tree::new("docs-rows");
    let page = fs::read_to_string(tree.work().join(CLIENTS)).unwrap();
    let row = page
        .lines()
        .find(|line| line.starts_with("| `rg-delete` |"))
        .unwrap()
        .to_owned();
    tree.edit(CLIENTS, &format!("{row}\n"), "");
    tree.check(STEP, &fixture(STEP))
        .names("write-service-docs: matrix-missing-scenario: rg-delete");

    let tree = Tree::new("docs-reason");
    let page = fs::read_to_string(tree.work().join(CLIENTS)).unwrap();
    let row = page
        .lines()
        .find(|line| line.starts_with("| `rg-created-vs-existing` |"))
        .unwrap()
        .to_owned();
    tree.edit(
        CLIENTS,
        &row,
        "| `rg-created-vs-existing` | Not implemented | Later. |",
    );
    tree.check(STEP, &fixture(STEP))
        .names("write-service-docs: matrix-missing-reason: rg-created-vs-existing");
}

/// Each listed screenshot is a PNG on disk with the recorded checksum, shown in the page with alt
/// text that says its values are fictional, and each page has both themes.
pub(crate) fn screenshots_match_their_record() {
    let tree = Tree::new("docs-images");
    fs::remove_file(tree.work().join(LIGHT)).unwrap();
    tree.check(STEP, &fixture(STEP))
        .names(&format!("write-service-docs: image-missing: {LIGHT}"));

    let tree = Tree::new("docs-checksum");
    let mut bytes = fs::read(tree.work().join(LIGHT)).unwrap();
    bytes.push(0);
    fs::write(tree.work().join(LIGHT), bytes).unwrap();
    tree.check(STEP, &fixture(STEP))
        .names(&format!("write-service-docs: image-checksum: {LIGHT}"));

    let tree = Tree::new("docs-alt");
    tree.edit(
        GUIDE,
        "![The Resource groups page in the light theme, listing two fictional resource groups]",
        "![]",
    );
    tree.check(STEP, &fixture(STEP))
        .names(&format!("write-service-docs: image-alt-missing: {LIGHT}"));

    // The alt text says the values the image shows are fictional.
    let tree = Tree::new("docs-alt-fictional");
    let real = "The Resource groups page in the light theme, listing two resource groups";
    tree.edit(
        GUIDE,
        "![The Resource groups page in the light theme, listing two fictional resource groups]",
        &format!("![{real}]"),
    );
    let mut docs = fixture(STEP);
    docs["screenshots"][0]["alt"] = json!(real);
    tree.check(STEP, &docs).names(&format!(
        "write-service-docs: image-alt-not-fictional: {LIGHT}"
    ));

    let tree = Tree::new("docs-theme");
    let mut light_only = fixture(STEP);
    light_only["screenshots"][1]["theme"] = json!("light");
    tree.check(STEP, &light_only)
        .names("write-service-docs: theme-missing: Resource groups: dark");

    // An image from outside the service's folder or from another host is unlisted too.
    let elsewhere = Tree::new("docs-elsewhere");
    elsewhere.edit(
        DOC,
        "## Reference",
        "![Reused](../../services.md)\n\n![Remote](https://example.com/page.png)\n\n## Reference",
    );
    let mut docs = fixture(STEP);
    for target in ["../../services.md", "https://example.com/page.png"] {
        let kind = if target.contains("://") {
            "external"
        } else {
            "relative"
        };
        docs["links"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "target": target, "kind": kind }));
    }
    let checked = elsewhere.check(STEP, &docs);
    checked.names("write-service-docs: image-unlisted: docs/services.md");
    checked.names("write-service-docs: image-unlisted: https://example.com/page.png");

    let mut unrecorded = fixture(STEP);
    unrecorded.as_object_mut().unwrap().remove("capture");
    tree.check(STEP, &unrecorded)
        .names("write-service-docs: evidence-missing: ");

    // Screenshots go in the `images` folder beside the service's root page.
    let old = "docs/images/services/resource-groups/resource-groups-light.png";
    let mut beside_the_page = fixture(STEP);
    beside_the_page["screenshots"][0]["path"] = json!(old);
    tree.check(STEP, &beside_the_page)
        .names(&format!("write-service-docs: image-outside: {old}"));
}

/// A service with no Portal page records why, invents no image, and shows none.
pub(crate) fn no_portal_page_records_why() {
    let tree = Tree::new("docs-none");
    let mut page = fs::read_to_string(tree.work().join(GUIDE)).unwrap();
    page = page
        .lines()
        .filter(|line| !line.starts_with("![") && !line.starts_with("Open the **Resource groups**"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(tree.work().join(GUIDE), page).unwrap();
    let mut docs = without_screenshots();
    docs["links"]
        .as_array_mut()
        .unwrap()
        .retain(|link| !link["target"].as_str().unwrap().starts_with("images/"));
    let no_pages = scope_with_pages(&[]);
    let no_pages = [("select-scope", &no_pages)];
    tree.check_with(STEP, &docs, &no_pages).passes(STEP);

    // The scope's empty list is the only reason `none` accepts.
    for reason in ["none:", "none: The Portal has no resource groups page yet."] {
        let mut other = docs.clone();
        other["screenshots"] = json!(reason);
        tree.check_with(STEP, &other, &no_pages)
            .names("write-service-docs: schema-invalid: /screenshots");
    }

    let shown = Tree::new("docs-none-shown");
    shown
        .check_with(STEP, &without_screenshots(), &no_pages)
        .names(&format!("write-service-docs: image-unlisted: {LIGHT}"));
}

/// The scope lists the service's Portal pages from contract 4 on. The docs step captures each
/// listed page in both themes, captures no page the scope doesn't list, and records `none`
/// only when the scope lists no page.
pub(crate) fn portal_pages_come_from_the_scope() {
    let tree = Tree::new("docs-portal-pages");
    let mut unlisted = fixture("select-scope");
    unlisted.as_object_mut().unwrap().remove("portal_pages");
    tree.check_under(Some("4"), "select-scope", &unlisted, &[])
        .names("select-scope: evidence-missing: ");
    tree.check_under(Some("3"), "select-scope", &unlisted, &[])
        .passes("select-scope");

    tree.check(STEP, &without_screenshots())
        .names("write-service-docs: screenshots-missing: Resource groups");

    let two = scope_with_pages(&["Resource groups", "Deployments"]);
    let checked = tree.check_with(STEP, &fixture(STEP), &[("select-scope", &two)]);
    checked.names("write-service-docs: theme-missing: Deployments: light");
    checked.names("write-service-docs: theme-missing: Deployments: dark");

    tree.check_with(
        STEP,
        &fixture(STEP),
        &[("select-scope", &scope_with_pages(&[]))],
    )
    .names("write-service-docs: portal-page-unlisted: Resource groups");
}

/// The page shows a command that writes data and one that reads it back, each calling a scope
/// operation of that kind with its method and a path its template matches, in a `console` block
/// followed by the output it printed.
pub(crate) fn page_shows_its_commands() {
    let tree = Tree::new("docs-commands");
    let mut reads_only = fixture(STEP);
    reads_only["commands"]
        .as_array_mut()
        .unwrap()
        .retain(|command| command["purpose"] == "read");
    tree.check(STEP, &reads_only)
        .names("write-service-docs: command-missing: write");

    let mut wrong_kind = fixture(STEP);
    wrong_kind["commands"][1]["operation"] = json!("ResourceGroups_Delete");
    tree.check(STEP, &wrong_kind)
        .names("write-service-docs: command-purpose: ResourceGroups_Delete");

    let mut unknown = fixture(STEP);
    unknown["commands"][0]["operation"] = json!("ResourceGroups_Update");
    tree.check(STEP, &unknown)
        .names("write-service-docs: command-operation-unknown: ResourceGroups_Update");

    // Output the page doesn't show as the command printed it fails.
    let mut retyped = fixture(STEP);
    retyped["commands"][1]["output"] = json!("{\"value\":[]}");
    tree.check(STEP, &retyped)
        .names("write-service-docs: command-not-shown: curl -s -X GET");

    // So does a command shown outside a `console` block.
    let unfenced = Tree::new("docs-commands-unfenced");
    unfenced.edit(
        SEED,
        "```console\n$ curl -s -X PUT",
        "```text\n$ curl -s -X PUT",
    );
    unfenced
        .check(STEP, &fixture(STEP))
        .names("write-service-docs: command-not-shown: curl -s -X PUT");

    // Each command names its operation's method and a path its operation's template matches.
    let rewritten = |name: &str, index: usize, from: &str, to: &str| {
        let tree = Tree::new(name);
        let mut docs = fixture(STEP);
        let command = docs["commands"][index]["command"]
            .as_str()
            .unwrap()
            .to_owned();
        let changed = command.replacen(from, to, 1);
        let page = if index == 0 { SEED } else { GUIDE };
        tree.edit(page, &format!("$ {command}\n"), &format!("$ {changed}\n"));
        docs["commands"][index]["command"] = json!(changed);
        tree.check(STEP, &docs)
    };
    rewritten("docs-command-method", 0, "-X PUT", "-X POST")
        .names("write-service-docs: command-method-missing: ResourceGroups_CreateOrUpdate");
    rewritten("docs-command-default", 1, "-X GET ", "")
        .names("write-service-docs: command-method-missing: ResourceGroups_List");
    rewritten(
        "docs-command-path",
        0,
        "/contoso-test-rg?",
        "/contoso-test-rg/tags?",
    )
    .names("write-service-docs: command-path-mismatch: ResourceGroups_CreateOrUpdate");
    rewritten(
        "docs-command-list-path",
        1,
        "/resourcegroups?",
        "/resourcegroups/contoso-test-rg?",
    )
    .names("write-service-docs: command-path-mismatch: ResourceGroups_List");
    rewritten(
        "docs-command-cli",
        1,
        "curl -s -X GET \"$ENDPOINT",
        "az rest --method get --url \"$ENDPOINT",
    )
    .passes(STEP);
}

/// A command may call a platform management route that `docs/management.md` documents, written
/// as its method and path, instead of a scope operation: a service whose data only the
/// management API writes still shows a write. The route must be documented, its method must
/// fit the command's purpose, and the command names that method and sends that path.
pub(crate) fn commands_may_call_documented_management_routes() {
    const ROUTE: &str = "POST /api/management/tenants";
    const SCOPED: &str = "-X PUT \"$ENDPOINT/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups/contoso-test-rg?api-version=2022-09-01\"";
    const ROUTED: &str = "-X POST \"$ENDPOINT/api/management/tenants\"";
    let tree = Tree::new("docs-commands-management");
    let write = fixture(STEP)["commands"][0]["command"]
        .as_str()
        .unwrap()
        .to_owned();
    let routed = write.replacen(SCOPED, ROUTED, 1);
    tree.edit(SEED, &format!("$ {write}\n"), &format!("$ {routed}\n"));
    let calling = |command: &str| {
        let mut docs = fixture(STEP);
        docs["commands"][0]["operation"] = json!(ROUTE);
        docs["commands"][0]["command"] = json!(command);
        docs
    };
    let docs = calling(&routed);
    tree.check(STEP, &docs).names(&format!(
        "write-service-docs: command-operation-unknown: {ROUTE}"
    ));

    fs::write(
        tree.work().join("docs/management.md"),
        "`azure-double tenant import --document tenant.json` creates a tenant, and \
         `POST /api/management/tenants` with the body `{\"document\": {...}}` does the same.\n",
    )
    .unwrap();
    tree.check(STEP, &docs).passes(STEP);

    // The command names the route's method and sends the route's path.
    let posted = routed.replacen("-X POST", "-X PUT", 1);
    tree.edit(SEED, &format!("$ {routed}\n"), &format!("$ {posted}\n"));
    tree.check(STEP, &calling(&posted)).names(&format!(
        "write-service-docs: command-method-missing: {ROUTE}"
    ));
    let elsewhere = routed.replacen("/tenants", "/tenants/contoso", 1);
    tree.edit(SEED, &format!("$ {posted}\n"), &format!("$ {elsewhere}\n"));
    tree.check(STEP, &calling(&elsewhere)).names(&format!(
        "write-service-docs: command-path-mismatch: {ROUTE}"
    ));
    tree.edit(SEED, &format!("$ {elsewhere}\n"), &format!("$ {write}\n"));

    // The route's method still decides what the command can show.
    let mut read = fixture(STEP);
    read["commands"][1]["operation"] = json!(ROUTE);
    tree.check(STEP, &read)
        .names(&format!("write-service-docs: command-purpose: {ROUTE}"));

    // Only a route under /api/management, documented with that method, counts.
    for other in ["PUT /api/management/tenants", "POST /v1.0/groups"] {
        let mut undocumented = fixture(STEP);
        undocumented["commands"][0]["operation"] = json!(other);
        tree.check(STEP, &undocumented).names(&format!(
            "write-service-docs: command-operation-unknown: {other}"
        ));
    }
}

/// Every relative link resolves inside the repository, every link is recorded as checked, and
/// the services page links the page.
pub(crate) fn links_resolve() {
    let tree = Tree::new("docs-links");
    tree.edit(
        DOC,
        "The [services page](../../services.md)",
        "The [services page](../../services.md) and [the portal](../portal.md#pages)",
    );
    let mut docs = fixture(STEP);
    docs["links"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "target": "../portal.md#pages", "kind": "relative" }));
    tree.check(STEP, &docs)
        .names("write-service-docs: link-broken: ../portal.md#pages");

    let tree = Tree::new("docs-unchecked");
    let mut docs = fixture(STEP);
    docs["links"]
        .as_array_mut()
        .unwrap()
        .retain(|link| link["target"] != "../../services.md");
    tree.check(STEP, &docs)
        .names("write-service-docs: link-unchecked: ../../services.md");

    let tree = Tree::new("docs-features");
    tree.edit(
        "docs/services.md",
        "- [Resource groups](services/resource-groups/README.md)\n",
        "",
    );
    tree.check(STEP, &fixture(STEP))
        .names("write-service-docs: services-unlinked: docs/services/resource-groups/README.md");

    // The generated coverage table links the page too, but it isn't the service's catalog row.
    let table = "<!-- coverage:start -->\n| [Resource groups](services/resource-groups/README.md) |\n<!-- coverage:end -->\n";
    let row = "- [Resource groups](services/resource-groups/README.md)\n";
    let tree = Tree::new("docs-counted");
    tree.edit("docs/services.md", row, table);
    tree.check(STEP, &fixture(STEP))
        .names("write-service-docs: services-unlinked: docs/services/resource-groups/README.md");

    let tree = Tree::new("docs-counted-and-listed");
    tree.edit("docs/services.md", row, &format!("{table}{row}"));
    tree.check(STEP, &fixture(STEP)).passes(STEP);
}

/// The page links Microsoft's documentation for each operation in scope and names each pinned
/// client.
pub(crate) fn page_covers_scope() {
    let tree = Tree::new("docs-scope");
    tree.edit(
        OPERATIONS,
        "| ResourceGroups_List | [Resource Groups - List](https://learn.microsoft.com/rest/api/resources/resource-groups/list) |\n",
        "",
    );
    let mut docs = fixture(STEP);
    docs["links"].as_array_mut().unwrap().retain(|link| {
        link["target"] != "https://learn.microsoft.com/rest/api/resources/resource-groups/list"
    });
    tree.check(STEP, &docs)
        .names("write-service-docs: operation-undocumented: ResourceGroups_List");

    let mut scope = fixture("select-scope");
    scope["clients"][0]["package"] = json!("azure-mgmt-resource-groups");
    Tree::new("docs-client")
        .check_with(STEP, &fixture(STEP), &[("select-scope", &scope)])
        .names("write-service-docs: client-undocumented: azure-mgmt-resource-groups");
}

/// Each operation links Microsoft Learn or the REST specification file at the commit the scope
/// pins for it, and each client's endpoint setting links the client's documentation.
pub(crate) fn operation_and_client_links_have_sources() {
    const LIST: &str = "https://learn.microsoft.com/rest/api/resources/resource-groups/list";
    const SPEC: &str = "https://github.com/Azure/azure-rest-api-specs/blob/2e5d83cb6120f521e833f7dfc56f6397592581dd/specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json#L831";
    let relinked = |name: &str, target: &str| {
        let tree = Tree::new(name);
        tree.edit(OPERATIONS, &format!("({LIST})"), &format!("({target})"));
        let mut docs = fixture(STEP);
        for link in docs["links"].as_array_mut().unwrap() {
            if link["target"] == LIST {
                link["target"] = json!(target);
            }
        }
        tree.check(STEP, &docs)
    };
    relinked("docs-op-spec", SPEC).passes(STEP);
    relinked(
        "docs-op-host",
        "https://example.com/rest/resource-groups/list",
    )
    .names("write-service-docs: operation-link-unaccepted: ResourceGroups_List");
    relinked(
        "docs-op-branch",
        &SPEC.replace("2e5d83cb6120f521e833f7dfc56f6397592581dd", "main"),
    )
    .names("write-service-docs: operation-link-unaccepted: ResourceGroups_List");

    // A specification link names the commit and the file the scope pins for the operation.
    relinked(
        "docs-op-commit",
        &SPEC.replace(
            "2e5d83cb6120f521e833f7dfc56f6397592581dd",
            "0123456789abcdef0123456789abcdef01234567",
        ),
    )
    .names("write-service-docs: operation-spec-mismatch: ResourceGroups_List");
    relinked(
        "docs-op-file",
        &SPEC.replace("resources.json", "subscriptions.json"),
    )
    .names("write-service-docs: operation-spec-mismatch: ResourceGroups_List");

    // The scope's location can add a note after the specification's URL.
    let mut scope = fixture("select-scope");
    for operation in scope["operations"].as_array_mut().unwrap() {
        if operation["name"] == "ResourceGroups_List" {
            let url = operation["source"]["location"].as_str().unwrap();
            let url = url.split('#').next().unwrap();
            operation["source"]["location"] = json!(format!("{url} (path /resourcegroups, get)"));
        }
    }
    let tree = Tree::new("docs-op-note");
    tree.edit(OPERATIONS, &format!("({LIST})"), &format!("({SPEC})"));
    let mut docs = fixture(STEP);
    for link in docs["links"].as_array_mut().unwrap() {
        if link["target"] == LIST {
            link["target"] = json!(SPEC);
        }
    }
    tree.check_with(STEP, &docs, &[("select-scope", &scope)])
        .passes(STEP);

    let tree = Tree::new("docs-client-setting");
    let client = "https://learn.microsoft.com/python/api/azure-mgmt-resource/azure.mgmt.resource.resourcemanagementclient";
    tree.edit(
        CONNECT,
        &format!("[documented `base_url` argument]({client})"),
        "documented `base_url` argument",
    );
    let mut docs = fixture(STEP);
    docs["links"]
        .as_array_mut()
        .unwrap()
        .retain(|link| link["target"] != client);
    tree.check(STEP, &docs)
        .names("write-service-docs: client-setting-unsourced: azure-mgmt-resource");

    // The setting links a documentation page discovery recorded for that client.
    let tree = Tree::new("docs-client-unrecorded");
    let readme = "https://learn.microsoft.com/python/api/overview/azure/mgmt-resource-readme";
    tree.edit(CONNECT, &format!("({client})"), &format!("({readme})"));
    let mut docs = fixture(STEP);
    for link in docs["links"].as_array_mut().unwrap() {
        if link["target"] == client {
            link["target"] = json!(readme);
        }
    }
    tree.check(STEP, &docs)
        .names("write-service-docs: client-setting-unrecorded: azure-mgmt-resource");
    // The setting belongs on the Connect a client guide: on the root page alone it's missing.
    let tree = Tree::new("docs-client-root");
    let guide = fs::read_to_string(tree.work().join(CONNECT)).unwrap();
    let setting = guide
        .lines()
        .find(|line| line.starts_with("The released azure-mgmt-resource"))
        .unwrap()
        .to_owned();
    tree.edit(CONNECT, &format!("{setting}\n"), "");
    tree.edit(DOC, "## Reference", &format!("{setting}\n\n## Reference"));
    tree.check(STEP, &fixture(STEP))
        .names("write-service-docs: client-undocumented: azure-mgmt-resource");
}

/// Differences from Azure names each Unsupported and Not implemented row of the matrix, and any
/// other difference it lists links a source that discovery or the scope recorded.
pub(crate) fn differences_come_from_the_matrix() {
    const CASCADE: &str =
        "Deleting a resource group that still holds resources deletes those resources too.";
    const HEADER: &str = "|---|---|---|---|\n";
    let dropped = |name: &str, start: &str| {
        let tree = Tree::new(name);
        let page = fs::read_to_string(tree.work().join(DIFFERENCES)).unwrap();
        let line = page.lines().find(|line| line.starts_with(start)).unwrap();
        tree.edit(DIFFERENCES, &format!("{line}\n"), "");
        tree.check(STEP, &fixture(STEP))
    };
    dropped("docs-diff-open", "| `rg-created-vs-existing`")
        .names("write-service-docs: difference-missing: rg-created-vs-existing");
    dropped("docs-diff-cascade", &format!("| {CASCADE}")).names(&format!(
        "write-service-docs: difference-missing: {CASCADE}"
    ));

    let tree = Tree::new("docs-diff-unsourced");
    let faster = "| The emulator answers faster than Azure. | Faster | Slower | None |";
    tree.edit(DIFFERENCES, HEADER, &format!("{HEADER}{faster}\n"));
    tree.check(STEP, &fixture(STEP)).names(&format!(
        "write-service-docs: difference-unsourced: {faster}"
    ));

    // A list item counts as a difference too.
    let tree = Tree::new("docs-diff-listed");
    tree.edit(
        DIFFERENCES,
        "Sends one when it revokes a session | Matrix |\n",
        "Sends one when it revokes a session | Matrix |\n\n- The emulator answers faster than Azure.\n",
    );
    tree.check(STEP, &fixture(STEP))
        .names("write-service-docs: difference-unsourced: The emulator answers faster than Azure.");

    let names = "Azure limits a group name to 90 characters, and the emulator accepts any length.";
    let row = |item: &str, target: &str| format!("| {item} | Any | 90 | [source]({target}) |");
    let linked = |name: &str, item: &str, target: &str| {
        let tree = Tree::new(name);
        tree.edit(
            DIFFERENCES,
            HEADER,
            &format!("{HEADER}{}\n", row(item, target)),
        );
        let mut docs = fixture(STEP);
        docs["links"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "target": target, "kind": "external" }));
        tree.check(STEP, &docs)
    };
    let rules =
        "https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules";
    linked("docs-diff-unrecorded", names, rules).names(&format!(
        "write-service-docs: difference-source-unrecorded: {}",
        row(names, rules)
    ));
    linked(
        "docs-diff-recorded",
        "Deleting a group returns before its resources are gone.",
        "https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/delete?view=rest-resources-2021-04-01#response",
    )
    .passes(STEP);
}

/// The matrix command needs every input it reads.
pub(crate) fn coverage_matrix_needs_its_inputs() {
    let tree = Tree::new("docs-usage");
    let scope = tree.write("scope", &fixture("select-scope"));
    let out = tree.prompts(&[
        "--coverage-matrix",
        "--input",
        "select-scope",
        scope.to_str().unwrap(),
    ]);
    assert_eq!(out.code, Some(2), "{}", out.stderr);
    assert!(out.stderr.contains("discover-behavior"), "{}", out.stderr);
    let mixed = tree.prompts(&["--coverage-matrix", "--workflow", WORKFLOW]);
    assert_eq!(mixed.code, Some(2), "{}", mixed.stderr);
}

/// Commits the copy and gives its fixture service's coverage page an empty operations
/// table.
pub(crate) fn with_operations_table(tree: &Tree) {
    tree.commit_all();
    tree.edit(
        REFERENCE,
        TABLES[1].1.1,
        &format!("{}{}", TABLES[1].1.2, TABLES[1].1.1),
    );
}

/// A link to Microsoft's documentation for the fixture's list operation.
const LIST: &str = "https://learn.microsoft.com/rest/api/resources/resource-groups/list";
/// A link to the list operation's specification at a commit the fixture's scope doesn't cite.
const SPEC: &str = "https://github.com/Azure/azure-rest-api-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json#L831";

/// The lines of a complete `spec` pin.
const PIN: [&str; 4] = [
    "name: Microsoft.Resources",
    "commit: 0123456789abcdef0123456789abcdef01234567",
    "api_version: \"2022-09-01\"",
    "files: [specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json]",
];

/// Gives the fixture page's service a `spec` pin with the lines `pin` in the copy's registry.
fn pin_page_service(tree: &Tree, pin: &[&str]) {
    let registry = tree.work().join("docs/services/services.yaml");
    let mut text = fs::read_to_string(&registry).unwrap();
    text.push_str("  - short: resource-groups\n    name: Resource groups page\n    spec:");
    for line in pin {
        text.push_str("\n      ");
        text.push_str(line);
    }
    text.push('\n');
    fs::write(registry, text).unwrap();
}

/// The generated operations table links each operation at the registry's commit, so its links
/// needn't match the scope's. A link outside the table must, and a table whose links don't match
/// the scope's doesn't document an operation on its own.
pub(crate) fn operations_table_links_the_registry_commit() {
    let page = |name: &str, edit: fn(&str) -> String| {
        let tree = Tree::new(name);
        tree.install_engine();
        pin_page_service(&tree, &PIN);
        with_operations_table(&tree);
        tree.edit(
            REFERENCE,
            "<!-- operations:end -->",
            &format!("| [ResourceGroups_List]({SPEC}) | Implemented |\n<!-- operations:end -->"),
        );
        let path = tree.work().join(OPERATIONS);
        fs::write(&path, edit(&fs::read_to_string(&path).unwrap())).unwrap();
        let mut docs = fixture(STEP);
        let links = docs["links"].as_array_mut().unwrap();
        links.push(json!({ "target": SPEC, "kind": "external" }));
        if !fs::read_to_string(&path).unwrap().contains(LIST) {
            links.retain(|link| link["target"] != LIST);
        }
        tree.check_under(Some("14"), STEP, &docs, &[])
    };
    page("docs-table-commit", str::to_owned).passes(STEP);
    page("docs-table-and-row", |page| {
        page.replace(&format!("({LIST})"), &format!("({SPEC})"))
    })
    .names("write-service-docs: operation-spec-mismatch: ResourceGroups_List");
    page("docs-table-after", |page| {
        format!("{page}\nSee [ResourceGroups_List]({SPEC}).\n")
    })
    .names("write-service-docs: operation-spec-mismatch: ResourceGroups_List");
    page("docs-table-only", |page| {
        page.replace(
            &format!("| ResourceGroups_List | [Resource Groups - List]({LIST}) |\n"),
            "",
        )
    })
    .names("write-service-docs: operation-link-unaccepted: ResourceGroups_List");
}

/// A scope written before operations had a method and path can name one by its route. The
/// generated row that stands for that route documents the operation, although the row shortens the
/// path's start and breaks the route across lines, and its specification link must match the scope's.
pub(crate) fn a_generated_row_documents_a_route_in_the_name() {
    const BASE: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Vault";
    let check = |tree: &str, name: &str, link: &str| {
        let mut scope = fixture("select-scope");
        let operation = scope["operations"][2].as_object_mut().unwrap();
        operation.remove("method");
        operation.remove("path");
        operation.insert("name".to_owned(), json!(name));
        operation["source"]["location"] = json!(SPEC);
        let tree = Tree::new(tree);
        tree.install_engine();
        pin_page_service(&tree, &PIN);
        let mut docs = page_with(&tree, &[("select-scope", &scope)], &[]);
        for command in docs["commands"].as_array_mut().unwrap() {
            if command["operation"] == "ResourceGroups_List" {
                command["operation"] = json!(name);
            }
        }
        with_operations_table(&tree);
        tree.edit(
            REFERENCE,
            "<!-- operations:end -->",
            &format!(
                "### In a Resource Group\n\nIn these routes, `...` stands for:\n\n```text\n{BASE}\n```\n\n|  | Operation |\n|---|---|\n| ❌ | [Keys_List]({link})<br>`GET .../vaults/{{vaultName}}`<br>`/keys` |\n\n### Other Resource Manager Operations\n\n|  | Operation |\n|---|---|\n| ❌ | [Skus_List]({link})<br>`GET /providers/Contoso.Vault/skus` |\n<!-- operations:end -->"
            ),
        );
        docs["links"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "target": link, "kind": "external" }));
        tree.check_under(Some("14"), STEP, &docs, &[("select-scope", &scope)])
    };
    let route = format!("GET {BASE}/vaults/{{vaultName}}/keys");
    check("docs-route", &route, SPEC).passes(STEP);
    check("docs-route-full", "GET /providers/Contoso.Vault/skus", SPEC).passes(STEP);

    let other = SPEC.replace("0123456789abcdef", "fedcba9876543210");
    check("docs-route-commit", &route, &other).names(&format!(
        "write-service-docs: operation-link-unaccepted: {route}"
    ));
    let shorter = format!("GET {BASE}/vaults/{{vaultName}}");
    check("docs-route-shorter", &shorter, SPEC).names(&format!(
        "write-service-docs: operation-undocumented: {shorter}"
    ));
}

/// Only a service with a complete `spec` pin in the registry has a generated operations table. On
/// the page of a service without one, a person wrote the rows between the comments, so a draft check
/// still fails a specification link there that doesn't match the scope's, beside an accepted
/// link too. With the pin, the same page passes.
pub(crate) fn operations_comments_exempt_only_a_pinned_service() {
    let draft = |name: &str, pin: Option<&[&str]>| {
        let tree = Tree::new(name);
        tree.install_engine();
        if let Some(pin) = pin {
            pin_page_service(&tree, pin);
        }
        with_operations_table(&tree);
        tree.edit(
            OPERATIONS,
            &format!("| ResourceGroups_List | [Resource Groups - List]({LIST}) |\n"),
            "",
        );
        tree.edit(
            REFERENCE,
            "<!-- operations:end -->",
            &format!(
                "| [ResourceGroups_List]({SPEC}) | [Resource Groups - List]({LIST}) |\n<!-- operations:end -->"
            ),
        );
        let mut docs = fixture(STEP);
        docs["links"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "target": SPEC, "kind": "external" }));
        tree.check_draft("14", STEP, &docs, &[])
    };
    let mismatch = "write-service-docs: operation-spec-mismatch: ResourceGroups_List";
    draft("docs-comments-unpinned", None).names(mismatch);
    draft("docs-comments-name-only", Some(&PIN[..1])).names(mismatch);
    draft("docs-comments-no-files", Some(&PIN[..3])).names(mismatch);
    let pinned = draft("docs-comments-pinned", Some(&PIN));
    assert!(
        pinned
            .stdout
            .ends_with("step `write-service-docs` draft passed its checks\n"),
        "{}{}",
        pinned.stdout,
        pinned.stderr
    );
}

/// A page with an operations table passes only while `cargo xtask coverage --check` reports no
/// finding about a page. A small workspace whose `xtask` prints given findings stands in for the
/// task, and the check runs it in the build image, never with the host's cargo. The build-the-fake
/// check reports the findings about routes and tests.
pub(crate) fn operations_table_must_be_current() {
    let tree = Tree::new("docs-operations");
    tree.install_engine();
    with_operations_table(&tree);
    tree.commit_all();
    let work = tree.work();
    tree.check_under(Some("14"), STEP, &fixture(STEP), &[])
        .passes(STEP);

    fs::write(
        work.join("findings"),
        "crates/azure-double-arm/src/lib.rs:3 names the operation Tenants_List, but no test has a `// covers: arm Tenants_List` marker.\n",
    )
    .unwrap();
    tree.check_under(Some("14"), STEP, &fixture(STEP), &[])
        .passes(STEP);

    fs::write(
        work.join("findings"),
        "docs/services/resource-groups/coverage.md has a stale operations table. Run `cargo xtask coverage`.\n",
    )
    .unwrap();
    tree.check_under(Some("14"), STEP, &fixture(STEP), &[]).names(
        "write-service-docs: operations-check: docs/services/resource-groups/coverage.md has a stale operations table. The check ran `cargo xtask coverage` in the build image, which left its changes under `docs/services` and in `docs/api-coverage.md` in the worktree; commit them.",
    );
    assert_eq!(
        fs::read_to_string(work.join("docs/services/specs.json")).unwrap(),
        "[\"coverage\"]\n"
    );

    fs::write(
        work.join("findings"),
        "docs/api-coverage.md has a stale coverage table. Run `cargo xtask coverage`.\n",
    )
    .unwrap();
    tree.check_under(Some("14"), STEP, &fixture(STEP), &[]).names(
        "write-service-docs: operations-check: docs/api-coverage.md has a stale coverage table. The check ran `cargo xtask coverage` in the build image, which left its changes under `docs/services` and in `docs/api-coverage.md` in the worktree; commit them.",
    );

    fs::remove_file(work.join("findings")).unwrap();
    fs::write(
        work.join("findings-on-stdout"),
        "docs/services/resource-groups/coverage.md doesn't exist.\n",
    )
    .unwrap();
    tree.check_under(Some("14"), STEP, &fixture(STEP), &[]).names(
        "write-service-docs: operations-check: docs/services/resource-groups/coverage.md doesn't exist.",
    );

    fs::remove_file(work.join("findings-on-stdout")).unwrap();
    fs::write(
        work.join("findings"),
        "The service registry holds more than one YAML document.\n",
    )
    .unwrap();
    tree.check_under(Some("14"), STEP, &fixture(STEP), &[]).names(
        "write-service-docs: operations-check: The service registry holds more than one YAML document.",
    );
    crate::image::ran_in_image(&tree, 8, &[3, 5]);
}

/// A docs step for a service without an operations table can still edit the coverage table in the
/// coverage page, so the check runs `cargo xtask coverage --check` there too.
pub(crate) fn coverage_table_must_be_current_without_an_operations_table() {
    let tree = Tree::new("docs-coverage");
    tree.install_engine();
    let (path, before, table) = TABLES[0].1;
    tree.edit(path, before, &format!("{table}{before}"));
    tree.commit_all();
    tree.check_under(Some("14"), STEP, &fixture(STEP), &[])
        .passes(STEP);

    fs::write(
        tree.work().join("findings"),
        "docs/api-coverage.md has a stale coverage table. Run `cargo xtask coverage`.\n",
    )
    .unwrap();
    tree.check_under(Some("14"), STEP, &fixture(STEP), &[]).names(
        "write-service-docs: operations-check: docs/api-coverage.md has a stale coverage table. The check ran `cargo xtask coverage` in the build image, which left its changes under `docs/services` and in `docs/api-coverage.md` in the worktree; commit them.",
    );
}

/// Each page with a generated table, by a name for its tree: the path, the line before which the
/// table goes, and the table's markers.
const TABLES: [(&str, (&str, &str, &str)); 2] = [
    (
        "counts",
        (
            COUNTS,
            "The [services page](services.md) lists every service.\n",
            "<!-- coverage:start -->\n<!-- coverage:end -->\n",
        ),
    ),
    (
        "operations",
        (
            REFERENCE,
            "[Operations](operations.md) describes each operation the emulator implements.\n",
            "<!-- operations:start -->\n<!-- operations:end -->\n",
        ),
    ),
];

/// The docs step can't skip the coverage task by deleting a table that the build's commit holds.
/// The service's own link stays, so only the coverage task can report the deletion.
pub(crate) fn a_table_removed_since_the_build_is_still_checked() {
    for (name, (path, before, table)) in TABLES {
        let tree = Tree::new(&format!("docs-removed-{name}"));
        tree.install_engine();
        tree.edit(path, before, &format!("{table}{before}"));
        tree.commit_all();
        let mut build = fixture("build-the-fake");
        build["commit"] = json!(head(&tree));
        tree.edit(path, table, "");
        tree.commit_all();
        let finding = format!("{path} has no markers.");
        fs::write(tree.work().join("findings"), format!("{finding}\n")).unwrap();
        let checked = tree.check_under(
            Some("14"),
            STEP,
            &fixture(STEP),
            &[("build-the-fake", &build)],
        );
        checked.names(&format!("write-service-docs: operations-check: {finding}"));
    }
}

/// The check reads the committed tree, so a table that only the docs commit has is checked too,
/// also when an uncommitted edit removes it from the worktree.
pub(crate) fn a_table_only_in_the_docs_commit_is_still_checked() {
    for (name, (path, before, table)) in TABLES {
        let tree = Tree::new(&format!("docs-committed-{name}"));
        tree.install_engine();
        tree.commit_all();
        let mut build = fixture("build-the-fake");
        build["commit"] = json!(head(&tree));
        tree.edit(path, before, &format!("{table}{before}"));
        tree.commit_all();
        tree.edit(path, table, "");
        let finding = format!("{path} has a table without a pin.");
        fs::write(tree.work().join("findings"), format!("{finding}\n")).unwrap();
        let checked = tree.check_under(
            Some("14"),
            STEP,
            &fixture(STEP),
            &[("build-the-fake", &build)],
        );
        checked.names(&format!("write-service-docs: operations-check: {finding}"));
    }
}

/// With the host's cargo, the coverage task reads the worktree, so a table that only an
/// uncommitted edit adds is checked too.
pub(crate) fn a_table_only_in_the_worktree_is_checked_on_the_host() {
    for (name, (path, before, table)) in TABLES {
        let tree = Tree::new(&format!("docs-worktree-{name}"));
        tree.commit_all();
        let mut build = fixture("build-the-fake");
        build["commit"] = json!(head(&tree));
        tree.edit(path, before, &format!("{table}{before}"));
        let finding = format!("{path} has a table without a pin.");
        fs::write(tree.work().join("findings"), format!("{finding}\n")).unwrap();
        let checked = tree.check_under(
            Some("14"),
            STEP,
            &fixture(STEP),
            &[("build-the-fake", &build)],
        );
        checked.names(&format!("write-service-docs: operations-check: {finding}"));
    }
}
