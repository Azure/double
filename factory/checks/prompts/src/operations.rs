//! `cargo xtask coverage`, which checks a pinned service's routes, covering tests, and the
//! operations table on its page against its pinned REST specification, and writes that table, the
//! coverage table in `docs/services.md`, and the specification snapshot.
//!
//! From the same contract the docs check also runs `cargo xtask lint-content`, the repository's
//! content rules, on the committed tree. From contract [`PACKAGE_BUILD`] the build-the-fake
//! check builds the package and runs its tests on the committed tree with [`PACKAGE`], rather
//! than trusting the build's record of whether they passed.
//!
//! These tasks build product crates, so from contract [`BUILD_IMAGE`] the check runs them in the
//! pinned build image rather than with the host's cargo, as the acceptance check runs its own
//! cargo commands, unless `DOUBLE_PROMPTS_HOST_CARGO=1` opts out and keeps the host's cargo.
//! `DOUBLE_PROMPTS_BUILD_IMAGE=1` opts a run on an earlier contract in, so a run whose workflow
//! froze its commands before the build image also keeps product crates off the host. Either
//! variable changes only where the task runs, not what the check checks.
//! The check carries out a finding's remedy, a refresh of the snapshot or a write of the table,
//! in the same image, and `prompts --xtask-coverage` runs the task the same way for a maintainer.

use crate::{Defect, defect};
use factory_build_image::{Access, Cargo};
use std::{
    io::{self, Write},
    path::Path,
    process::{Command, ExitCode, ExitStatus, Stdio},
};

/// The comment that starts the operations table.
pub(crate) const START: &str = "<!-- operations:start -->";

/// The comment that ends the operations table.
const END: &str = "<!-- operations:end -->";

/// The contract from which the check runs `cargo xtask coverage` in the pinned build image.
pub(crate) const BUILD_IMAGE: u8 = 14;

/// The contract from which the build-the-fake check builds the package and runs its tests.
pub(crate) const PACKAGE_BUILD: u8 = 27;

/// The command, after `cargo`, that builds the package and runs its tests: the repository's
/// CI test step, which compiles every crate in the workspace.
pub(crate) const PACKAGE: [&str; 4] = ["--quiet", "test", "--workspace", "--locked"];

/// How many of the last lines of the package build's standard error are repeated after its
/// standard output: enough for why a test process died, which cargo and the process print last.
const CAUSE_LINES: usize = 10;

/// The variable that, set to `1`, keeps `cargo xtask coverage` on the host's cargo.
const HOST_CARGO: &str = "DOUBLE_PROMPTS_HOST_CARGO";

/// The variable that, set to `1`, runs `cargo xtask coverage` in the build image under any
/// contract.
const IMAGE_CARGO: &str = "DOUBLE_PROMPTS_BUILD_IMAGE";

/// The folder and the page, relative to the repository root, that the task's write modes change.
const WRITES: [&str; 2] = ["docs/services", "docs/services.md"];

/// Where `cargo xtask coverage` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// The host's cargo, which a run on a contract before [`BUILD_IMAGE`] keeps.
    Host,
    /// A container of the pinned build image.
    Image,
}

/// The parts of `page` before and after its operations table, or the whole page and nothing
/// when it lacks either comment. `cargo xtask coverage` finds the table with the same `between`.
pub(crate) fn around_table(page: &str) -> [&str; 2] {
    azure_double_markdown::between(page, START, END)
        .map_or([page, ""], |[before, _, after]| [before, after])
}

/// Each row of the operations table in `page`, with the method and full path it stands for.
/// `cargo xtask coverage` shortens the path start that a group shares to `...`, shows that start
/// once above the group's rows, and breaks a long route across lines.
pub(crate) fn rows(page: &str) -> Vec<(&str, String)> {
    let table = azure_double_markdown::between(page, START, END).map_or("", |[_, table, _]| table);
    let mut base = "";
    let mut rows = Vec::new();
    for line in table.lines() {
        if line.starts_with("### ") {
            base = "";
        } else if line.starts_with('/') {
            base = line;
        } else if let Some(route) = line
            .split_once("<br>`")
            .and_then(|(_, route)| route.strip_suffix("` |"))
        {
            let route = route.replace("`<br>`", "");
            rows.push((line, route.replacen(" ...", &format!(" {base}"), 1)));
        }
    }
    rows
}

/// Where a check under `contract` runs the task: in the build image from [`BUILD_IMAGE`], or
/// under any contract when `DOUBLE_PROMPTS_BUILD_IMAGE=1` opts in, unless
/// `DOUBLE_PROMPTS_HOST_CARGO=1` opts out. Setting both is an error.
pub(crate) fn place(contract: u8) -> Result<Place, String> {
    match (opted(HOST_CARGO), opted(IMAGE_CARGO)) {
        (true, true) => Err(format!(
            "{HOST_CARGO}=1 and {IMAGE_CARGO}=1 are both set; set at most one: the first keeps \
             `cargo xtask coverage` on the host's cargo, the second runs it in the build image"
        )),
        (false, true) => Ok(Place::Image),
        (false, false) if contract >= BUILD_IMAGE => Ok(Place::Image),
        (true | false, false) => Ok(Place::Host),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn opted(variable: &str) -> bool {
    std::env::var_os(variable).is_some_and(|value| value == "1")
}

/// The build-the-fake check's defects from the tasks it runs at the build commit, with one
/// build image. With `coverage`, a defect for each finding of the coverage task when the step
/// builds a service with a `spec` pin or changes the services page: a route whose method or path
/// differs from its operation, an operation without a covering test, a stale table, and the rest.
/// The build fixes them before the docs step runs. In the build image, the check carries out a
/// finding's remedy that the task names, refreshing the snapshot or writing the tables, so the
/// build's agent never starts the image itself. The `waiting` operations, each as a service's short
/// name and an operation ID, need no covering test yet. With `package`, a `package-failed` defect
/// when [`PACKAGE`] fails on the committed tree.
pub(crate) fn build(
    root: &Path,
    place: Place,
    coverage: bool,
    waiting: &[(String, String)],
    package: bool,
) -> Vec<Defect> {
    let failed = |error: String| {
        [("operations-check", coverage), ("package-failed", package)]
            .into_iter()
            .filter(|(_, runs)| *runs)
            .map(|(code, _)| defect(code, error.clone()))
            .collect::<Vec<_>>()
    };
    let mut task = match Task::new(root, place) {
        Ok(task) => task,
        Err(error) => return failed(error),
    };
    task.waiting = waiting;
    let mut defects = task
        .settle(|task| built(task, coverage, package), Vec::is_empty)
        .unwrap_or_else(failed);
    if let Err(error) = task.finish(Ok(())) {
        defects.push(defect("engine-admission", error));
    }
    defects
}

/// The defects from one run of the tasks that [`build`] describes.
fn built(task: &Task<'_>, coverage: bool, package: bool) -> Vec<Defect> {
    let mut defects = Vec::new();
    if coverage {
        match task.findings(true).and_then(|found| task.carry_out(found)) {
            Ok(found) => defects.extend(
                found
                    .into_iter()
                    .map(|line| defect("operations-check", line)),
            ),
            Err(error) => defects.push(defect("operations-check", error)),
        }
    }
    if package {
        defects.extend(task.package());
    }
    defects
}

/// The docs check's defects from the repository's own tasks, run with one build image: with `lint`,
/// a `content-lint` defect when `cargo xtask lint-content` fails on the committed tree, and, with
/// `tables`, when the service's page holds an operations table or the services page holds the
/// coverage table, in the tree the task reads or at the build's commit, a defect for each finding
/// about a service page or the services page: a stale table, a missing page or markers, or a
/// table without a pin. The build-the-fake check already reports the findings about routes and
/// tests. When the coverage task fails and no line names a file, such as when it can't read the
/// registry or doesn't build, its output is the defect, since the task stopped before it checked
/// any page. In the build image, the check writes a stale table itself.
pub(crate) fn page(root: &Path, tables: bool, place: Place, lint: bool) -> Vec<Defect> {
    if !tables && !lint {
        return Vec::new();
    }
    let run = |task: &Task<'_>| {
        let mut defects = if tables {
            page_findings(task, lint)
        } else {
            Vec::new()
        };
        if lint {
            defects.extend(task.lint());
        }
        defects
    };
    let failed = |error: String| {
        let code = if tables {
            "operations-check"
        } else {
            "content-lint"
        };
        vec![defect(code, error)]
    };
    let mut task = match Task::new(root, place) {
        Ok(task) => task,
        Err(error) => return failed(error),
    };
    let mut defects = task.settle(run, Vec::is_empty).unwrap_or_else(failed);
    if let Err(error) = task.finish(Ok(())) {
        defects.push(defect("engine-admission", error));
    }
    defects
}

/// The coverage task's findings about a service page or the services page, as [`page`] describes
/// them, on the `committed` tree or the worktree.
fn page_findings(task: &Task<'_>, committed: bool) -> Vec<Defect> {
    let found = match task.findings(committed) {
        Ok(found) if !found.is_empty() && !found.iter().any(|line| names_a_file(line)) => {
            return vec![defect("operations-check", found.join("\n"))];
        }
        Ok(found) => found
            .into_iter()
            .filter(|line| about_a_page(line))
            .collect(),
        Err(error) => return vec![defect("operations-check", error)],
    };
    match task.carry_out(found) {
        Ok(found) => found
            .into_iter()
            .map(|line| defect("operations-check", line))
            .collect(),
        Err(error) => vec![defect("operations-check", error)],
    }
}

/// Whether an output line is a finding about a file, which it names first as a repository path.
fn names_a_file(line: &str) -> bool {
    line.split_whitespace()
        .next()
        .is_some_and(|file| file.contains('/'))
}

/// Whether a finding is about a service page or the services page, which it names first.
fn about_a_page(finding: &str) -> bool {
    finding.split_whitespace().next().is_some_and(|file| {
        file == "docs/services.md"
            || (file.starts_with("docs/services/") && file.ends_with("/README.md"))
    })
}

/// The task's remedy that refreshes the snapshot.
const REFRESH: &str = "`cargo xtask coverage --refresh`";

/// The task's remedy that writes the operations tables.
const WRITE: &str = "`cargo xtask coverage`";

/// The task's finding for an operation without a test, after its file and line, as the task's
/// source formats it.
const MISSING_MARKER: &str = "names the operation {op}, but no test has a `{MARKER} {} {op}` marker. Mark the HTTP test that sends it.";

/// What starts the comment by which a test names an operation it covers.
const MARKER: &str = "// covers:";

/// What a mode of the task may change: nothing for `--check`, and `docs/services` and
/// `docs/services.md` for the write modes. Only `--refresh`, which reads the pinned
/// specifications, may use the network.
fn access(flag: Option<&str>) -> Access {
    match flag {
        Some("--check") => Access::default(),
        Some("--refresh") => Access {
            writes: WRITES.map(str::to_owned).to_vec(),
            network: true,
            committed: false,
        },
        _ => Access {
            writes: WRITES.map(str::to_owned).to_vec(),
            network: false,
            committed: false,
        },
    }
}

/// `cargo xtask coverage` in the repository at `root`, with the host's cargo or in one
/// provisioned build image that every mode the check runs shares, which is removed when dropped.
struct Task<'a> {
    root: &'a Path,
    image: Option<(Cargo, factory_build_image::Build)>,
    /// The operations that need no covering test yet.
    waiting: &'a [(String, String)],
    admission: Option<factory_build_image::EngineAdmission>,
}

impl<'a> Task<'a> {
    fn new(root: &'a Path, place: Place) -> Result<Self, String> {
        let (image, admission) = match place {
            Place::Host => (None, None),
            Place::Image => {
                let admission = factory_build_image::EngineAdmission::acquire()?;
                let image = match admission.build_image(root, None, false) {
                    Ok(image) => image,
                    Err(error) => {
                        return admission
                            .finish(Err(format!("cannot provision the build image: {error}")));
                    }
                };
                (Some(image), Some(admission))
            }
        };
        Ok(Self {
            root,
            image,
            waiting: &[],
            admission,
        })
    }

    /// What `run` gives, after it runs again when it `passed` with a reuse scope's build cache
    /// volume: the second time the volume is empty and the check's own, and that result decides.
    fn settle<T>(
        &mut self,
        run: impl Fn(&Self) -> T,
        passed: impl Fn(&T) -> bool,
    ) -> Result<T, String> {
        loop {
            let result = run(self);
            if !passed(&result) {
                return Ok(result);
            }
            let Some((cargo, build)) = &mut self.image else {
                return Ok(result);
            };
            match build.fresh(cargo)? {
                Some(fresh) => *cargo = fresh,
                None => return Ok(result),
            }
        }
    }

    /// Removes the build image's resources, then releases the engine slot.
    fn finish<T>(self, result: Result<T, String>) -> Result<T, String> {
        drop(self.image);
        match self.admission {
            Some(admission) => admission.finish(result),
            None => result,
        }
    }

    /// A `cargo` command in the repository, with the host's cargo or in the image with `access`.
    fn cargo(&self, access: &Access) -> Result<Command, String> {
        let mut command = match &self.image {
            None => {
                let mut command = Command::new("cargo");
                // Cargo's own log would otherwise come before the task's findings.
                command.env_remove("CARGO_LOG");
                // The task builds in the repository's own target folder, not in one the caller
                // set.
                command.env_remove("CARGO_TARGET_DIR");
                command
            }
            Some((cargo, _)) => cargo.with(access)?,
        };
        command.current_dir(self.root);
        Ok(command)
    }

    /// Records `command` as what `task` runs, in the image's provisioning log and on standard
    /// error, when it runs in the image.
    fn show(&self, task: &str, command: &Command) {
        if let Some((_, build)) = &self.image {
            // Built from the program and arguments, because a command's debug form on Unix
            // starts with its working folder.
            let words: Vec<String> = std::iter::once(command.get_program())
                .chain(command.get_args())
                .map(|word| format!("{:?}", word.to_string_lossy()))
                .collect();
            let line = format!("{task} runs: {}", words.join(" "));
            let _ = writeln!(io::stderr(), "{line}");
            build.note(&line);
        }
    }

    /// A `cargo` command for the task with `flag`, with the access that mode has in the image,
    /// which the image's provisioning log and standard error record.
    fn command(&self, quiet: bool, flag: Option<&str>) -> Result<Command, String> {
        self.coverage(quiet, flag, &access(flag))
    }

    /// A `cargo` command for the task with `flag` and `access`.
    fn coverage(
        &self,
        quiet: bool,
        flag: Option<&str>,
        access: &Access,
    ) -> Result<Command, String> {
        let mut command = self.cargo(access)?;
        if quiet {
            command.arg("--quiet");
        }
        command.args(["--locked", "xtask", "coverage"]).args(flag);
        self.show("The coverage task", &command);
        Ok(command)
    }

    /// A `content-lint` defect with what `cargo xtask lint-content` printed when it fails. In
    /// the build image it runs in the image's clone of the committed `HEAD`, with no part of the
    /// worktree mounted, so it checks what the build committed; with the host's cargo it runs in
    /// the worktree.
    fn lint(&self) -> Option<Defect> {
        let mut command = match self.cargo(&Access {
            committed: true,
            ..Access::default()
        }) {
            Ok(command) => command,
            Err(error) => return Some(defect("content-lint", error)),
        };
        command.args(["--quiet", "--locked", "xtask", "lint-content"]);
        self.show("The content lint", &command);
        let output = match command.stdin(Stdio::null()).output() {
            Ok(output) => output,
            Err(error) => {
                return Some(defect(
                    "content-lint",
                    format!("cannot run `cargo xtask lint-content`: {error}"),
                ));
            }
        };
        if output.status.success() {
            return None;
        }
        // The task prints its findings to standard output and their count to standard error. A
        // repair task keeps the end, so the findings follow standard error.
        let text = [&output.stderr, &output.stdout]
            .map(|bytes| String::from_utf8_lossy(bytes).trim().to_owned())
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        Some(defect(
            "content-lint",
            if text.is_empty() {
                format!(
                    "`cargo xtask lint-content` failed with {} and printed nothing",
                    output.status
                )
            } else {
                text
            },
        ))
    }

    /// A `package-failed` defect with what [`PACKAGE`] printed when it fails. In the build image
    /// it runs in the image's clone of the committed `HEAD`, with no part of the worktree mounted
    /// and no network, so it builds and tests what the build committed; with the host's cargo it
    /// runs in the worktree.
    fn package(&self) -> Option<Defect> {
        let mut command = match self.cargo(&Access {
            committed: true,
            ..Access::default()
        }) {
            Ok(command) => command,
            Err(error) => return Some(defect("package-failed", error)),
        };
        command.args(PACKAGE);
        self.show("The package build", &command);
        let shown = "`cargo test --workspace --locked`";
        let output = match command.stdin(Stdio::null()).output() {
            Ok(output) => output,
            Err(error) => {
                return Some(defect(
                    "package-failed",
                    format!("cannot run {shown}: {error}"),
                ));
            }
        };
        if output.status.success() {
            return None;
        }
        // A test's failure goes to standard output. A compiler error, and why a test process
        // died, such as an abort, go to standard error. A repair task keeps the end, so standard
        // output follows cargo's compile log, and the last lines of standard error follow
        // standard output.
        let [stdout, stderr] = [&output.stdout, &output.stderr]
            .map(|bytes| String::from_utf8_lossy(bytes).trim().to_owned());
        let cause = match stderr.rmatch_indices('\n').nth(CAUSE_LINES - 1) {
            _ if stdout.is_empty() => "",
            Some((index, _)) => &stderr[index + 1..],
            None => &stderr,
        };
        let text = [stderr.as_str(), &stdout, cause]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        Some(defect(
            "package-failed",
            if text.is_empty() {
                format!("{shown} failed with {} and printed nothing", output.status)
            } else {
                format!("{shown} failed with {}:\n{text}", output.status)
            },
        ))
    }

    /// The findings that `cargo xtask coverage --check` prints, one per line, or why it couldn't
    /// run. With `committed`, the build image runs it in its clone of the committed `HEAD`, as it
    /// runs the content lint, so a table that [`Task::carry_out`] corrected in the worktree stays
    /// a finding until it's committed. With the host's cargo it runs in the worktree.
    fn findings(&self, committed: bool) -> Result<Vec<String>, String> {
        let access = Access {
            committed,
            ..access(Some("--check"))
        };
        let output = self
            .coverage(true, Some("--check"), &access)?
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("cannot run `cargo xtask coverage --check`: {error}"))?;
        if output.status.success() {
            return Ok(Vec::new());
        }
        let text = printed(&output.stdout, &output.stderr);
        if text.is_empty() {
            return Err(format!(
                "`cargo xtask coverage --check` failed with {} and printed nothing",
                output.status
            ));
        }
        Ok(due(lines(&text), self.waiting))
    }

    /// `found` after the check carries out, in the build image, each remedy the findings name:
    /// `cargo xtask coverage --refresh`, then `cargo xtask coverage` to write the tables from
    /// the refreshed snapshot, or only the latter. Each finding with a remedy then says the check
    /// left the change in the worktree for the build to commit. With the host's cargo, the
    /// findings keep the task's own remedies.
    fn carry_out(&self, found: Vec<String>) -> Result<Vec<String>, String> {
        if self.image.is_none() {
            return Ok(found);
        }
        let refresh = found.iter().any(|line| line.contains(REFRESH));
        let write = refresh || found.iter().any(|line| line.contains(WRITE));
        let modes: &[Option<&str>] = match (refresh, write) {
            (true, _) => &[Some("--refresh"), None],
            (false, true) => &[None],
            (false, false) => &[],
        };
        for flag in modes {
            let shown = flag.map_or_else(|| WRITE.to_owned(), |_| REFRESH.to_owned());
            // Quietly, so cargo's own progress lines don't read as findings.
            let output = self
                .command(true, *flag)?
                .stdin(Stdio::null())
                .output()
                .map_err(|error| format!("cannot run {shown}: {error}"))?;
            if !output.status.success() {
                let text = printed(&output.stdout, &output.stderr);
                // The task writes no table while a waiting operation has no test.
                let found = lines(&text);
                if found.is_empty() || !due(found, self.waiting).is_empty() {
                    return Err(format!(
                        "the check ran {shown} in the build image to carry out a finding's remedy, and it failed with {}: {text}",
                        output.status
                    ));
                }
            }
        }
        Ok(found.into_iter().map(|line| carried(&line)).collect())
    }
}

/// The lines of `text` that say something.
fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `found` without what only the `waiting` operations cause: no covering test, and so a stale
/// table, which the task won't write meanwhile. The build commit's task can be older than this
/// check, so the check reads its findings rather than asking it to skip them.
fn due(mut found: Vec<String>, waiting: &[(String, String)]) -> Vec<String> {
    let count = found.len();
    found.retain(|line| {
        !waiting.iter().any(|(short, operation)| {
            let missing = MISSING_MARKER
                .replace("{op}", operation)
                .replace("{MARKER}", MARKER)
                .replace("{}", short);
            line.ends_with(&missing)
        })
    });
    if found.len() < count {
        found.retain(|line| {
            !(line.contains(" has a stale ") && line.ends_with("Run `cargo xtask coverage`."))
        });
    }
    found
}

/// The text a task printed: its standard error, or its standard output when it printed no error.
fn printed(stdout: &[u8], stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    if stderr.trim().is_empty() {
        String::from_utf8_lossy(stdout).trim().to_owned()
    } else {
        stderr.trim().to_owned()
    }
}

/// `finding` with its remedy, which the check carried out in the build image, replaced by what
/// the build does next.
fn carried(finding: &str) -> String {
    let done = |task: &str| {
        format!(
            "The check ran {task} in the build image, which left its changes under `docs/services` and in `docs/services.md` in the worktree; commit them."
        )
    };
    for (sentence, task) in [
        (format!("Run {REFRESH}."), REFRESH),
        (format!("Run {WRITE}."), WRITE),
    ] {
        if finding.contains(&sentence) {
            return finding.replace(&sentence, &done(task));
        }
    }
    if finding.contains(REFRESH) {
        return format!("{finding} {}", done(REFRESH));
    }
    finding.to_owned()
}

/// Runs `cargo xtask coverage` with `flag`, `--check`, `--refresh`, or none to write the tables,
/// in the repository that holds the working directory, in the build image unless
/// `DOUBLE_PROMPTS_HOST_CARGO=1` opts out, which is an error alongside
/// `DOUBLE_PROMPTS_BUILD_IMAGE=1`. The write modes may change only `docs/services` and
/// `docs/services.md`, and only `--refresh`, which reads the pinned specifications, reaches the
/// network. A task that passes with a reuse scope's build cache runs again from an empty one, so it
/// prints its output twice. Returns the task's exit status.
pub(crate) fn coverage(flag: Option<&str>) -> Result<ExitCode, String> {
    let mut task = Task::new(Path::new("."), place(BUILD_IMAGE)?)?;
    let run = |task: &Task<'_>| {
        task.command(false, flag)?
            .stdin(Stdio::null())
            .status()
            .map_err(|error| format!("cannot run `cargo xtask coverage`: {error}"))
    };
    let status = task
        .settle(run, |status| status.as_ref().is_ok_and(ExitStatus::success))
        .and_then(|status| status);
    let cargo_status = status.as_ref().ok().copied();
    let status = task.finish(status).map_err(|error| match cargo_status {
        Some(status) if !status.success() => {
            format!("cargo xtask coverage exited with {status}\n{error}")
        }
        _ => error,
    })?;
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::from(2),
    })
}

#[cfg(test)]
mod tests {
    use super::{MARKER, MISSING_MARKER, due};

    #[test]
    fn only_what_a_waiting_operation_causes_is_dropped() {
        let missing = |operation: &str| {
            format!(
                "crates/arm/src/lib.rs:1 names the operation {operation}, but no test has a `// covers: arm {operation}` marker. Mark the HTTP test that sends it."
            )
        };
        let stale = "docs/services.md has a stale coverage table. Run `cargo xtask coverage`.";
        let found = vec![
            missing("Groups_Get"),
            missing("Groups_List"),
            stale.to_owned(),
        ];
        let waiting = [("arm".to_owned(), "Groups_Get".to_owned())];

        assert_eq!(due(found, &waiting), [missing("Groups_List")]);
        assert_eq!(due(vec![stale.to_owned()], &waiting), [stale]);
    }

    /// Rewording the task's finding would leave the check failing for a waiting operation.
    #[test]
    fn the_dropped_finding_is_worded_as_the_task_words_it() {
        let check = include_str!("../../../../xtask/src/coverage/check.rs");
        let sources = include_str!("../../../../xtask/src/coverage/sources.rs");

        assert!(check.contains(&format!("\"{{}}:{{}} {MISSING_MARKER}\"")));
        assert!(sources.contains(&format!("const MARKER: &str = \"{MARKER}\";")));
    }
}
