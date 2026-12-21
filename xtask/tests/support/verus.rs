//! A disposable checkout for the input checks and the live proof.

#[path = "scratch.rs"]
mod scratch;

use std::fs;
use std::process::Command;

pub(super) use scratch::Scratch;

pub(super) const SOURCE: &str = "crates/azure-double-state/src/lib.rs";

impl Scratch {
    pub(super) fn pilot(name: &str) -> Self {
        let dir = Self::new("xtask-verus", name);
        let git = Command::new("git")
            .args(["clone", "--quiet", "--no-local", "--depth=1", "--no-tags"])
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
            .arg(dir.as_ref())
            .output()
            .expect("git starts");
        assert!(
            git.status.success(),
            "{}",
            String::from_utf8_lossy(&git.stderr)
        );
        dir
    }

    pub(super) fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command.current_dir(self).arg("verus");
        command
    }

    pub(super) fn rejects(&self, file: &str, from: &str, to: &str, expected: &str) {
        let path = self.path(file);
        let original = fs::read_to_string(&path).expect("read the pilot input");
        let changed = original.replacen(from, to, 1);
        assert_ne!(changed, original, "no {from} in {file}");
        fs::write(&path, changed).expect("change the disposable copy");
        let output = self.command().output().expect("xtask starts");
        fs::write(path, original).expect("restore the input for the next case");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{from}: {stderr}");
        assert!(stderr.contains(expected), "expected {expected}: {stderr}");
    }
}
