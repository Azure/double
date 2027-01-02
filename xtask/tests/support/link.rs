//! Links a folder to another folder, for a test that a task refuses to write through a link.

use std::path::Path;

/// Makes `link` a link to the folder `target`: a symbolic link, or on Windows a junction, which
/// needs no privilege.
pub fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("a link");
    #[cfg(windows)]
    {
        use std::path::PathBuf;

        // `cmd` reads a forward slash as the start of a switch.
        let native = |path: &Path| path.components().collect::<PathBuf>();
        let linked = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([native(link), native(target)])
            .output()
            .expect("cmd starts");
        assert!(linked.status.success(), "a junction");
    }
}
