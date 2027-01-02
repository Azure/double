//! A stand-in for GitHub CLI that `cargo xtask worktrees` calls. The tests compile this file with
//! `rustc` and name it `gh`, so the same tests run on every system.
//!
//! It joins its arguments with spaces and looks for a line in the file `gh-answers`, in the folder
//! that `STAND_IN_DIR` names, that starts with them and a tab. It prints the rest of that line, or
//! `[]`, the answer of a list that finds nothing, when no line matches. With `STAND_IN_GH_EXIT`
//! set, it prints nothing and exits with that code. With `STAND_IN_GH_COMMIT` set, it first makes an
//! empty commit `Later` in that folder when it's asked about the pull requests based on a branch.
//! With `STAND_IN_GH_SWITCH` set, it switches that worktree to a new branch at the same commit.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs, process};

fn main() {
    if let Ok(code) = env::var("STAND_IN_GH_EXIT") {
        eprintln!("the stand-in GitHub CLI fails");
        process::exit(code.parse().unwrap());
    }
    let call = env::args().skip(1).collect::<Vec<_>>().join(" ");
    if let Some(folder) = env::var_os("STAND_IN_GH_COMMIT").filter(|_| call.contains("--base")) {
        let status = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--no-verify",
            ])
            .args(["--allow-empty", "--message=Later"])
            .current_dir(folder)
            .status()
            .unwrap();
        assert!(status.success());
    }
    if let Some(folder) = env::var_os("STAND_IN_GH_SWITCH").filter(|_| call.contains("--base")) {
        let status = Command::new("git")
            .args(["switch", "--quiet", "-c", "replacement"])
            .current_dir(folder)
            .status()
            .unwrap();
        assert!(status.success());
    }
    let dir = PathBuf::from(env::var_os("STAND_IN_DIR").unwrap());
    let answers = fs::read_to_string(dir.join("gh-answers")).unwrap_or_default();
    let answer = answers
        .lines()
        .find_map(|line| line.strip_prefix(&call)?.strip_prefix('\t'))
        .unwrap_or("[]");
    println!("{answer}");
}
