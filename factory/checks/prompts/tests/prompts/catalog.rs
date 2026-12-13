//! Catalog generation and the delivery gate, exercised through the shipped checker.
use crate::support::{Checked, Tree, fixture};
use serde_json::{Value, json};
use std::fs;

const ENTRY: &str = "docs/services/resource-groups.coverage.json";

fn baseline(tree: &Tree) -> Value {
    serde_json::from_slice(
        &fs::read(tree.work().join("docs/services/azure-inventory.json")).unwrap(),
    )
    .unwrap()
}

/// Prepares the fixture's narrower service registration and a README to update.
pub(crate) fn prepare(tree: &Tree) {
    tree.edit(
        "docs/services/services.yaml",
        "short: arm\n    name: Azure Resource Manager",
        "short: resource-groups\n    name: Azure Resource Manager resource groups",
    );
    fs::write(
        tree.work().join("README.md"),
        "# Example\n\n<!-- service-coverage:start -->\n<!-- service-coverage:end -->\n",
    )
    .unwrap();
}

/// Updates the catalog using the fixture's evidence, optionally replacing one input.
pub(crate) fn generate(tree: &Tree, replaced: &[(&str, &Value)]) -> Checked {
    let names = [
        "select-scope",
        "discover-behavior",
        "write-and-validate-scenarios",
        "build-the-fake",
        "run-acceptance",
    ];
    let paths: Vec<_> = names
        .iter()
        .map(|name| {
            let value = replaced
                .iter()
                .find(|(given, _)| given == name)
                .map_or_else(|| fixture(name), |(_, value)| (*value).clone());
            tree.write(&format!("catalog-{name}"), &value)
        })
        .collect();
    let mut args = vec!["--service-catalog", "docs/services"];
    for (name, path) in names.iter().zip(&paths) {
        args.extend(["--input", name, path.to_str().unwrap()]);
    }
    tree.prompts(&args)
}

/// The real generator counts services, not routes or registry entries without evidence, and
/// the freshness check detects edited summaries and pages.
pub(crate) fn catalog_is_generated_and_checked() {
    let tree = Tree::new("catalog-generate");
    prepare(&tree);
    let inventory = baseline(&tree);
    let total = inventory["services"].as_array().unwrap().len();
    assert!(
        total > 5,
        "the baseline includes services beyond the registered providers"
    );
    let empty = tree.prompts(&["--service-catalog", "docs/services"]);
    assert_eq!(empty.code, Some(0), "{}", empty.stderr);
    let readme = fs::read_to_string(tree.work().join("README.md")).unwrap();
    assert!(
        readme.contains(&format!("0 / {total} known services (0.0%)")),
        "{readme}"
    );
    let ran = generate(&tree, &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let entry: Value = serde_json::from_slice(&fs::read(tree.work().join(ENTRY)).unwrap()).unwrap();
    assert_eq!(entry["service"], "resource-groups");
    assert_eq!(entry["scenarios"].as_array().unwrap().len(), 5);
    assert_eq!(entry["api_versions"], json!(["2022-09-01"]));
    let readme = fs::read_to_string(tree.work().join("README.md")).unwrap();
    assert!(
        readme.contains(&format!("1 / {total} known services")),
        "{readme}"
    );
    assert!(
        readme.contains(inventory["as_of"].as_str().unwrap()),
        "{readme}"
    );
    let index = fs::read_to_string(tree.work().join("docs/services/README.md")).unwrap();
    assert!(index.contains("[Azure Resource Manager](resource-groups.md)"));
    assert!(index.contains("azure-mgmt-resource 23.1.1"));
    let checked = tree.prompts(&["--check-service-catalog", "docs/services"]);
    assert_eq!(checked.code, Some(0), "{}", checked.stderr);
    tree.edit(
        "README.md",
        &format!("1 / {total} known services"),
        &format!("{total} / {total} known services"),
    );
    tree.prompts(&["--check-service-catalog", "docs/services"])
        .names("service-catalog: summary-stale: README.md");
    assert_eq!(generate(&tree, &[]).code, Some(0));
    tree.edit("docs/services/README.md", "| Partial |", "| Complete |");
    tree.prompts(&["--check-service-catalog", "docs/services"])
        .names("service-catalog: summary-stale: docs/services/README.md");
    assert_eq!(generate(&tree, &[]).code, Some(0));
    tree.edit(
        "docs/services/resource-groups.md",
        "## Coverage",
        "## Coverage\n\nChanged.",
    );
    // Prose edits do not change the checked matrix.
    assert_eq!(
        tree.prompts(&["--check-service-catalog", "docs/services"])
            .code,
        Some(0)
    );
    tree.edit(
        "docs/services/resource-groups.md",
        "| `rg-delete` | Supported |",
        "| `rg-delete` | Not implemented |",
    );
    tree.prompts(&["--check-service-catalog", "docs/services"])
        .names("service-catalog: catalog-matrix-stale: resource-groups");
}

/// A report with an untested claim, a passing control, or rejected acceptance cannot publish
/// coverage, even if its aggregate counts claim success.
pub(crate) fn catalog_requires_acceptance_evidence() {
    let tree = Tree::new("catalog-evidence");
    prepare(&tree);
    for (field, value, code) in [
        ("accepted", json!(false), "not-accepted"),
        ("scenarios", json!([]), "implemented-untested"),
    ] {
        let mut acceptance = fixture("run-acceptance");
        acceptance[field] = value;
        generate(&tree, &[("run-acceptance", &acceptance)])
            .names(&format!("service-catalog: {code}:"));
        assert!(!tree.work().join(ENTRY).exists());
    }
    let mut acceptance = fixture("run-acceptance");
    acceptance["control"]["scenarios"][0]["outcome"] = json!("passed");
    generate(&tree, &[("run-acceptance", &acceptance)])
        .names("service-catalog: implemented-unreached:");
}

/// The new delivery contract refuses missing or stale catalog artifacts; pinned older
/// contracts still validate their original docs output.
pub(crate) fn catalog_is_a_delivery_gate() {
    let tree = Tree::new("catalog-gate");
    prepare(&tree);
    let mut docs = fixture("write-service-docs");
    docs["catalog"] = json!(ENTRY);
    tree.check_under(Some("5"), "write-service-docs", &docs, &[])
        .names("write-service-docs: catalog-missing:");
    assert_eq!(generate(&tree, &[]).code, Some(0));
    tree.check_under(Some("5"), "write-service-docs", &docs, &[])
        .passes("write-service-docs");
    let mut acceptance = fixture("run-acceptance");
    acceptance["clients"][0]["versions"]["azure-mgmt-resource"] = json!("23.2.0");
    tree.check_under(
        Some("5"),
        "write-service-docs",
        &docs,
        &[("run-acceptance", &acceptance)],
    )
    .names("write-service-docs: catalog-stale:");
    fs::remove_file(tree.work().join(ENTRY)).unwrap();
    docs.as_object_mut().unwrap().remove("catalog");
    tree.check_under(Some("4"), "write-service-docs", &docs, &[])
        .passes("write-service-docs");
}

/// Extending a service cannot silently discard its existing accepted scenarios.
pub(crate) fn catalog_preserves_existing_coverage() {
    let tree = Tree::new("catalog-retain");
    prepare(&tree);
    assert_eq!(generate(&tree, &[]).code, Some(0));
    let previous = fs::read(tree.work().join(ENTRY)).unwrap();
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenarios["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|case| case["case"]["id"] != "rg-delete");
    let mut build = fixture("build-the-fake");
    build["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|case| case["id"] != "rg-delete");
    let mut acceptance = fixture("run-acceptance");
    acceptance["required"] = json!(4);
    acceptance["passed"] = json!(4);
    acceptance["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|case| case["id"] != "rg-delete");
    generate(
        &tree,
        &[
            ("write-and-validate-scenarios", &scenarios),
            ("build-the-fake", &build),
            ("run-acceptance", &acceptance),
        ],
    )
    .names("service-catalog: catalog-coverage-lost: rg-delete");
    assert_eq!(fs::read(tree.work().join(ENTRY)).unwrap(), previous);
    crate::walk::commit_all(&tree.work(), "Record accepted coverage");
    fs::remove_file(tree.work().join(ENTRY)).unwrap();
    generate(
        &tree,
        &[
            ("write-and-validate-scenarios", &scenarios),
            ("build-the-fake", &build),
            ("run-acceptance", &acceptance),
        ],
    )
    .names("service-catalog: catalog-coverage-lost: rg-delete");
    tree.check_under(
        Some("5"),
        "write-service-docs",
        &fixture("write-service-docs"),
        &[
            ("write-and-validate-scenarios", &scenarios),
            ("build-the-fake", &build),
            ("run-acceptance", &acceptance),
        ],
    )
    .names("write-service-docs: catalog-coverage-lost: rg-delete");
}

/// A persisted record must describe every Supported matrix row, not just a subset.
pub(crate) fn catalog_checks_both_directions_of_the_matrix() {
    let tree = Tree::new("catalog-matrix-subset");
    prepare(&tree);
    assert_eq!(generate(&tree, &[]).code, Some(0));
    let mut entry: Value =
        serde_json::from_slice(&fs::read(tree.work().join(ENTRY)).unwrap()).unwrap();
    entry["scenarios"].as_array_mut().unwrap().pop();
    entry["required"] = json!(4);
    fs::write(tree.work().join(ENTRY), entry.to_string()).unwrap();
    tree.prompts(&["--service-catalog", "docs/services"])
        .names("service-catalog: catalog-scenarios-stale: resource-groups");
}

/// Inventory growth changes the denominator without requiring a new emulator; mappings and
/// source counts remain checked independently of generated summaries.
pub(crate) fn catalog_uses_the_dated_full_inventory() {
    let tree = Tree::new("catalog-full-inventory");
    prepare(&tree);
    assert_eq!(generate(&tree, &[]).code, Some(0));
    let mut inventory = baseline(&tree);
    inventory["as_of"] = json!("2026-12-13");
    inventory["services"].as_array_mut().unwrap().push(json!({
        "id": "https://example.com/new-azure-service",
        "name": "New service",
        "source": "https://example.com/new-azure-service",
        "reason": "A documented service discovered after the previous snapshot."
    }));
    let total = inventory["services"].as_array().unwrap().len();
    let path = tree.work().join("docs/services/azure-inventory.json");
    fs::write(&path, inventory.to_string()).unwrap();
    tree.prompts(&["--check-service-catalog", "docs/services"])
        .names("service-catalog: summary-stale:");
    assert_eq!(
        tree.prompts(&["--service-catalog", "docs/services"]).code,
        Some(0)
    );
    let readme = fs::read_to_string(tree.work().join("README.md")).unwrap();
    assert!(
        readme.contains(&format!("1 / {total} known services")),
        "{readme}"
    );
    assert!(readme.contains("2026-12-13"), "{readme}");
    let mut invalid = inventory.clone();
    invalid["documentation"]["count"] = json!(999);
    fs::write(&path, invalid.to_string()).unwrap();
    let checked = tree.prompts(&["--check-service-catalog", "docs/services"]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("inventory-count"),
        "{}",
        checked.stderr
    );
    let mut invalid = inventory.clone();
    invalid["services"][0]["documentation"] =
        json!(["https://example.com/duplicate-documentation"]);
    invalid["services"][1]["documentation"] = invalid["services"][0]["documentation"].clone();
    fs::write(&path, invalid.to_string()).unwrap();
    let checked = tree.prompts(&["--check-service-catalog", "docs/services"]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("inventory-documentation-duplicate"),
        "{}",
        checked.stderr
    );
    inventory["services"]
        .as_array_mut()
        .unwrap()
        .retain(|service| {
            service["id"]
                != "https://azure.microsoft.com/en-us/get-started/azure-portal/resource-manager"
        });
    fs::write(&path, inventory.to_string()).unwrap();
    let checked = tree.prompts(&["--check-service-catalog", "docs/services"]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked
            .stderr
            .contains("inventory-unmapped: resource-groups"),
        "{}",
        checked.stderr
    );
}
