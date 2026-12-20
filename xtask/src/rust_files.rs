//! Lists the Rust sources under a folder of the workspace, for the tasks that read them.

use std::fs;
use std::path::Path;

/// Returns each Rust source under `root/folder`, relative to `root` with `/` between folders, in
/// path order. It skips each folder in `skip`, relative to `root`, and no other folder, so a
/// caller that reads a tree with build output lists that folder in `skip`.
pub(crate) fn rust_files(
    root: &Path,
    folder: &Path,
    skip: &[&Path],
) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    add(root, folder, skip, &mut files)?;
    Ok(files)
}

fn add(root: &Path, folder: &Path, skip: &[&Path], files: &mut Vec<String>) -> Result<(), String> {
    let path = root.join(folder);
    let mut names = fs::read_dir(&path)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|error| format!("can't read {}: {error}", path.display()))?;
    names.sort();
    for name in names {
        let relative = folder.join(&name);
        if root.join(&relative).is_dir() {
            if !skip.contains(&relative.as_path()) {
                add(root, &relative, skip, files)?;
            }
        } else if relative
            .extension()
            .is_some_and(|extension| extension == "rs")
        {
            let parts: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            files.push(parts.join("/"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its scratch directories"
    )]
    fn lists_rust_sources_in_path_order_past_only_the_skipped_folders() {
        let root = std::env::temp_dir().join(format!("xtask-rust-files-{}", process::id()));
        fs::create_dir(&root).expect("a new folder");
        for file in [
            "crates/b/src/lib.rs",
            "crates/a/src/main.rs",
            "crates/a/src/notes.md",
            "crates/a/target/debug/build.rs",
            "crates/skipped/src/lib.rs",
        ] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
            fs::write(path, "").expect("a file");
        }

        let files = rust_files(&root, Path::new("crates"), &[Path::new("crates/skipped")]);
        fs::remove_dir_all(&root).expect("the folder is removed");

        assert_eq!(
            files.expect("the files are listed"),
            [
                "crates/a/src/main.rs",
                "crates/a/target/debug/build.rs",
                "crates/b/src/lib.rs",
            ]
        );
    }
}
