//! Finds a run's current manifest, the highest-numbered version in its `manifest` directory.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The highest-numbered version in `dir`, a run's `manifest` directory, or `None` when it holds
/// no version. `xtask run` names each version `<number>.json`, with the number in decimal and
/// no leading zeros. Other names are skipped. Returns the error from reading the directory or
/// one of its entries.
pub(crate) fn newest(dir: &Path) -> io::Result<Option<PathBuf>> {
    let mut newest = None;
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        let version = name
            .to_str()
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(|stem| stem.parse::<u64>().ok());
        newest = newest.max(version);
    }
    Ok(newest.map(|version| dir.join(format!("{version}.json"))))
}
