//! A stand-in for every program that `cargo xtask watch` starts. The tests compile this file with
//! `rustc` and link it under each program's name, so the same tests run on every system.
//!
//! - `git worktree` adds its arguments as a line to the file `calls`, prints no worktree, and exits
//!   with `STAND_IN_WORKTREES_EXIT`, or 0. Any other `git` prints the branch in `STAND_IN_BRANCH`.
//! - `cargo build` keeps its arguments in the file `build`, and prints the message in
//!   `STAND_IN_MESSAGE`.
//! - Any other start, of the watcher, the fixer, or an agent program, keeps its arguments, its
//!   working folder, and the first folder on `PATH`, one to a line, in the file `record`, and adds
//!   the line `watcher` to `calls`. It exits with `STAND_IN_EXIT`, or 0.
//!
//! The files go in the folder that `STAND_IN_DIR` names.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

fn main() {
    let mut args = env::args();
    let program = args.next().unwrap();
    let args: Vec<String> = args.collect();
    let dir = PathBuf::from(env::var_os("STAND_IN_DIR").unwrap());
    match Path::new(&program).file_stem().unwrap().to_str().unwrap() {
        "git" if args[0] == "worktree" => {
            call(&dir, &format!("git {}", args.join(" ")));
            let code = env::var("STAND_IN_WORKTREES_EXIT").map_or(0, |code| code.parse().unwrap());
            if code != 0 {
                eprintln!("fatal: the stand-in Git fails");
            }
            process::exit(code);
        }
        "git" => println!("{}", env::var("STAND_IN_BRANCH").unwrap()),
        "cargo" if args[0] == "build" => {
            fs::write(dir.join("build"), args.join(" ")).unwrap();
            println!("{}", env::var("STAND_IN_MESSAGE").unwrap());
        }
        _ => {
            let mut lines = args;
            lines.push(format!("in {}", env::current_dir().unwrap().display()));
            let path = env::var_os("PATH").unwrap();
            let first = env::split_paths(&path).next().unwrap();
            lines.push(format!("path {}", first.display()));
            fs::write(dir.join("record"), lines.join("\n")).unwrap();
            call(&dir, "watcher");
            let code = env::var("STAND_IN_EXIT").map_or(0, |code| code.parse().unwrap());
            process::exit(code);
        }
    }
}

/// Adds `line` to the file `calls`, so a test sees the order of the calls.
fn call(dir: &Path, line: &str) {
    let mut calls = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("calls"))
        .unwrap();
    writeln!(calls, "{line}").unwrap();
}
