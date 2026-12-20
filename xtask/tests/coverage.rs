//! Tests for `cargo xtask coverage`, which checks the operations snapshot and the routes against
//! the pinned REST specifications. Each test runs the built task, offline, on a small workspace in the test run's
//! temporary directory.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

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
fn the_check_passes_when_each_route_answers_its_operation() {
    let scratch = Scratch::new("pass");

    let checked = scratch.coverage(&["--check"]);

    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
    assert_eq!(
        String::from_utf8_lossy(&checked.stdout),
        "The operations snapshot matches the spec pins, and each route answers its operation.\n"
    );
    assert_eq!(scratch.read("docs/services/specs.json"), SNAPSHOT);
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
    let scratch = Scratch::new("stale-pin");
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
    let scratch = Scratch::new("duplicate");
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
    let scratch = Scratch::new("unpinned");
    scratch.write(
        "docs/services/services.yaml",
        &REGISTRY.replace("short: vault", "short: other"),
    );

    assert_eq!(
        failed_check(&scratch),
        "docs/services/specs.json has no entry for the spec pin of other in docs/services/services.yaml. Run `cargo xtask coverage --refresh`.\ndocs/services/specs.json holds vault, which has no spec pin in docs/services/services.yaml. Run `cargo xtask coverage --refresh`.\n"
    );
}

#[test]
fn an_operation_from_a_file_the_pin_doesnt_list_is_refused() {
    let scratch = Scratch::new("other-file");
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
        "docs/services/specs.json gives the operation GetSecret of vault from specification/vault/stable/7.5/keys.json, which the spec pin of vault doesn't list. Run `cargo xtask coverage --refresh`.\n"
    );
}

#[test]
fn a_route_that_answers_another_operation_is_refused() {
    let scratch = Scratch::new("mismatch");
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
    let scratch = Scratch::new("unowned");
    scratch.write(
        "crates/other-provider/src/lib.rs",
        &ROUTES.replace("Route {", "azure_double_provider::Route {"),
    );

    assert_eq!(
        failed_check(&scratch),
        "crates/other-provider/src/lib.rs:2 names the operation SetSecret, but no service with a spec pin in docs/services/services.yaml contains the file. Pin the service's specification or set `operation: None`.\n"
    );
}

#[test]
fn a_route_template_with_a_query_is_refused() {
    let scratch = Scratch::new("query");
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
fn a_mode_is_required() {
    let scratch = Scratch::new("usage");

    let checked = scratch.coverage(&[]);

    assert_eq!(checked.status.code(), Some(1));
    assert!(
        stderr(&checked).contains("Usage: cargo xtask coverage (--check | --refresh) [<root>]")
    );
}
