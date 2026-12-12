//! Explicit engine checks for the isolated CI command.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn runtime() -> String {
    let runtime = env::var("DOUBLE_TEST_RUNTIME").expect("set DOUBLE_TEST_RUNTIME=podman");
    assert_eq!(runtime, "podman", "Azure Double uses Podman only");
    runtime
}

fn checked(out: &Output) -> String {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone()).expect("UTF-8 command output")
}

fn xtask(args: &[&str]) -> String {
    checked(
        &Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(args)
            .output()
            .expect("start xtask"),
    )
}

fn assert_no_resources(runtime: &str, id: &str) {
    for (kind, list) in [
        ("container", vec!["ls", "-a", "-q"]),
        ("image", vec!["ls", "-q"]),
        ("network", vec!["ls", "-q"]),
        ("volume", vec!["ls", "-q"]),
    ] {
        let filter = format!("label=org.azure.double.run={id}");
        let value = checked(
            &Command::new(runtime)
                .arg(kind)
                .args(list)
                .args(["--filter", &filter])
                .output()
                .expect("list labeled resources"),
        );
        writeln!(
            io::stdout().lock(),
            "{kind} leftovers ({filter}): {value:?}"
        )
        .expect("write inventory");
        assert_eq!(value.trim(), "");
    }
}

#[test]
fn single_runtime_acceptance() {
    let runtime = runtime();
    let result = Command::new(env!("CARGO"))
        .args(["xtask", "ci", "--runtime", &runtime])
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    writeln!(io::stdout().lock(), "{output}").unwrap();
    let id = output
        .lines()
        .find_map(|s| s.strip_prefix("Run ID: "))
        .expect("the outer run prints its ID");
    checked(&result);
    assert!(output.contains("all 8 steps passed"));
    let versions = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/hermetic")
        .join(id)
        .join("manifest");
    // The highest-numbered version is the current manifest.
    let latest = fs::read_dir(&versions)
        .unwrap()
        .filter_map(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_str()?
                .strip_suffix(".json")?
                .parse::<u64>()
                .ok()
        })
        .max()
        .expect("the run saved a manifest");
    let manifest = fs::read_to_string(versions.join(format!("{latest}.json"))).unwrap();
    writeln!(io::stdout().lock(), "{manifest}").unwrap();
    let doc: Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(doc["run"], id);
    assert_eq!(doc["runtime"], runtime);
    assert!(
        doc["resources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "image")
    );
    assert_no_resources(&runtime, id);
}

#[test]
fn container_scenario_each_runtime() {
    let runtime = runtime();
    let image = env::var("DOUBLE_TEST_IMAGE")
        .expect("set DOUBLE_TEST_IMAGE to a pinned local Azure Linux digest");
    assert!(image.starts_with("mcr.microsoft.com/azurelinux/core:") && image.contains("@sha256:"));
    let run = |args: &[&str]| xtask(&[&["run", "--runtime", &runtime], args].concat());
    let id = run(&["start"]);
    let id = id.trim();
    let result = std::panic::catch_unwind(|| {
        let port = run(&[
            "publish", id, "scenario", "8080", &image, "--", "sleep", "180",
        ]);
        assert_ne!(port.trim().parse::<u16>().unwrap(), 0);
        let name = format!("double-{id}-scenario");
        let state = checked(
            &Command::new(&runtime)
                .args([
                    "container",
                    "inspect",
                    "--format",
                    "{{.State.Running}}",
                    &name,
                ])
                .output()
                .unwrap(),
        );
        assert_eq!(state.trim(), "true");
    });
    run(&["cleanup", id]);
    assert_no_resources(&runtime, id);
    if let Err(failure) = result {
        std::panic::resume_unwind(failure);
    }
}
