//! Runs `cargo xtask release-notes` on a local repository, with a stand-in GitHub CLI that answers
//! from files and records each call, so no test reaches GitHub.
//!
//! This test binary also plays GitHub CLI. Each test copies it as `gh` into its own folder, beside
//! a copy of the built task, and runs that copy with the folder first on `PATH`. Windows looks for
//! a program in the running program's folder before `PATH`, so the stand-in is found on each
//! system. A plain harness lets one binary be both the tests and the stand-in.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking."
)]

#[path = "support/executable_copy.rs"]
mod executable_copy;
#[path = "../../factory/runner/tests/shared/harness.rs"]
mod harness;
#[expect(dead_code, reason = "these tests use only the folder and its cleanup")]
#[path = "support/scratch.rs"]
mod scratch;

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output};

use scratch::Scratch;
use serde_json::{Value, json};

/// Names the folder where the stand-in finds its answers and records its calls.
const ANSWERS: &str = "RELEASE_NOTES_TEST_ANSWERS";

const REGISTRY: &str = "\
services:
  - short: arm
    provider_crate: azure-double-arm
    paths: [docs/services/arm/**]
  - short: azure-devops
    provider_crate: azure-double-devops
    paths: [portal/pages/devops.js]
  - short: storage
    provider_crate: azure-double-storage
    paths: [docs/services/storage/**]
";

struct Repository {
    work: Scratch,
    programs: Scratch,
}

impl Repository {
    fn new(name: &str) -> Self {
        let repository = Self {
            work: Scratch::new("release-notes", name),
            programs: Scratch::new("release-notes-programs", name),
        };
        for (from, to) in [
            (env::current_exe().unwrap(), "gh"),
            (PathBuf::from(env!("CARGO_BIN_EXE_xtask")), "xtask"),
        ] {
            executable_copy::copy_executable(&from, &repository.program(to));
        }
        repository.write("docs/services/services.yaml", REGISTRY);
        repository.git(&["init", "--quiet"]);
        repository.commit();
        repository
    }

    fn program(&self, name: &str) -> PathBuf {
        self.programs
            .0
            .join(name)
            .with_extension(env::consts::EXE_EXTENSION)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.work.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A command in the repository that no Git variable or configuration of the host reaches.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test puts the stand-in first on the task's PATH"
    )]
    fn isolated(&self, program: &Path) -> Command {
        let path = env::var_os("PATH").unwrap_or_default();
        let folders = std::iter::once(self.programs.0.clone()).chain(env::split_paths(&path));
        let mut command = Command::new(program);
        command.current_dir(&self.work.0);
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env("PATH", env::join_paths(folders).unwrap())
            .env("HOME", &self.programs.0)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.programs.0.join("gitconfig"))
            .env(ANSWERS, &self.work.0);
        command
    }

    fn git(&self, args: &[&str]) -> String {
        let output = self
            .isolated(Path::new("git"))
            .args(["-c", "user.name=Test"])
            .args(["-c", "user.email=test@example.invalid"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    fn commit(&self) -> String {
        self.git(&["commit", "--quiet", "--allow-empty", "-m", "a change"]);
        self.head()
    }

    fn run(&self, args: &[&str]) -> Output {
        self.isolated(&self.program("xtask"))
            .arg("release-notes")
            .args(args)
            .output()
            .unwrap()
    }

    /// Each call that wasn't a read, with each argument in brackets.
    fn writes(&self) -> Vec<String> {
        fs::read_to_string(self.work.0.join("writes"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn stdout(output: &Output) -> String {
    assert!(output.status.success(), "{}", stderr(output));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A pull request as GitHub's list of a commit's pull requests shows it, with only some of the
/// fields that GitHub sends.
fn pull(number: u64, merged_at: Option<&str>) -> Value {
    json!({
        "url": format!("https://api.github.com/repos/o/r/pulls/{number}"),
        "number": number,
        "state": if merged_at.is_some() { "closed" } else { "open" },
        "title": "a change",
        "merged_at": merged_at,
        "base": { "ref": "main" },
    })
}

/// A file as GitHub's list of a pull request's files shows it.
fn file(filename: &str) -> Value {
    json!({
        "sha": "0000000000000000000000000000000000000000",
        "filename": filename,
        "status": "modified",
        "additions": 1,
        "deletions": 0,
        "changes": 1,
    })
}

fn renamed(from: &str, to: &str) -> Value {
    let mut file = file(to);
    file["status"] = json!("renamed");
    file["previous_filename"] = json!(from);
    file
}

const MERGED: Option<&str> = Some("2026-12-01T00:00:00Z");

impl Repository {
    /// Adds a commit that GitHub associates with `pull`.
    fn commit_of(&self, pull: &Value) {
        let commit = self.commit();
        self.write(&format!("commit-{commit}"), &json!([[pull]]).to_string());
    }

    /// Sets the pages of files that GitHub lists for pull request `number`.
    fn files(&self, number: u64, pages: &[&[Value]]) {
        self.write(&format!("files-{number}"), &json!(pages).to_string());
    }

    fn dry_run(&self, since: &str) -> String {
        stdout(&self.run(&[
            "label",
            "--repository",
            "o/r",
            "--since",
            since,
            "--dry-run",
        ]))
    }
}

/// A repository whose range after the returned commit holds two commits of pull request 7 and
/// one each of 8 and 9.
fn merged(name: &str) -> (Repository, String) {
    let repository = Repository::new(name);
    let base = repository.head();
    repository.write(
        &format!("commit-{base}"),
        &json!([[pull(6, MERGED)]]).to_string(),
    );
    for number in [7, 7, 8, 9] {
        repository.commit_of(&pull(number, MERGED));
    }
    // Two pages, as `--slurp` prints a long list.
    repository.files(
        7,
        &[
            &[file("crates/azure-double-storage/src/lib.rs")],
            &[file("portal/pages/devops.js"), file("Cargo.lock")],
        ],
    );
    repository.files(
        8,
        &[&[
            file("crates/azure-double-arm/src/lib.rs"),
            file("crates/azure-double-monitor/src/lib.rs"),
            file("crates/azure-double/src/cli/portal.rs"),
            file("factory/README.md"),
        ]],
    );
    repository.files(
        9,
        &[&[
            file("README.md"),
            file("portal/dist/notices.txt"),
            file("portal/extensions/modules/catalog/data/all.json"),
        ]],
    );
    (repository, base)
}

fn each_platform_and_portal_path_alone_gives_its_area_label() {
    let repository = Repository::new("single-file");
    let base = repository.head();
    for (number, path) in [
        (1, "crates/azure-double-provider/src/resource_manager.rs"),
        (2, "crates/azure-double-provider/src/authorization/tests.rs"),
        (3, "docs/design/azure-monitor.md"),
        (4, "docs/design/portal-observability.md"),
    ] {
        repository.commit_of(&pull(number, MERGED));
        repository.files(number, &[&[file(path)]]);
    }
    assert_eq!(
        repository.dry_run(&base),
        "#1: would add area: azure-platform\n\
         #2: would add area: azure-platform\n\
         #3: would add area: azure-platform\n\
         #4: would add area: portal\n\
         Merged pull requests read: 4.\n"
    );
}

fn an_unmerged_pull_request_gets_no_label() {
    let repository = Repository::new("unmerged");
    let base = repository.head();
    repository.commit_of(&pull(10, None));
    repository.files(10, &[&[file("docs/portal.md")]]);
    repository.commit_of(&pull(11, MERGED));
    repository.files(11, &[&[file("factory/README.md")]]);
    let out = repository.run(&["label", "--repository", "o/r", "--since", &base]);
    assert_eq!(
        stdout(&out),
        "#11: added area: factory\nMerged pull requests read: 1.\n"
    );
    let writes = repository.writes();
    assert!(
        writes.iter().all(|call| !call.contains("issues/10/")),
        "{writes:?}"
    );
}

fn a_file_renamed_out_of_an_area_keeps_the_area_label() {
    let repository = Repository::new("renamed");
    let base = repository.head();
    repository.commit_of(&pull(12, MERGED));
    repository.files(12, &[&[renamed("docs/portal.md", "notes/browser.md")]]);
    assert_eq!(
        repository.dry_run(&base),
        "#12: would add area: portal\nMerged pull requests read: 1.\n"
    );
}

fn a_dry_run_shows_the_labels_of_each_pull_request_and_writes_nothing() {
    let (repository, base) = merged("dry-run");
    let out = repository.run(&[
        "label",
        "--repository",
        "o/r",
        "--since",
        &base,
        "--dry-run",
    ]);
    assert_eq!(
        stdout(&out),
        "#7: would add service: azure-devops, service: storage\n\
         #8: would add area: azure-platform, area: factory, area: portal\n\
         #9: no area\n\
         Merged pull requests read: 3.\n"
    );
    assert_eq!(repository.writes(), Vec::<String>::new());
}

fn labeling_creates_each_label_once_and_adds_it_to_its_pull_request() {
    let (repository, base) = merged("label");
    stdout(&repository.run(&["label", "--repository", "o/r", "--since", &base]));
    let writes = repository.writes();
    let created: Vec<&str> = writes
        .iter()
        .filter_map(|call| call.strip_prefix("[label] [create] ["))
        .map(|call| {
            assert!(call.contains("] [--repo] [github.com/o/r] ["), "{call}");
            call.split(']').next().unwrap()
        })
        .collect();
    assert_eq!(
        created,
        [
            "service: azure-devops",
            "service: storage",
            "area: azure-platform",
            "area: factory",
            "area: portal",
        ]
    );
    let added: Vec<&String> = writes
        .iter()
        .filter(|call| call.starts_with("[api] [--method] [POST]"))
        .collect();
    assert_eq!(
        added,
        [
            "[api] [--method] [POST] [repos/o/r/issues/7/labels] [--hostname] [github.com] \
             [-f] [labels[]=service: azure-devops] [-f] [labels[]=service: storage]",
            "[api] [--method] [POST] [repos/o/r/issues/8/labels] [--hostname] [github.com] \
             [-f] [labels[]=area: azure-platform] [-f] [labels[]=area: factory] \
             [-f] [labels[]=area: portal]",
        ]
    );
}

fn a_revision_that_git_would_read_as_an_option_is_refused() {
    let repository = Repository::new("option");
    let out = repository.run(&["label", "--since", "--all"]);
    assert!(!out.status.success());
    assert!(stderr(&out).starts_with("Usage:"));
}

fn a_reversed_range_is_refused() {
    let (repository, base) = merged("reversed");
    let head = repository.head();
    let out = repository.run(&["label", "--since", &head, "--until", &base]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("isn't an ancestor"),
        "{}",
        stderr(&out)
    );
}

const TESTS: &[harness::Test] = &[
    (
        "a_dry_run_shows_the_labels_of_each_pull_request_and_writes_nothing",
        a_dry_run_shows_the_labels_of_each_pull_request_and_writes_nothing,
    ),
    (
        "labeling_creates_each_label_once_and_adds_it_to_its_pull_request",
        labeling_creates_each_label_once_and_adds_it_to_its_pull_request,
    ),
    (
        "a_revision_that_git_would_read_as_an_option_is_refused",
        a_revision_that_git_would_read_as_an_option_is_refused,
    ),
    ("a_reversed_range_is_refused", a_reversed_range_is_refused),
    (
        "each_platform_and_portal_path_alone_gives_its_area_label",
        each_platform_and_portal_path_alone_gives_its_area_label,
    ),
    (
        "an_unmerged_pull_request_gets_no_label",
        an_unmerged_pull_request_gets_no_label,
    ),
    (
        "a_file_renamed_out_of_an_area_keeps_the_area_label",
        a_file_renamed_out_of_an_area_keeps_the_area_label,
    ),
];

/// Plays GitHub CLI. A read of a commit's pull requests or of a pull request's files prints the
/// JSON that the test wrote. Every other call is recorded.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn gh() -> ExitCode {
    let dir = PathBuf::from(env::var_os(ANSWERS).unwrap());
    let args: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let read = match words.as_slice() {
        [
            "api",
            "--paginate",
            "--slurp",
            path,
            "--hostname",
            "github.com",
        ] => path
            .strip_prefix("repos/o/r/commits/")
            .and_then(|rest| rest.strip_suffix("/pulls"))
            .map(|sha| {
                fs::read(dir.join(format!("commit-{sha}"))).unwrap_or_else(|_| b"[[]]".to_vec())
            })
            .or_else(|| {
                let number = path
                    .strip_prefix("repos/o/r/pulls/")?
                    .strip_suffix("/files")?;
                Some(fs::read(dir.join(format!("files-{number}"))).unwrap())
            }),
        _ => None,
    };
    if let Some(answer) = read {
        io::stdout().write_all(&answer).unwrap();
    } else {
        let mut writes = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("writes"))
            .unwrap();
        let line: Vec<String> = args.iter().map(|arg| format!("[{arg}]")).collect();
        writeln!(writes, "{}", line.join(" ")).unwrap();
    }
    ExitCode::SUCCESS
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    let stand_in = env::current_exe()
        .unwrap()
        .file_stem()
        .is_some_and(|stem| stem == "gh");
    if stand_in {
        return gh();
    }
    let args: Vec<String> = env::args().skip(1).collect();
    harness::main(TESTS, &args)
}
