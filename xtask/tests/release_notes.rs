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

const CONFIG: &str = r#"
changelog:
  categories:
    - { title: Portal, labels: ["area: portal"] }
    - { title: Azure Platform, labels: ["area: azure-platform"] }
    - { title: DevOps, labels: ["service: azure-devops"] }
    - { title: Storage, labels: ["service: storage"] }
    - { title: Factory, labels: ["area: factory"] }
    - { title: Housekeeping, labels: ["*"] }
"#;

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
        repository.write(".github/release.yml", CONFIG);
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

/// A repository whose range after the returned commit holds two commits of pull request 7 and
/// one each of 8 and 9.
fn merged(name: &str) -> (Repository, String) {
    let repository = Repository::new(name);
    let base = repository.head();
    repository.write(&format!("commit-{base}"), "6\n");
    for number in ["7", "7", "8", "9"] {
        let commit = repository.commit();
        repository.write(&format!("commit-{commit}"), &format!("{number}\n"));
    }
    repository.write(
        "files-7",
        "crates/azure-double-storage/src/lib.rs\nportal/pages/devops.js\nCargo.lock\n",
    );
    repository.write(
        "files-8",
        "crates/azure-double-arm/src/lib.rs\ncrates/azure-double-monitor/src/lib.rs\n\
         crates/azure-double/src/cli/portal.rs\nfactory/README.md\n",
    );
    repository.write(
        "files-9",
        "README.md\nportal/dist/notices.txt\nportal/extensions/modules/catalog/data/all.json\n",
    );
    (repository, base)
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
        .map(|call| call.split(']').next().unwrap())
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
            "[api] [--method] [POST] [repos/o/r/issues/7/labels] \
             [-f] [labels[]=service: azure-devops] [-f] [labels[]=service: storage]",
            "[api] [--method] [POST] [repos/o/r/issues/8/labels] \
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

fn check_names_a_registered_service_without_a_category() {
    let repository = Repository::new("missing");
    stdout(&repository.run(&["check"]));
    repository.write(
        "docs/services/services.yaml",
        &format!("{REGISTRY}  - short: cosmos-db\n"),
    );
    let out = repository.run(&["check"]);
    assert!(!out.status.success());
    let error = stderr(&out);
    assert!(
        error.contains("no category of its own for the label `service: cosmos-db`"),
        "{error}"
    );
}

fn check_refuses_two_services_under_one_heading() {
    let repository = Repository::new("shared-heading");
    let config = CONFIG
        .replace(
            r#"["service: azure-devops"]"#,
            r#"["service: azure-devops", "service: storage"]"#,
        )
        .replace(
            "    - { title: Storage, labels: [\"service: storage\"] }\n",
            "",
        );
    repository.write(".github/release.yml", &config);
    let out = repository.run(&["check"]);
    assert!(!out.status.success());
    let error = stderr(&out);
    assert!(error.contains("`service: azure-devops`"), "{error}");
    assert!(error.contains("`service: storage`"), "{error}");
}

fn check_refuses_a_catch_all_that_is_not_last() {
    let repository = Repository::new("catch-all");
    repository.write(
        ".github/release.yml",
        &format!("{CONFIG}    - {{ title: Late, labels: [late] }}\n"),
    );
    let out = repository.run(&["check"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("category last"));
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
        "check_names_a_registered_service_without_a_category",
        check_names_a_registered_service_without_a_category,
    ),
    (
        "check_refuses_two_services_under_one_heading",
        check_refuses_two_services_under_one_heading,
    ),
    (
        "check_refuses_a_catch_all_that_is_not_last",
        check_refuses_a_catch_all_that_is_not_last,
    ),
];

/// Plays GitHub CLI. A read of a commit's pull requests or of a pull request's files prints what
/// `--jq` would from the file that the test wrote. Every other call is recorded.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn gh() -> ExitCode {
    let dir = PathBuf::from(env::var_os(ANSWERS).unwrap());
    let args: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let read = match words.as_slice() {
        ["api", "--paginate", path, "--jq", _] => path
            .strip_prefix("repos/o/r/commits/")
            .and_then(|rest| rest.strip_suffix("/pulls"))
            .map(|sha| fs::read(dir.join(format!("commit-{sha}"))).unwrap_or_default())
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
