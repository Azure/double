//! Tests for `cargo xtask coverage`, which writes and checks the operations table of each service
//! page. Each test runs the built task, offline, on a small workspace in the test run's
//! temporary directory.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

#[cfg(unix)]
#[path = "support/executable.rs"]
mod executable;

const REGISTRY: &str = r#"services:
  - short: vault
    name: Vault
    provider_crate: vault-provider
    paths:
      - docs/services/vault/**
    spec:
      name: Vault secrets
      commit: 0123456789abcdef0123456789abcdef01234567
      api_version: "7.5"
      files:
        - specification/vault/stable/7.5/secrets.json
"#;

const SNAPSHOT: &str = r#"{
  "services": [
    {
      "api_version": "7.5",
      "commit": "0123456789abcdef0123456789abcdef01234567",
      "files": ["specification/vault/stable/7.5/secrets.json"],
      "newer_stable": ["specification/vault/stable/7.6/secrets.json"],
      "operations": [
        {"file": "specification/vault/stable/7.5/secrets.json", "id": "SetSecret", "line": 5, "method": "PUT", "path": "/secrets/{name}"},
        {"file": "specification/vault/stable/7.5/secrets.json", "id": "GetSecret", "line": 9, "method": "GET", "path": "/secrets/{name}"}
      ],
      "short": "vault"
    }
  ]
}
"#;

const ROUTES: &str = r#"pub fn routes() -> Vec<Route> {
    vec![Route { id: "set", host: Host::KeyVault, method: Method::PUT, path: "/secrets/{name}", operation: Some("SetSecret") }]
}
"#;

const TEST: &str = "// covers: vault SetSecret\n#[test]\nfn sets_a_secret() {}\n";

const PAGE: &str = "# Vault\n\n## Full Vault Operation Reference\n\n<!-- operations:start -->\n<!-- operations:end -->\n\nAfter.\n";

const SUMMARY: &str = "# Coverage\n\n<!-- coverage:start -->\n<!-- coverage:end -->\n\nAfter the counts.\n\n<!-- not-emulated:start -->\n| Area | Services |\n|---|---|\n| Messaging | [Service Bus](https://example.com/bus), Event Grid, foundry |\n<!-- not-emulated:end -->\n";

/// A small workspace in a folder that this test created, removed when dropped.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    /// Creates a new folder for the workspace. A folder that already exists belongs to another
    /// run, so the scratch takes the next free name instead of reusing or removing it.
    fn new(name: &str) -> Self {
        let parent = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let mut attempt = 0;
        let dir = loop {
            let dir = parent.join(format!("coverage-{name}-{}-{attempt}", process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => break dir,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => attempt += 1,
                Err(error) => panic!("can't create {}: {error}", dir.display()),
            }
        };
        let scratch = Self { dir };
        scratch.write("docs/services/services.yaml", REGISTRY);
        scratch.write("docs/services/specs.json", SNAPSHOT);
        scratch.write("crates/vault-provider/src/lib.rs", ROUTES);
        scratch.write("crates/server/tests/vault.rs", TEST);
        scratch.write("docs/services/vault/README.md", PAGE);
        scratch.write("docs/services.md", SUMMARY);
        scratch
    }

    /// A new workspace whose page holds the table the task writes for it.
    fn written(name: &str) -> Self {
        let scratch = Self::new(name);
        let written = scratch.coverage(&[]);
        assert!(written.status.success(), "{}", stderr(&written));
        scratch
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.dir.join(file);
        fs::create_dir_all(path.parent().expect("a parent folder")).expect("folders are created");
        fs::write(path, text).expect("the file is written");
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.dir.join(file)).expect("the file is read")
    }

    fn coverage(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("coverage")
            .args(args)
            .arg(&self.dir)
            .output()
            .expect("xtask starts")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Adds a route and a covering test for `GetSecret`, the operation that the workspace lacks.
fn implement_get_secret(scratch: &Scratch) {
    let set = ROUTES.trim_end().trim_end_matches("]\n}");
    scratch.write(
        "crates/vault-provider/src/lib.rs",
        &format!(
            "{set}, Route {{ id: \"get\", host: Host::KeyVault, method: Method::GET, path: \"/secrets/{{name}}\", operation: Some(\"GetSecret\") }}]\n}}\n"
        ),
    );
    scratch.write(
        "crates/server/tests/vault.rs",
        &format!("{TEST}\n// covers: vault GetSecret\n#[test]\nfn gets_a_secret() {{}}\n"),
    );
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Runs the check and returns its error output, after asserting that it failed.
fn failed_check(scratch: &Scratch) -> String {
    let checked = scratch.coverage(&["--check"]);
    assert_eq!(checked.status.code(), Some(1), "{}", stderr(&checked));
    stderr(&checked)
}

#[test]
fn the_task_writes_the_table_and_the_check_then_passes() {
    let scratch = Scratch::new("write");

    let written = scratch.coverage(&[]);
    assert!(written.status.success(), "{}", stderr(&written));
    let page = scratch.read("docs/services/vault/README.md");
    assert!(
        page.contains("Azure Double implements 1 of 2 operations of Vault secrets 7.5, from [azure-rest-api-specs at 0123456](https://github.com/Azure/azure-rest-api-specs/tree/0123456789abcdef0123456789abcdef01234567). `secrets.json` at the newer stable version 7.6 isn't pinned. The service may have more APIs, which aren't counted.\n"),
        "{page}"
    );
    assert!(
        page.contains("| [✅](../../../crates/server/tests/vault.rs \"sets_a_secret\") | [SetSecret](https://github.com/Azure/azure-rest-api-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json#L5)<br>`PUT /secrets/{name}` |\n"),
        "{page}"
    );
    assert!(
        page.contains(
            "/secrets.json#L9)<br>`GET /secrets/{name}` |\n<!-- operations:end -->\n\nAfter.\n"
        ),
        "{page}"
    );

    let checked = scratch.coverage(&["--check"]);
    assert!(checked.status.success(), "{}", stderr(&checked));
    assert_eq!(
        String::from_utf8_lossy(&checked.stdout),
        "The operations table of 1 service and the API coverage table are current.\n"
    );
}

#[test]
fn a_preview_pin_is_counted_at_its_preview_version() {
    let scratch = Scratch::new("preview");
    let preview = |text: &str| {
        text.replace("stable/7.5", "preview/2026-05-01-preview")
            .replace("\"7.5\"", "\"2026-05-01-preview\"")
            .replace(
                r#""newer_stable": ["specification/vault/stable/7.6/secrets.json"]"#,
                r#""newer_stable": []"#,
            )
    };
    scratch.write("docs/services/services.yaml", &preview(REGISTRY));
    scratch.write("docs/services/specs.json", &preview(SNAPSHOT));

    let written = scratch.coverage(&[]);

    assert!(written.status.success(), "{}", stderr(&written));
    let page = scratch.read("docs/services/vault/README.md");
    assert!(
        page.contains("Azure Double implements 1 of 2 operations of Vault secrets 2026-05-01-preview, from [azure-rest-api-specs at 0123456](https://github.com/Azure/azure-rest-api-specs/tree/0123456789abcdef0123456789abcdef01234567). The service may have more APIs, which aren't counted.\n"),
        "{page}"
    );
    assert!(
        page.contains("specification/vault/preview/2026-05-01-preview/secrets.json#L5)<br>`PUT /secrets/{name}` |\n"),
        "{page}"
    );
    let checked = scratch.coverage(&["--check"]);
    assert!(checked.status.success(), "{}", stderr(&checked));
}

/// An Azure DevOps specification has spaces in its operation IDs, and its paths can differ from a
/// route's in case, which the server ignores on that host.
#[test]
fn an_azure_devops_operation_is_counted() {
    let scratch = Scratch::new("devops");
    let rename = |text: &str| text.replace("SetSecret", "Pull Requests_Create Pull Request");
    let snapshot = rename(SNAPSHOT).replace("/secrets/{name}", "/pullrequests/{name}");
    let routes = rename(ROUTES)
        .replace("Host::KeyVault", "Host::DevOps")
        .replace("/secrets/{name}", "/pullRequests/{name}");
    scratch.write("docs/services/specs.json", &snapshot);
    scratch.write("crates/vault-provider/src/lib.rs", &routes);
    scratch.write("crates/server/tests/vault.rs", &rename(TEST));

    let written = scratch.coverage(&[]);

    assert!(written.status.success(), "{}", stderr(&written));
    let page = scratch.read("docs/services/vault/README.md");
    let row = page
        .lines()
        .find(|line| line.contains("[Pull Requests_Create Pull Request]"))
        .expect("the operation has a row");
    assert!(row.starts_with("| [✅]"), "{row}");
    let checked = scratch.coverage(&["--check"]);
    assert!(checked.status.success(), "{}", stderr(&checked));
}

#[test]
fn a_marker_for_two_operations_is_refused() {
    let scratch = Scratch::written("two-operations");
    implement_get_secret(&scratch);
    assert!(scratch.coverage(&[]).status.success());
    let tests = scratch.read("crates/server/tests/vault.rs");
    scratch.write(
        "crates/server/tests/vault.rs",
        &format!("{tests}\n// covers: vault SetSecret GetSecret\n#[test]\nfn does_both() {{}}\n"),
    );

    assert_eq!(
        failed_check(&scratch),
        "crates/server/tests/vault.rs:9 has a `// covers: vault SetSecret GetSecret` marker, but no route of vault names that operation. Write one marker per operation, with the ID that its route names.\n"
    );
}

#[test]
fn the_check_fails_on_a_stale_table_and_writes_nothing() {
    let scratch = Scratch::new("stale");

    let checked = scratch.coverage(&["--check"]);

    assert_eq!(checked.status.code(), Some(1));
    assert_eq!(
        stderr(&checked),
        "docs/services/vault/README.md has a stale operations table. Run `cargo xtask coverage`.\ndocs/services.md has a stale coverage table. Run `cargo xtask coverage`.\n"
    );
    assert_eq!(scratch.read("docs/services/vault/README.md"), PAGE);
    assert_eq!(scratch.read("docs/services.md"), SUMMARY);
}

#[test]
fn the_check_fails_on_a_route_without_a_covering_test() {
    let scratch = Scratch::new("uncovered");
    assert!(scratch.coverage(&[]).status.success());
    scratch.write(
        "crates/server/tests/vault.rs",
        "#[test]\nfn sets_a_secret() {}\n",
    );

    let checked = scratch.coverage(&["--check"]);

    assert_eq!(checked.status.code(), Some(1));
    assert_eq!(
        stderr(&checked),
        "crates/vault-provider/src/lib.rs:2 names the operation SetSecret, but no test has a `// covers: vault SetSecret` marker. Mark the HTTP test that sends it.\ndocs/services/vault/README.md has a stale operations table. Run `cargo xtask coverage`.\n"
    );
}

#[test]
fn the_task_writes_one_row_for_a_service_with_two_pinned_files() {
    let scratch = Scratch::new("counts");
    let secrets = "specification/vault/stable/7.5/secrets.json";
    let data = "specification/vault/data-plane/Secrets/stable/7.5/secrets.json";
    let vaults =
        "specification/vault/resource-manager/Contoso.Vault/stable/2026-05-15/openapi.json";
    scratch.write(
        "docs/services/services.yaml",
        &REGISTRY.replace(secrets, &format!("{data}\n        - {vaults}")),
    );
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&SNAPSHOT.replace(secrets, data)).expect("JSON");
    let spec = &mut snapshot["services"][0];
    spec["files"] = serde_json::json!([data, vaults]);
    spec["operations"]
        .as_array_mut()
        .expect("a list")
        .push(serde_json::json!({
            "file": vaults, "id": "Vaults_Get", "line": 3, "method": "GET", "path": "/vaults/{name}"
        }));
    scratch.write("docs/services/specs.json", &snapshot.to_string());
    implement_get_secret(&scratch);

    let written = scratch.coverage(&[]);

    assert!(written.status.success(), "{}", stderr(&written));
    assert_eq!(
        scratch.read("docs/services.md"),
        "# Coverage\n\n<!-- coverage:start -->\n\
         |  | Service | Implemented operations | By API |\n\
         |---|---|---|---|\n\
         | 🟡 | [Vault](services/vault/README.md) | 2 of 3 | [Secrets](https://github.com/Azure/azure-rest-api-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/vault/data-plane/Secrets/stable/7.5/secrets.json) 7.5 (data plane): 2 of 2<br>[Contoso.Vault](https://github.com/Azure/azure-rest-api-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/vault/resource-manager/Contoso.Vault/stable/2026-05-15/openapi.json) 2026-05-15 (Resource Manager): 0 of 1<br>`secrets.json` at the newer stable version 7.6 isn't pinned.<br>The service may have more APIs, which aren't counted. |\n\
         <!-- coverage:end -->\n\nAfter the counts.\n\n\
         <!-- not-emulated:start -->\n| Area | Services |\n|---|---|\n| Messaging | [Service Bus](https://example.com/bus), Event Grid, foundry |\n<!-- not-emulated:end -->\n"
    );
    let checked = scratch.coverage(&["--check"]);
    assert!(checked.status.success(), "{}", stderr(&checked));
}

/// A service has a ✅ only when its pin says that it leaves out no API and no file has a
/// newer stable version. Without the ✅, it has a 🚧 when its pin names an earlier version at which
/// it was complete.
#[test]
fn a_service_is_complete_only_at_its_newest_version_with_no_api_left_out() {
    let scratch = Scratch::new("complete");
    implement_get_secret(&scratch);
    let row = |pin: &str, newer: Option<&str>| {
        scratch.write("docs/services/services.yaml", &format!("{REGISTRY}{pin}"));
        let mut snapshot: serde_json::Value =
            serde_json::from_str(&scratch.read("docs/services/specs.json")).unwrap();
        let entry = &mut snapshot["services"][0];
        entry["newer_stable"] = serde_json::json!([]);
        if let Some(newer) = newer {
            entry["newer_stable"] =
                serde_json::json!([format!("specification/vault/stable/{newer}/secrets.json")]);
        }
        scratch.write("docs/services/specs.json", &snapshot.to_string());
        let written = scratch.coverage(&[]);
        assert!(written.status.success(), "{}", stderr(&written));
        let page = scratch.read("docs/services.md");
        page.lines()
            .find(|line| line.contains("[Vault]"))
            .expect("the service has a row")
            .chars()
            .nth(2)
            .expect("the row has an icon")
    };

    assert_eq!(row("", None), '🟡');
    assert_eq!(row("      unpinned: [Keys]\n", None), '🟡');
    assert_eq!(row("      unpinned: []\n", Some("7.6")), '🟡');
    assert_eq!(row("      unpinned: []\n", None), '✅');
    assert_eq!(row("      complete_as_of: \"7.4\"\n", None), '🚧');
    assert_eq!(
        row("      unpinned: []\n      complete_as_of: \"7.4\"\n", None),
        '✅'
    );
}

#[test]
fn a_pin_that_counts_part_of_a_file_checks_off_its_operations_but_not_the_service() {
    let scratch = Scratch::new("part-of-a-file");
    implement_get_secret(&scratch);
    let file = "specification/vault/stable/7.5/secrets.json";
    let pin = |path: &str| {
        format!("{REGISTRY}      unpinned: []\n      only_paths:\n        {file}: [{path}]\n")
    };
    scratch.write("docs/services/services.yaml", &pin("/secrets"));
    let mut snapshot: serde_json::Value = serde_json::from_str(SNAPSHOT).unwrap();
    snapshot["services"][0]["newer_stable"] = serde_json::json!([]);
    snapshot["services"][0]["only_paths"] = serde_json::json!({file: ["/secrets"]});
    scratch.write("docs/services/specs.json", &snapshot.to_string());

    let written = scratch.coverage(&[]);

    assert!(written.status.success(), "{}", stderr(&written));
    let left_out = "Only the operations of `secrets.json` under `/secrets` are counted.";
    let page = scratch.read("docs/services/vault/README.md");
    assert!(page.contains(left_out), "{page}");
    assert!(page.contains("implements 2 of 2 operations"), "{page}");
    for (test, operation) in [
        ("sets_a_secret", "SetSecret"),
        ("gets_a_secret", "GetSecret"),
    ] {
        assert!(
            page.contains(&format!(
                "| [✅](../../../crates/server/tests/vault.rs \"{test}\") | [{operation}]("
            )),
            "{page}"
        );
    }
    let coverage = scratch.read("docs/services.md");
    let row = coverage
        .lines()
        .find(|line| line.contains("[Vault]"))
        .expect("the service has a row");
    assert!(row.starts_with("| 🟡 |"), "{row}");
    assert!(row.contains(left_out), "{row}");

    scratch.write("docs/services/services.yaml", &pin("/secrets, /keys"));
    snapshot["services"][0]["only_paths"] = serde_json::json!({file: ["/secrets", "/keys"]});
    scratch.write("docs/services/specs.json", &snapshot.to_string());
    let failed = failed_check(&scratch);
    let missing = format!(
        "docs/services/specs.json has no operation of vault under `/keys` from {file}, which the spec pin lists in `only_paths`. Run `cargo xtask coverage --refresh`.\n"
    );
    assert!(failed.contains(&missing), "{failed}");
    assert!(!failed.contains("under `/secrets`"), "{failed}");

    scratch.write("docs/services/services.yaml", &pin("/keys"));
    assert_eq!(
        failed_check(&scratch),
        "docs/services/specs.json doesn't match the spec pin of vault in docs/services/services.yaml. Run `cargo xtask coverage --refresh`.\n"
    );
}

#[test]
fn a_pin_that_counts_by_area_lists_only_the_operations_of_its_areas() {
    let scratch = Scratch::new("areas");
    implement_get_secret(&scratch);
    let snapshot: serde_json::Value = serde_json::from_str(SNAPSHOT).unwrap();
    let path = snapshot["services"][0]["operations"][0]["path"]
        .as_str()
        .expect("a path")
        .to_owned();
    let pin = |areas: &str| format!("{REGISTRY}      unpinned: []\n      areas:\n{areas}");
    let write = |areas: serde_json::Value| {
        let mut snapshot = snapshot.clone();
        snapshot["services"][0]["newer_stable"] = serde_json::json!([]);
        snapshot["services"][0]["areas"] = areas;
        scratch.write("docs/services/specs.json", &snapshot.to_string());
    };
    scratch.write(
        "docs/services/services.yaml",
        &pin(&format!("        Stored Secrets: [\"{path}\"]\n")),
    );
    write(serde_json::json!({"Stored Secrets": [path]}));

    let written = scratch.coverage(&[]);

    assert!(written.status.success(), "{}", stderr(&written));
    let covers = "The list has selected operations from these areas: Stored Secrets.";
    let page = scratch.read("docs/services/vault/README.md");
    assert!(page.contains(covers), "{page}");
    let coverage = scratch.read("docs/services.md");
    let row = coverage
        .lines()
        .find(|line| line.contains("[Vault]"))
        .expect("the service has a row");
    assert!(row.starts_with("| 🟡 |"), "{row}");
    assert!(row.contains(covers), "{row}");

    scratch.write(
        "docs/services/services.yaml",
        &pin("        Stored Secrets: [/other]\n"),
    );
    write(serde_json::json!({"Stored Secrets": ["/other"]}));
    let failed = failed_check(&scratch);
    let left_over = format!(
        "docs/services/specs.json gives the operation GetSecret of vault at `{path}`, a path that the spec pin of vault doesn't count. Run `cargo xtask coverage --refresh`.\n"
    );
    assert!(failed.contains(&left_over), "{failed}");

    scratch.write(
        "docs/services/services.yaml",
        &pin(&format!("        Stored Secrets: [\"{path}\", /other]\n")),
    );
    write(serde_json::json!({"Stored Secrets": [path, "/other"]}));
    let failed = failed_check(&scratch);
    let missing = "docs/services/specs.json has no operation of vault at `/other`, which the spec pin lists in `areas` under Stored Secrets. Run `cargo xtask coverage --refresh`.\n";
    assert!(failed.contains(missing), "{failed}");
    assert!(!failed.contains(&path), "{failed}");

    write(serde_json::json!({"Other": [path]}));
    assert_eq!(
        failed_check(&scratch),
        "docs/services/specs.json doesn't match the spec pin of vault in docs/services/services.yaml. Run `cargo xtask coverage --refresh`.\n"
    );
}

#[test]
fn the_check_fails_on_stale_counts() {
    let scratch = Scratch::written("stale-counts");
    let page = scratch.read("docs/services.md");
    scratch.write("docs/services.md", &page.replace("1 of 2", "2 of 2"));

    assert_eq!(
        failed_check(&scratch),
        "docs/services.md has a stale coverage table. Run `cargo xtask coverage`.\n"
    );
}

#[test]
fn a_missing_coverage_page_or_marker_is_refused() {
    let scratch = Scratch::written("counts-page");
    let page = scratch.read("docs/services.md");
    scratch.write(
        "docs/services.md",
        &page.replace("<!-- coverage:end -->\n", ""),
    );
    assert_eq!(
        failed_check(&scratch),
        "docs/services.md has no `<!-- coverage:start -->` and `<!-- coverage:end -->` markers. Add them where the coverage table belongs.\n"
    );

    fs::remove_file(scratch.dir.join("docs/services.md")).expect("the page is removed");
    assert_eq!(
        failed_check(&scratch),
        "docs/services.md doesn't exist. Create it with the `<!-- coverage:start -->` and `<!-- coverage:end -->` markers.\n"
    );
}

/// The names differ only by a leading `Azure` or `Microsoft` and by case, and one is a link.
#[test]
fn the_check_fails_when_a_registered_service_is_listed_as_not_emulated() {
    let scratch = Scratch::written("listed");
    scratch.write(
        "docs/services/services.yaml",
        &format!("{REGISTRY}  - short: service-bus\n    name: Azure Service Bus\n  - short: foundry\n    name: Microsoft Foundry\n"),
    );
    assert_eq!(
        failed_check(&scratch),
        "docs/services.md lists Service Bus as not emulated, but Azure Service Bus is in the service registry. Remove it from the table under Not Emulated.\n\
         docs/services.md lists foundry as not emulated, but Microsoft Foundry is in the service registry. Remove it from the table under Not Emulated.\n"
    );
    let page = scratch.read("docs/services.md");
    scratch.write(
        "docs/services.md",
        &page.replace(
            "[Service Bus](https://example.com/bus), Event Grid, foundry",
            "Event Grid",
        ),
    );
    let checked = scratch.coverage(&["--check"]);
    assert!(checked.status.success(), "{}", stderr(&checked));
}

#[test]
fn a_services_page_without_the_not_emulated_table_is_refused() {
    let scratch = Scratch::written("unlisted");
    let page = scratch.read("docs/services.md");
    scratch.write(
        "docs/services.md",
        &page.replace("<!-- not-emulated:end -->\n", ""),
    );
    assert_eq!(
        failed_check(&scratch),
        "docs/services.md has no `<!-- not-emulated:start -->` and `<!-- not-emulated:end -->` markers. Add them around the table of services that Azure Double doesn't emulate.\n"
    );
}

#[test]
fn a_page_without_markers_is_refused() {
    let scratch = Scratch::new("markers");
    scratch.write("docs/services/vault/README.md", "# Vault\n");

    let written = scratch.coverage(&[]);

    assert_eq!(written.status.code(), Some(1));
    assert_eq!(
        stderr(&written),
        "docs/services/vault/README.md has no `<!-- operations:start -->` and `<!-- operations:end -->` markers. Add them under a `## Full Vault Operation Reference` heading.\n"
    );
}

#[test]
fn an_operations_table_outside_its_section_is_refused() {
    let scratch = Scratch::written("heading");
    let page = scratch.read("docs/services/vault/README.md");
    let heading = "## Full Vault Operation Reference\n";
    for section in [
        "",
        "## Operations\n",
        "### Full Vault Operation Reference\n",
        "## Full Vault Operation Reference\n\n### Updates\n",
        "```markdown\n## Full Vault Operation Reference\n```\n",
    ] {
        scratch.write(
            "docs/services/vault/README.md",
            &page.replace(heading, section),
        );

        assert_eq!(
            failed_check(&scratch),
            "docs/services/vault/README.md has its operations table outside the `## Full Vault Operation Reference` section. Put the `<!-- operations:start -->` and `<!-- operations:end -->` markers under that heading.\n",
            "{section}"
        );
    }

    let intro = format!("{heading}\nThe tables list each operation.\n");
    scratch.write(
        "docs/services/vault/README.md",
        &page.replace(heading, &intro),
    );
    let checked = scratch.coverage(&["--check"]);
    assert!(checked.status.success(), "{}", stderr(&checked));
}

#[test]
fn a_pinned_service_without_a_page_is_refused() {
    let scratch = Scratch::written("no-page");
    fs::remove_file(scratch.dir.join("docs/services/vault/README.md"))
        .expect("the page is removed");

    let checked = scratch.coverage(&["--check"]);

    assert_eq!(checked.status.code(), Some(1));
    assert_eq!(
        stderr(&checked),
        "docs/services/vault/README.md doesn't exist. Create the service page with the `<!-- operations:start -->` and `<!-- operations:end -->` markers under a `## Full Vault Operation Reference` heading.\n"
    );
}

#[test]
fn an_operations_table_without_a_pin_is_refused() {
    let scratch = Scratch::new("orphan");
    assert!(scratch.coverage(&[]).status.success());
    scratch.write("docs/services/other/README.md", PAGE);

    let checked = scratch.coverage(&["--check"]);

    assert_eq!(checked.status.code(), Some(1));
    assert_eq!(
        stderr(&checked),
        "docs/services/other/README.md has an operations table, but other has no spec pin in docs/services/services.yaml. Remove the table and its `<!-- operations:start -->` and `<!-- operations:end -->` markers, or pin the service's specification.\n"
    );
}

#[test]
fn a_scratch_workspace_never_reuses_a_folder() {
    let first = Scratch::new("exclusive");
    let second = Scratch::new("exclusive");

    assert_ne!(first.dir, second.dir);
    drop(second);
    assert!(first.dir.join("docs/services/services.yaml").is_file());
}

#[test]
fn a_snapshot_for_another_pin_is_refused() {
    let scratch = Scratch::written("stale-pin");
    scratch.write(
        "docs/services/services.yaml",
        &REGISTRY.replace("\"7.5\"", "\"7.6\""),
    );

    assert_eq!(
        failed_check(&scratch),
        "docs/services/specs.json doesn't match the spec pin of vault in docs/services/services.yaml. Run `cargo xtask coverage --refresh`.\n"
    );
}

#[test]
fn a_stale_duplicate_entry_is_refused() {
    let scratch = Scratch::written("duplicate");
    let mut snapshot: serde_json::Value = serde_json::from_str(SNAPSHOT).expect("JSON");
    let mut stale = snapshot["services"][0].clone();
    stale["api_version"] = "7.4".into();
    snapshot["services"]
        .as_array_mut()
        .expect("a list")
        .push(stale);
    scratch.write("docs/services/specs.json", &snapshot.to_string());

    assert_eq!(
        failed_check(&scratch),
        "docs/services/specs.json has 2 entries for vault, but it holds one for each spec pin. Run `cargo xtask coverage --refresh`.\n"
    );
}

#[test]
fn an_entry_without_a_pin_is_refused() {
    let scratch = Scratch::written("unpinned");
    let mut snapshot: serde_json::Value = serde_json::from_str(SNAPSHOT).expect("JSON");
    let mut other = snapshot["services"][0].clone();
    other["short"] = "other".into();
    snapshot["services"]
        .as_array_mut()
        .expect("a list")
        .push(other);
    scratch.write("docs/services/specs.json", &snapshot.to_string());

    assert_eq!(
        failed_check(&scratch),
        "docs/services/specs.json holds other, which has no spec pin in docs/services/services.yaml. Run `cargo xtask coverage --refresh`.\n"
    );
}

#[test]
fn an_operation_from_a_file_the_pin_doesnt_list_is_refused() {
    let scratch = Scratch::written("other-file");
    scratch.write(
        "docs/services/specs.json",
        &SNAPSHOT.replacen(
            "{\"file\": \"specification/vault/stable/7.5/secrets.json\", \"id\": \"GetSecret\"",
            "{\"file\": \"specification/vault/stable/7.5/keys.json\", \"id\": \"GetSecret\"",
            1,
        ),
    );

    assert_eq!(
        failed_check(&scratch),
        "docs/services/specs.json gives the operation GetSecret of vault from specification/vault/stable/7.5/keys.json, which the spec pin of vault doesn't list. Run `cargo xtask coverage --refresh`.\ndocs/services/vault/README.md has a stale operations table. Run `cargo xtask coverage`.\ndocs/services.md has a stale coverage table. Run `cargo xtask coverage`.\n"
    );
}

#[test]
fn a_route_that_answers_another_operation_is_refused() {
    let scratch = Scratch::written("mismatch");
    scratch.write(
        "crates/vault-provider/src/lib.rs",
        &ROUTES.replace("Method::PUT", "Method::GET"),
    );

    assert_eq!(
        failed_check(&scratch),
        "crates/vault-provider/src/lib.rs:2 answers `GET /secrets/{name}`, but the pinned specification defines SetSecret as `PUT /secrets/{name}`. Name the operation the route answers.\n"
    );
}

#[test]
fn a_route_outside_every_pinned_service_is_refused() {
    let scratch = Scratch::written("unowned");
    scratch.write(
        "crates/other-provider/src/lib.rs",
        &ROUTES.replace("Route {", "azure_double_provider::Route {"),
    );

    assert_eq!(
        failed_check(&scratch),
        "crates/other-provider/src/lib.rs:2 names the operation SetSecret, but no service with a spec pin in docs/services/services.yaml contains the file. Pin the service's specification, set `operation: None` in a `Route`, or leave `operation` out of a `#[route]`.\n"
    );
}

#[test]
fn an_explicit_empty_operation_is_refused_and_an_omitted_one_is_not() {
    let scratch = Scratch::written("empty-operation");
    let listener = |operation: &str| {
        format!(
            "routes! {{\n    enum ListenerRoute on Named(\"example\") {{\n        #[route(GET, \"/listener\"{operation})]\n        Listener = \"listener\",\n    }}\n}}\n"
        )
    };
    scratch.write("crates/vault-provider/src/listener.rs", &listener(""));

    let omitted = scratch.coverage(&["--check"]);

    assert!(omitted.status.success(), "{}", stderr(&omitted));
    scratch.write(
        "crates/vault-provider/src/listener.rs",
        &listener(", operation = \"\""),
    );
    let refused = failed_check(&scratch);
    assert!(
        refused.contains("crates/vault-provider/src/listener.rs:3 names the operation , which Vault secrets 7.5 at 0123456 doesn't define."),
        "{refused}"
    );
}

#[test]
fn a_route_template_with_a_query_is_refused() {
    let scratch = Scratch::written("query");
    scratch.write(
        "crates/vault-provider/src/lib.rs",
        &ROUTES.replace("/secrets/{name}", "/secrets/{name}?api-version=7.5"),
    );

    assert_eq!(
        failed_check(&scratch),
        "crates/vault-provider/src/lib.rs:2 has the path template `/secrets/{name}?api-version=7.5`, but the server matches only the URI path. Remove the query from the template.\n"
    );
}

#[test]
fn a_marker_outside_a_tests_folder_is_refused() {
    let scratch = Scratch::written("stray");
    scratch.write(
        "crates/vault-provider/src/lib.rs",
        &format!("{ROUTES}// covers: vault SetSecret\n#[test]\nfn unit() {{}}\n"),
    );

    assert_eq!(
        failed_check(&scratch),
        "crates/vault-provider/src/lib.rs:4 has a `// covers:` marker outside a `tests` folder. Put it on the HTTP test that sends the operation.\n"
    );
}

#[test]
fn a_marker_before_an_ignored_test_is_refused() {
    let scratch = Scratch::new("ignored");
    scratch.write(
        "crates/server/tests/vault.rs",
        &TEST.replace("#[test]\n", "#[test]\n#[ignore]\n"),
    );

    assert_eq!(
        failed_check(&scratch),
        "crates/server/tests/vault.rs:1 has a `// covers:` marker before an ignored test, which a test run skips. Mark a test that runs.\n"
    );
}

#[test]
fn an_unknown_option_is_refused() {
    let scratch = Scratch::new("usage");

    let checked = scratch.coverage(&["--write"]);

    assert_eq!(checked.status.code(), Some(1));
    assert!(stderr(&checked).contains(
        "Usage: cargo xtask coverage [--check | --refresh | --refresh-discovery] [<root>]"
    ));
}

/// A workspace with a service that has no pin and declares `POST /{tenant}/token`.
fn with_login(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    scratch.write(
        "docs/services/services.yaml",
        &format!(
            "{REGISTRY}  - short: login\n    name: Login\n    provider_crate: login-provider\n    paths:\n      - docs/services/login/**\n"
        ),
    );
    scratch.write(
        "crates/login-provider/src/routes.rs",
        "routes! {\n    enum SignIn<'p> on Authority {\n        #[route(POST, \"/{tenant}/token\")]\n        Token { tenant } = \"token\",\n    }\n}\n",
    );
    scratch
}

/// The `reference.yaml` of a page that lists `POST` at `path`.
fn listing(path: &str) -> String {
    format!(
        "operations:\n  routes:\n    heading: Operation\n    items:\n      - method: POST\n        path: {path}\n        summary: Gets a token.\n"
    )
}

const LISTED: &str = "docs/services/login/reference.yaml";

#[test]
fn a_page_listed_by_hand_is_compared_with_the_declared_routes() {
    let scratch = with_login("listed");
    scratch.write(LISTED, &listing("/{tenant}/tokens"));
    // Only the check compares the list, so a mismatch doesn't stop the tables.
    let written = scratch.coverage(&[]);
    assert!(written.status.success(), "{}", stderr(&written));

    let message = failed_check(&scratch);

    assert!(
        message.contains(
            "crates/login-provider/src/routes.rs:3 declares `POST /{tenant}/token`, which docs/services/login/reference.yaml doesn't list."
        ),
        "{message}"
    );
    assert!(
        message.contains(
            "docs/services/login/reference.yaml:5 lists `POST /{tenant}/tokens`, but no route of login serves it."
        ),
        "{message}"
    );

    scratch.write(LISTED, &listing("/{tenant}/token"));
    let passed = scratch.coverage(&["--check"]);
    assert!(passed.status.success(), "{}", stderr(&passed));
}

#[test]
fn a_service_whose_short_name_isnt_one_folder_is_refused() {
    let scratch = with_login("short");
    let registry = scratch.read("docs/services/services.yaml");
    let written = scratch.coverage(&[]);
    assert!(written.status.success(), "{}", stderr(&written));

    for short in ["..", "../login", "login/", "/login"] {
        scratch.write(
            "docs/services/services.yaml",
            &registry.replace("short: login", &format!("short: {short}")),
        );

        let message = failed_check(&scratch);

        assert!(
            message.contains(&format!(
                "`{short}` isn't the name of a folder in docs/services."
            )),
            "{message}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_page_listed_by_hand_in_a_linked_file_or_folder_is_refused() {
    let scratch = with_login("linked");
    let written = scratch.coverage(&[]);
    assert!(written.status.success(), "{}", stderr(&written));
    scratch.write("elsewhere/reference.yaml", &listing("/{tenant}/token"));
    let folder = scratch.dir.join("docs/services/login");
    let refused = |link: &str| {
        let message = failed_check(&scratch);
        assert!(
            message.contains(&format!("{link}: This is a link or isn't a regular file.")),
            "{message}"
        );
    };

    std::os::unix::fs::symlink(scratch.dir.join("elsewhere"), &folder).expect("a link");
    refused("docs/services/login");

    fs::remove_file(&folder).expect("the link is removed");
    fs::create_dir(&folder).expect("a folder");
    std::os::unix::fs::symlink(
        scratch.dir.join("elsewhere/reference.yaml"),
        folder.join("reference.yaml"),
    )
    .expect("a link");
    refused(LISTED);
}

/// The `reference.yaml` of a page that lists `POST` at `path` as not implemented.
fn unserved(path: &str) -> String {
    format!(
        "{}        status: ❌\nstatuses:\n  - {{label: ❌, meaning: Not served.}}\n",
        listing(path)
    )
}

/// A workspace with a service whose page lists `POST /{tenant}/device` by hand, beside a saved
/// discovery document that names that endpoint.
fn with_discovery(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    scratch.write(
        "docs/services/services.yaml",
        &format!(
            "{REGISTRY}  - short: login\n    name: Login\n    provider_crate: login-provider\n    paths:\n      - docs/services/login/**\n"
        ),
    );
    scratch.write(LISTED, &unserved("/{tenant}/device"));
    scratch.write(
        "docs/services/login/discovery.json",
        r#"{"source": "https://login.example.com/d", "endpoints": {"device_endpoint": "https://login.example.com/common/device"}}"#,
    );
    let written = scratch.coverage(&[]);
    assert!(written.status.success(), "{}", stderr(&written));
    scratch
}

#[test]
fn a_page_listed_by_hand_lists_each_endpoint_of_the_discovery_document() {
    let scratch = with_discovery("discovery");
    let passed = scratch.coverage(&["--check"]);
    assert!(passed.status.success(), "{}", stderr(&passed));

    scratch.write(LISTED, &unserved("/{tenant}/saml2"));
    let message = failed_check(&scratch);

    assert!(
        message.contains(
            "docs/services/login/discovery.json has `device_endpoint` at `/common/device`, which docs/services/login/reference.yaml doesn't list."
        ),
        "{message}"
    );
}

#[cfg(unix)]
#[test]
fn refresh_discovery_saves_the_live_document_and_reports_a_new_endpoint() {
    let scratch = with_discovery("refresh-discovery");
    let snapshot = scratch.read("docs/services/specs.json");
    let bin = scratch.dir.join("bin");
    fs::create_dir(&bin).expect("the folder is created");
    executable::write_executable(
        &bin.join("curl"),
        r#"#!/bin/sh
for url; do :; done
[ "$url" = https://login.example.com/d ] || { echo "unexpected $url" >&2; exit 22; }
echo '{"device_endpoint": "https://login.example.com/common/device", "new_endpoint": "https://login.example.com/common/new"}'
"#,
    );

    let refresh = || {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["coverage", "--refresh-discovery"])
            .arg(&scratch.dir)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .expect("xtask starts")
    };
    let refreshed = refresh();

    assert_eq!(refreshed.status.code(), Some(1));
    let message = stderr(&refreshed);
    assert!(
        message.contains("docs/services/login/discovery.json has `new_endpoint` at `/common/new`"),
        "{message}"
    );
    assert!(
        scratch
            .read("docs/services/login/discovery.json")
            .contains("\"new_endpoint\": \"https://login.example.com/common/new\"")
    );
    assert_eq!(scratch.read("docs/services/specs.json"), snapshot);
    let wrote = |output: &Output| String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(wrote(&refreshed).contains("Wrote docs/services/login/discovery.json."));
    assert!(wrote(&refresh()).contains("docs/services/login/discovery.json is current."));

    // A document with an endpoint that isn't a URL leaves the saved one alone.
    let saved = scratch.read("docs/services/login/discovery.json");
    for (value, shown) in [
        ("null", "null"),
        (r#""https://u@/common/device""#, "https://u@/common/device"),
    ] {
        executable::write_executable(
            &bin.join("curl"),
            &format!(
                "#!/bin/sh\necho '{{\"device_endpoint\": \"https://login.example.com/common/device\", \"new_endpoint\": {value}}}'\n"
            ),
        );
        let malformed = refresh();
        assert_eq!(malformed.status.code(), Some(1));
        assert!(
            stderr(&malformed).contains(&format!("gives `new_endpoint` the value `{shown}`")),
            "{}",
            stderr(&malformed)
        );
        assert_eq!(scratch.read("docs/services/login/discovery.json"), saved);
    }

    // A source that isn't a URL never reaches curl, which could read it as an option.
    let started = scratch.dir.join("started");
    executable::write_executable(
        &bin.join("curl"),
        &format!("#!/bin/sh\ntouch '{}'\n", started.display()),
    );
    scratch.write(
        "docs/services/login/discovery.json",
        r#"{"source": "-Kevil.cfg", "endpoints": {"device_endpoint": "https://login.example.com/common/device"}}"#,
    );
    let refused = refresh();
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        stderr(&refused).contains("Write a URL that starts with `https://`."),
        "{}",
        stderr(&refused)
    );
    assert!(!started.exists(), "curl started");
}

#[cfg(unix)]
#[test]
fn a_linked_discovery_document_is_neither_read_nor_written() {
    let scratch = with_discovery("linked-discovery");
    let saved = scratch.dir.join("docs/services/login/discovery.json");
    let elsewhere = scratch.dir.join("elsewhere.json");
    fs::rename(&saved, &elsewhere).expect("the file moves");
    std::os::unix::fs::symlink(&elsewhere, &saved).expect("a link");
    let before = scratch.read("elsewhere.json");

    for option in ["--check", "--refresh-discovery"] {
        let refused = scratch.coverage(&[option]);

        assert_eq!(refused.status.code(), Some(1), "{option}");
        assert!(
            stderr(&refused).contains(
                "docs/services/login/discovery.json: This is a link or isn't a regular file."
            ),
            "{option}: {}",
            stderr(&refused)
        );
    }
    assert_eq!(scratch.read("elsewhere.json"), before);
}
