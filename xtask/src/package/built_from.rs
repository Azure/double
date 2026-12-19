//! Checks that the source a release packages differs from the commit that other machines built
//! its archives from only in what release preparation changes: the version of `azure-double` in
//! its manifest and in its own `Cargo.lock` entry. Cargo builds the working tree, so the working
//! tree must match `HEAD`.

use std::error::Error;
use std::path::Path;
use std::process::{Command, Stdio};

use super::PACKAGE;
use crate::release;

/// Fails unless the working tree of the Git repository at `repo` matches `HEAD`, with no
/// changed, staged, or untracked file that Git doesn't ignore, and `HEAD` differs from `commit`,
/// the full SHA of a commit, only in the version of [`PACKAGE`]. `prepared` names the package's
/// manifest and `Cargo.lock`, the only files whose content may change, and only in that version.
/// A change of mode or type fails.
pub fn check(repo: &Path, commit: &str, prepared: &[&str]) -> Result<(), Box<dyn Error>> {
    let length = match git(repo, &["rev-parse", "--show-object-format"])?.trim() {
        "sha256" => 64,
        _ => 40,
    };
    if commit.len() != length
        || !commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(format!("--built-from must be a full commit SHA, not {commit:?}.").into());
    }
    let kind = git(repo, &["cat-file", "-t", commit])?;
    if kind.trim() != "commit" {
        return Err(format!(
            "--built-from {commit} names a {}, not a commit.",
            kind.trim()
        )
        .into());
    }
    let status = git(
        repo,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    let mut local = local_changes(&status);
    // `git status` doesn't compare a file whose index entry is marked assume-unchanged (a
    // lowercase tag) or skip-worktree (`S`), but Cargo still builds it.
    let listed = git(repo, &["ls-files", "-v", "-z"])?;
    local.extend(
        listed
            .split('\0')
            .filter(|entry| entry.starts_with(|tag: char| tag.is_ascii_lowercase() || tag == 'S'))
            .filter_map(|entry| entry.get(2..)),
    );
    if !local.is_empty() {
        return Err(format!(
            "the working tree differs from HEAD, so the build could differ from the included \
             archives' source. Commit or remove these files:\n{}",
            local.join("\n")
        )
        .into());
    }
    let raw = git(
        repo,
        &[
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--no-abbrev",
            commit,
            "HEAD",
            "--",
        ],
    )?;
    let mut changes = Vec::new();
    let mut fields = raw.split('\0').filter(|field| !field.is_empty());
    while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
        // `:<old mode> <new mode> <old blob> <new blob> <status>`
        let meta: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        let (Some(old_mode), Some(new_mode), Some(old), Some(new)) =
            (meta.first(), meta.get(1), meta.get(2), meta.get(3))
        else {
            return Err(format!("git diff --raw printed an unreadable line for {path}").into());
        };
        if !prepared.contains(&path) {
            changes.push(path.to_owned());
        } else if old_mode != new_mode {
            changes.push(format!("{path}: mode {old_mode} became {new_mode}"));
        } else {
            let lock = path == "Cargo.lock";
            let before = git(repo, &["cat-file", "blob", old])?;
            let after = git(repo, &["cat-file", "blob", new])?;
            if without_version(&before, lock) != without_version(&after, lock) {
                changes.push(format!(
                    "{path}: changes more than the version of {PACKAGE}"
                ));
            }
        }
    }
    if changes.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the included archives were built from {commit}, and HEAD changes more than a \
             release version since then:\n{}",
            changes.join("\n")
        )
        .into())
    }
}

/// `text` with the version of [`PACKAGE`] replaced by `*`: in a manifest, the `version` line of
/// its `[package]` table, and in `Cargo.lock`, the `version` line of its own `[[package]]`
/// entry. Every other byte, line endings included, stays as it is.
fn without_version(text: &str, lock: bool) -> String {
    let name = format!("name = \"{PACKAGE}\"");
    let mut ours = false;
    let mut out = String::with_capacity(text.len());
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        if line.starts_with('[') {
            ours = !lock && line == "[package]";
        } else if lock && line == name {
            ours = true;
        }
        if ours && is_version_line(line) {
            out.push_str("version = \"*\"");
            out.push_str(&raw[line.len()..]);
        } else {
            out.push_str(raw);
        }
    }
    out
}

/// The paths in `git status --porcelain=v1 -z` output. A rename or copy entry is followed by
/// a field that holds only the original path, which this keeps whole.
fn local_changes(status: &str) -> Vec<&str> {
    let mut paths = Vec::new();
    let mut fields = status.split('\0').filter(|field| !field.is_empty());
    while let Some(entry) = fields.next() {
        let (code, path) = entry.split_at(entry.len().min(3));
        paths.push(path);
        if code.contains(['R', 'C']) {
            paths.extend(fields.next());
        }
    }
    paths
}

/// Runs `git` in `repo` with paths printed as they are, and returns its standard output.
fn git(repo: &Path, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new("git")
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .current_dir(repo)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("could not start git: {error}"))?;
    if !output.status.success() {
        return Err(format!("git {} failed: {}", args.join(" "), output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

/// Whether `line` is exactly `version = "<version>"`, as a manifest and `Cargo.lock` write a
/// package's version.
fn is_version_line(line: &str) -> bool {
    line.strip_prefix("version = \"")
        .and_then(|rest| rest.strip_suffix('"'))
        .is_some_and(release::is_version)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    /// A Git repository in a new temporary directory, removed on drop. Its commands read no
    /// global or system Git configuration, so a signing requirement can't block a commit.
    struct Repo(PathBuf);

    impl Repo {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "xtask-built-from-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("crates/azure-double/src")).expect("the repository");
            let repo = Self(dir);
            repo.git(&["init", "-q"]);
            repo
        }

        fn git(&self, args: &[&str]) -> String {
            let output = Command::new("git")
                .current_dir(&self.0)
                .env("GIT_CONFIG_GLOBAL", self.0.join(".git-global-config"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                ])
                .args(args)
                .output()
                .expect("git starts");
            assert!(output.status.success(), "git {args:?} failed");
            String::from_utf8(output.stdout)
                .expect("UTF-8")
                .trim()
                .to_owned()
        }

        fn commit(&self, files: &[(&str, &str)]) -> String {
            for (path, text) in files {
                fs::write(self.0.join(path), text).expect("the file is written");
            }
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "-m", "change"]);
            self.git(&["rev-parse", "HEAD"])
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn check_compares_head_with_the_commit_in_git() {
        let repo = Repo::new();
        let manifest = |version: &str| {
            format!("[package]\nname = \"azure-double\"\nversion = \"{version}\"\n")
        };
        let built = repo.commit(&[
            ("crates/azure-double/Cargo.toml", &manifest("0.1.0")),
            (
                "Cargo.lock",
                "[[package]]\nname = \"azure-double\"\nversion = \"0.1.0\"\n",
            ),
            ("crates/azure-double/src/main.rs", "fn main() {}\n"),
        ]);
        repo.commit(&[
            ("crates/azure-double/Cargo.toml", &manifest("0.2.0")),
            (
                "Cargo.lock",
                "[[package]]\nname = \"azure-double\"\nversion = \"0.2.0\"\n",
            ),
        ]);
        check(&repo.0, &built, &PREPARED).expect("a version change is prepared");
        repo.commit(&[
            ("crates/azure-double/Cargo.toml", &manifest("0.2.0-next.3")),
            (
                "Cargo.lock",
                "[[package]]\nname = \"azure-double\"\nversion = \"0.2.0-next.3\"\n",
            ),
        ]);
        check(&repo.0, &built, &PREPARED).expect("a pre-release version change is prepared");

        let tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
        let error = check(&repo.0, &tree, &PREPARED)
            .expect_err("a tree is not a commit")
            .to_string();
        assert_eq!(
            error,
            format!("--built-from {tree} names a tree, not a commit.")
        );

        repo.commit(&[("crates/azure-double/src/caf\u{e9}.rs", "// \"quoted\"\n")]);
        let error = check(&repo.0, &built, &PREPARED)
            .expect_err("a file whose name Git would quote is not prepared")
            .to_string();
        assert!(
            error.ends_with(":\ncrates/azure-double/src/caf\u{e9}.rs"),
            "{error}"
        );

        repo.commit(&[("crates/azure-double/src/main.rs", "fn main() { loop {} }\n")]);
        let head = repo.git(&["rev-parse", "HEAD"]);
        check(&repo.0, &head, &PREPARED).expect("HEAD matches itself");

        let main = repo.0.join("crates/azure-double/src/main.rs");
        fs::write(&main, "fn main() { std::process::exit(1) }\n").expect("a local edit");
        let error = check(&repo.0, &head, &PREPARED)
            .expect_err("a local source edit is not HEAD")
            .to_string();
        assert!(
            error.starts_with("the working tree differs from HEAD")
                && error.ends_with(":\ncrates/azure-double/src/main.rs"),
            "{error}"
        );
        repo.git(&[
            "update-index",
            "--assume-unchanged",
            "crates/azure-double/src/main.rs",
        ]);
        let error = check(&repo.0, &head, &PREPARED)
            .expect_err("a hidden local edit is not HEAD")
            .to_string();
        assert!(
            error.ends_with(":\ncrates/azure-double/src/main.rs"),
            "{error}"
        );
        repo.git(&[
            "update-index",
            "--no-assume-unchanged",
            "crates/azure-double/src/main.rs",
        ]);
        repo.git(&["checkout", "--", "."]);

        fs::write(repo.0.join("crates/azure-double/src/extra.rs"), "").expect("a new file");
        let error = check(&repo.0, &head, &PREPARED)
            .expect_err("an untracked source file is not HEAD")
            .to_string();
        assert!(
            error.ends_with(":\ncrates/azure-double/src/extra.rs"),
            "{error}"
        );
        fs::remove_file(repo.0.join("crates/azure-double/src/extra.rs")).expect("removed");

        repo.commit(&[(
            "crates/azure-double/src/main.rs",
            "fn main() { loop { } }\n",
        )]);
        let error = check(&repo.0, &built, &PREPARED)
            .expect_err("a source change is not prepared")
            .to_string();
        assert_eq!(
            error,
            format!(
                "the included archives were built from {built}, and HEAD changes more than a \
                 release version since then:\ncrates/azure-double/src/caf\u{e9}.rs\n\
                 crates/azure-double/src/main.rs"
            )
        );
    }

    const PREPARED: [&str; 2] = ["crates/azure-double/Cargo.toml", "Cargo.lock"];

    #[test]
    fn only_the_version_of_azure_double_is_left_out() {
        let lock = "[[package]]\nname = \"azure-double\"\nversion = \"0.1.0\"\n\n\
                    [[package]]\nname = \"azure-double-state\"\nversion = \"0.1.0\"\n";
        assert_eq!(
            without_version(lock, true),
            "[[package]]\nname = \"azure-double\"\nversion = \"*\"\n\n\
             [[package]]\nname = \"azure-double-state\"\nversion = \"0.1.0\"\n"
        );
        assert_ne!(
            without_version(lock, true),
            without_version(lock.trim_end(), true),
            "a changed final newline stays visible"
        );
        let manifest = "[package]\nname = \"azure-double\"\nversion = \"0.1.0\"\n\n\
                        [dependencies.other]\nversion = \"1.0.0\"\n";
        assert_eq!(
            without_version(manifest, false),
            "[package]\nname = \"azure-double\"\nversion = \"*\"\n\n\
             [dependencies.other]\nversion = \"1.0.0\"\n"
        );
    }

    #[test]
    fn a_renamed_file_lists_both_its_paths() {
        assert_eq!(
            local_changes("R  new.rs\0old.rs\0 M Cargo.toml\0?? extra.rs\0"),
            ["new.rs", "old.rs", "Cargo.toml", "extra.rs"]
        );
    }

    #[test]
    fn another_package_version_or_a_mode_change_is_not_prepared() {
        let repo = Repo::new();
        let lock = |ours: &str, theirs: &str| {
            format!(
                "[[package]]\nname = \"azure-double\"\nversion = \"{ours}\"\n\n\
                 [[package]]\nname = \"azure-double-state\"\nversion = \"{theirs}\"\n"
            )
        };
        let manifest = "[package]\nname = \"azure-double\"\nversion = \"0.1.0\"\n";
        let built = repo.commit(&[
            ("crates/azure-double/Cargo.toml", manifest),
            ("Cargo.lock", &lock("0.1.0", "0.1.0")),
        ]);
        repo.commit(&[("Cargo.lock", &lock("0.1.0", "0.2.0"))]);
        let error = check(&repo.0, &built, &PREPARED)
            .expect_err("another package's version is not prepared")
            .to_string();
        assert!(
            error.ends_with(":\nCargo.lock: changes more than the version of azure-double"),
            "{error}"
        );

        repo.commit(&[("Cargo.lock", &lock("0.1.0", "0.1.0"))]);
        check(&repo.0, &built, &PREPARED).expect("the lock file is back");
        repo.git(&[
            "update-index",
            "--chmod=+x",
            "crates/azure-double/Cargo.toml",
        ]);
        repo.git(&["commit", "-q", "-m", "mode"]);
        repo.git(&["checkout", "--", "."]);
        let error = check(&repo.0, &built, &PREPARED)
            .expect_err("a mode change is not prepared")
            .to_string();
        assert!(
            error.ends_with(":\ncrates/azure-double/Cargo.toml: mode 100644 became 100755"),
            "{error}"
        );
    }

    #[test]
    fn a_commit_must_be_a_full_sha() {
        for commit in [
            "HEAD",
            "abc123",
            "--output=x",
            &"A".repeat(40),
            &"a".repeat(64),
        ] {
            let error = check(Path::new("."), commit, &PREPARED)
                .expect_err("only a full SHA is accepted")
                .to_string();
            assert_eq!(
                error,
                format!("--built-from must be a full commit SHA, not {commit:?}.")
            );
        }
    }
}
