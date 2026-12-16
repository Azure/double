//! Exercises the actual executable through the pinned, unmodified Azure DevOps Node client.

use std::path::Path;
use std::process::Command;

#[test]
fn released_node_client_scenarios() {
    let scenarios = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("clients")
        .join("azure-devops");
    let status = Command::new("node")
        .args([
            "--test",
            "projects.test.js",
            "git.test.js",
            "extension.test.js",
        ])
        .current_dir(scenarios)
        .env("AZURE_DOUBLE_BIN", env!("CARGO_BIN_EXE_azure-double"))
        .env_remove("ADO_EXTENSION_VSIX")
        .status()
        .expect(
            "install Node.js and restore the pinned scenario packages before running engine tests",
        );
    assert!(
        status.success(),
        "the released Node client's scenarios failed: {status}"
    );
}
