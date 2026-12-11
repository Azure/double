use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

pub(super) fn call(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("run")
        .args(args)
        .output()
        .expect("launch xtask")
}

pub(super) fn run_dir(id: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .join("target/hermetic")
        .join(id)
}

/// The run's current manifest: the highest-numbered version in its `manifest`
/// directory.
pub(super) fn manifest(id: &str) -> Value {
    let dir = run_dir(id).join("manifest");
    let latest = fs::read_dir(&dir)
        .expect("manifest directory")
        .filter_map(|entry| {
            let name = entry.expect("manifest entry").file_name();
            name.to_str()?.strip_suffix(".json")?.parse::<u64>().ok()
        })
        .max()
        .expect("a manifest version");
    serde_json::from_slice(&fs::read(dir.join(format!("{latest}.json"))).expect("read manifest"))
        .expect("manifest JSON")
}

/// Every path under `dir`, with the contents of each file, in a stable order.
/// Entries can disappear while another process changes the run.
pub(super) fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut entries = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        let Ok(list) = fs::read_dir(&next) else {
            continue;
        };
        for entry in list.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                pending.push(path.clone());
                entries.push((path, Vec::new()));
            } else {
                entries.push((path.clone(), fs::read(&path).unwrap_or_default()));
            }
        }
    }
    entries.sort();
    entries
}
