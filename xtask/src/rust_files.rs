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
    use crate::scratch::Scratch;

    /// The scratch folder goes when the test that made it fails.
    #[test]
    fn a_failed_test_leaves_no_scratch_folder() {
        let scratch = Scratch::new("xtask", "failed");
        let file = scratch.path("file");
        fs::write(&file, "").expect("a file is written");
        let folder = scratch.0.clone();
        assert!(file.is_file(), "the file exists before the failure");
        let failed = std::panic::catch_unwind(move || {
            let _held = scratch;
            panic!("the test fails while it holds the folder");
        });
        assert!(failed.is_err());
        let gone = fs::metadata(&folder).expect_err("the folder is gone");
        assert_eq!(gone.kind(), std::io::ErrorKind::NotFound, "{gone}");
    }

    #[test]
    fn lists_rust_sources_in_path_order_past_only_the_skipped_folders() {
        let scratch = Scratch::new("xtask", "rust-files");
        let root = scratch.0.clone();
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

        assert_eq!(
            files.expect("the files are listed"),
            [
                "crates/a/src/main.rs",
                "crates/a/target/debug/build.rs",
                "crates/b/src/lib.rs",
            ]
        );
        scratch.remove().expect("the scratch folder is removed");
    }
}
