//! The case each test builds: a Git repository, a state directory with the run's record, and
//! the check run from the repository.

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
};

/// A completed run in the runner's record format. `<fix-commit>` and `<docs-commit>` stand for
/// the commits its two actions produced.
pub(crate) const RECORD: &str = include_str!("../fixtures/record.json");

/// A pull request description with the run's summary, as `runner summary` prints it.
pub(crate) const BODY: &str = include_str!("../fixtures/body.md");

/// A run blocked because its `prompts` check program changed, with no actions. Its state
/// directory, working directory, inputs, and dispatch program are in separate folders outside the
/// home directory, and it names its workflow by a path in the working directory.
pub(crate) const BLOCKED_RECORD: &str = include_str!("../fixtures/blocked-record.json");

/// A pull request description with the blocked run's summary, as `runner summary` prints it.
pub(crate) const BLOCKED_BODY: &str = include_str!("../fixtures/blocked-body.md");

pub(crate) const RUN: &str = "queue-messages-1";

/// The home directory the check runs with. The completed run's folders are under it, and the
/// summary still shows none of them.
pub(crate) const HOME: &str = "/home/operator";

/// A Git repository whose last two commits are the run's actions, and a state directory.
pub(crate) struct Case {
    pub(crate) root: PathBuf,
    pub(crate) repo: PathBuf,
    pub(crate) state: PathBuf,
    pub(crate) base: String,
    pub(crate) fix: String,
    pub(crate) docs: String,
}

impl Case {
    /// The repository, with the completed run saved as version 10 of its record and the same
    /// run, still going, as version 9. The check reads version 10, the newest.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub(crate) fn new(name: &str) -> Self {
        let root = env::temp_dir().join(format!("factory-evidence-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(root.join("gitconfig"), "").unwrap();
        let mut case = Self {
            state: root.join("state"),
            root,
            repo,
            base: String::new(),
            fix: String::new(),
            docs: String::new(),
        };
        case.git(&["init", "--quiet", "--initial-branch=main"]);
        case.base = case.commit("README.md", "# Queue messages\n", "Add the service");
        case.git(&["tag", "base"]);
        case.fix = case.commit("scenarios/peek-lock.md", "One queue.\n", "Narrow peek-lock");
        case.docs = case.commit(
            "docs/visibility.md",
            "Thirty seconds.\n",
            "Document timeout",
        );
        let mut earlier = case.record();
        earlier["status"] = json!("running");
        earlier["actions"] = json!([]);
        case.save(9, &earlier);
        case.save(10, &case.record());
        case
    }

    /// A Git command in the repository that ignores the user's and the system's settings.
    pub(crate) fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.repo)
            .env("GIT_CONFIG_GLOBAL", self.root.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    pub(crate) fn git(&self, args: &[&str]) -> String {
        let out = self
            .command(Path::new("git"))
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// Commits one file on the current branch and returns the commit's full ID.
    pub(crate) fn commit(&self, path: &str, text: &str, message: &str) -> String {
        let file = self.repo.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// A commit on a branch that `main` doesn't contain.
    pub(crate) fn elsewhere(&self) -> String {
        self.git(&["switch", "--quiet", "--create", "side", "base"]);
        let side = self.commit("notes.md", "Elsewhere.\n", "Add a note elsewhere");
        self.git(&["switch", "--quiet", "main"]);
        side
    }

    /// The completed run, with its actions' commits.
    pub(crate) fn record(&self) -> Value {
        serde_json::from_str(&self.filled(RECORD)).unwrap()
    }

    /// The description of the completed run, with its actions' commits.
    pub(crate) fn body(&self) -> String {
        self.filled(BODY)
    }

    pub(crate) fn filled(&self, text: &str) -> String {
        text.replace("<fix-commit>", &self.fix)
            .replace("<docs-commit>", &self.docs)
    }

    /// Saves `record` as `record/<version>.json` in the run's directory.
    pub(crate) fn save(&self, version: u32, record: &Value) {
        let dir = self.state.join("runs").join(RUN).join("record");
        fs::create_dir_all(&dir).unwrap();
        let text = serde_json::to_vec_pretty(record).unwrap();
        fs::write(dir.join(format!("{version}.json")), text).unwrap();
    }

    /// Runs the check on `body` against the pull request from `base` to `head`. Returns the exit
    /// code and the report.
    pub(crate) fn check(&self, body: &str, base: &str, head: &str) -> (Option<i32>, Value) {
        self.check_with(body, base, head, &[])
    }

    /// As `check`, with more arguments after the required ones.
    pub(crate) fn check_with(
        &self,
        body: &str,
        base: &str,
        head: &str,
        more: &[&str],
    ) -> (Option<i32>, Value) {
        let file = self.root.join("body.md");
        fs::write(&file, body).unwrap();
        let mut command = self.invoke();
        command
            .arg("--body")
            .arg(&file)
            .arg("--state")
            .arg(&self.state);
        command.args(["--run", RUN, "--base", base, "--head", head]);
        command.args(more);
        let out = command.output().unwrap();
        let report = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
            json!({
                "stdout": String::from_utf8_lossy(&out.stdout),
                "stderr": String::from_utf8_lossy(&out.stderr),
            })
        });
        (out.status.code(), report)
    }

    /// The check, from the repository, with `HOME` as the home directory on every platform.
    pub(crate) fn invoke(&self) -> Command {
        let mut command = self.command(Path::new(env!("CARGO_BIN_EXE_evidence")));
        command.env("HOME", HOME).env("USERPROFILE", HOME);
        command
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// `body` without the list item whose first line starts with `first`, and its indented lines.
pub(crate) fn without(body: &str, first: &str) -> String {
    let mut kept = Vec::new();
    let mut skipping = false;
    for line in body.split_inclusive('\n') {
        if line.starts_with(first) {
            skipping = true;
        } else if !(skipping && line.starts_with("   ")) {
            skipping = false;
            kept.push(line);
        }
    }
    let kept = kept.concat();
    assert_ne!(kept, body, "no line starts with `{first}`");
    kept
}

/// The report's problems as their kind, subject, and message.
pub(crate) fn problems(report: &Value) -> Vec<(String, String, String)> {
    let Some(problems) = report["problems"].as_array() else {
        panic!("the report has no problems list: {report:#}");
    };
    problems
        .iter()
        .map(|problem| {
            let field = |name: &str| problem[name].as_str().unwrap_or_default().to_owned();
            (field("kind"), field("subject"), field("message"))
        })
        .collect()
}

/// Asserts that the check failed with one problem, of `kind` and about `subject`, whose message
/// contains each of `parts`.
pub(crate) fn fails_with(result: &(Option<i32>, Value), kind: &str, subject: &str, parts: &[&str]) {
    let (code, report) = result;
    assert_eq!(*code, Some(1), "{report:#}");
    let problems = problems(report);
    let [(found_kind, found_subject, message)] = problems.as_slice() else {
        panic!("expected one problem: {report:#}");
    };
    assert_eq!(
        (found_kind.as_str(), found_subject.as_str()),
        (kind, subject)
    );
    for part in parts {
        assert!(message.contains(part), "`{part}` isn't in: {message}");
    }
}
