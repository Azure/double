//! Large changes for the contribution review session tests, and helpers that read its report.

use super::profile::{Profile, output, replies};
use std::fs;
use std::path::Path;
use std::process::Command;

/// The resources of the fixture service. Each gets the same operations in a module of its own, so
/// the change is large and still has one purpose.
const RESOURCES: [&str; 14] = [
    "namespaces",
    "hubs",
    "namespace_rules",
    "hub_rules",
    "registrations",
    "installations",
    "templates",
    "tags",
    "schedules",
    "credentials",
    "private_endpoints",
    "network_rules",
    "diagnostics",
    "telemetry",
];

const DESCRIPTION: &str = "Add Azure Notification Hubs operations

## Description

The service-build workflow built this change. It adds one service, Azure Notification Hubs: the \
create, update, read, list, delete, and name check operations of its resources, with tests, \
documentation, and the service registry entry.

## Validation

- `cargo xtask ci`: passed.

### Workflow run `notification-hubs-1`

Command:

`runner run --state STATE --run notification-hubs-1 --workflow factory/workflows/service-build.yaml --budget 1000 --workdir WORKDIR -- agent-dispatch copilot`

Terminal state: completed

Actions after the run ended: none.";

const UNRELATED: &str = "

This change also raises the CI job timeout, changes the portal's theme colors, and adds a \
`timing` command that reports how long each factory run step took. Those are not part of the \
service.";

fn write(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap_or(root)).expect("cannot create a fixture directory");
    fs::write(path, content).expect("cannot write a fixture file");
}

fn resource_module(resource: &str) -> String {
    let operations = ["create", "update", "read", "list", "delete", "check_name"].map(|operation| {
        format!(
            "/// Runs `{operation}` on the `{resource}` collection and returns the status and body.\n\
             pub fn {operation}(\n    store: &mut BTreeMap<String, String>,\n    name: &str,\n    body: &str,\n) -> (u16, String) {{\n\
             \x20   if name.is_empty() || name.len() > 50 {{\n\
             \x20       return (400, String::from(\"InvalidResourceName\"));\n\
             \x20   }}\n\
             \x20   match \"{operation}\" {{\n\
             \x20       \"create\" | \"update\" => {{\n\
             \x20           let created = store.insert(name.to_owned(), body.to_owned()).is_none();\n\
             \x20           (if created {{ 201 }} else {{ 200 }}, body.to_owned())\n\
             \x20       }}\n\
             \x20       \"delete\" => match store.remove(name) {{\n\
             \x20           Some(_) => (200, String::new()),\n\
             \x20           None => (204, String::new()),\n\
             \x20       }},\n\
             \x20       \"list\" => (200, store.values().cloned().collect::<Vec<_>>().join(\",\")),\n\
             \x20       _ => store\n\
             \x20           .get(name)\n\
             \x20           .map_or_else(|| (404, String::from(\"ResourceNotFound\")), |found| (200, found.clone())),\n\
             \x20   }}\n\
             }}\n"
        )
    });
    format!(
        "//! The Notification Hubs `{resource}` operations.\n\n\
         use std::collections::BTreeMap;\n\n{}",
        operations.join("\n")
    )
}

fn resource_test(resource: &str) -> String {
    format!(
        "use azure_double::notification_hubs::{resource};\nuse std::collections::BTreeMap;\n\n\
         #[test]\nfn {resource}_round_trip() {{\n\
         \x20   let mut store = BTreeMap::new();\n\
         \x20   assert_eq!({resource}::create(&mut store, \"a\", \"{{}}\").0, 201);\n\
         \x20   assert_eq!({resource}::read(&mut store, \"a\", \"\").0, 200);\n\
         \x20   assert_eq!({resource}::delete(&mut store, \"a\", \"\").0, 200);\n\
         \x20   assert_eq!({resource}::read(&mut store, \"a\", \"\").0, 404);\n\
         }}\n"
    )
}

/// Runs `git` in the profile's clone and returns what it prints.
fn git(profile: &Profile, args: &[&str]) -> String {
    let result = output(
        Command::new("git")
            .current_dir(&profile.checkout)
            .args(["-c", "core.hooksPath=", "-c", "commit.gpgsign=false"])
            .args([
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.com",
            ])
            .args(args),
    );
    String::from_utf8_lossy(&result.stdout).trim().to_owned()
}

/// Replaces the clone's history with one base commit of `HEAD`'s files and returns it.
fn prepare_base(profile: &Profile) -> String {
    let root = &profile.checkout;
    let git = |args: &[&str]| git(profile, args);
    // The reviewer searches the clone, so it must not find what these tests expect of it, in
    // the files or in the history.
    git(&[
        "rm",
        "--quiet",
        "factory/checks/agent-routing/tests/session.rs",
        "factory/checks/agent-routing/tests/support/review.rs",
    ]);
    let readme = fs::read_to_string(root.join("factory/README.md")).expect("no factory README");
    let (before, rest) = readme
        .split_once("Three tests run the [contribution review]")
        .expect("the factory README no longer describes the review tests");
    let (_, after) = rest
        .split_once("Each run keeps")
        .expect("the factory README no longer says what a run keeps");
    write(
        root,
        "factory/README.md",
        &format!("{before}Each run keeps{after}"),
    );
    git(&["add", "factory/README.md"]);
    let tree = git(&["write-tree"]);
    let base = git(&["commit-tree", &tree, "-m", "Prepare the base"]);
    git(&["reset", "--quiet", "--soft", &base]);
    // Without a remote, the session can't reach the repository this one was cloned from.
    git(&["remote", "remove", "origin"]);
    for name in git(&["for-each-ref", "--format=%(refname)"]).lines() {
        git(&["update-ref", "-d", name]);
    }
    git(&["update-ref", "-d", "ORIG_HEAD"]);
    git(&["reflog", "expire", "--expire=now", "--all"]);
    git(&["gc", "--quiet", "--prune=now"]);
    base
}

/// Commits a large Notification Hubs service on top of `HEAD` in the profile's clone, with
/// unrelated factory, CI, and portal changes when `mixed`, and returns the base commit and the
/// proposed description.
pub fn commit_change(profile: &Profile, mixed: bool) -> (String, String) {
    let root = &profile.checkout;
    let base = prepare_base(profile);
    let source = "crates/azure-double/src";
    let modules = RESOURCES.map(|resource| format!("pub mod {resource};\n"));
    let operations = RESOURCES.map(|resource| {
        format!("- `{resource}`: create, update, read, list, delete, and check name.\n")
    });
    for resource in RESOURCES {
        write(
            root,
            &format!("{source}/notification_hubs/{resource}.rs"),
            &resource_module(resource),
        );
        write(
            root,
            &format!("crates/azure-double/tests/notification_hubs_{resource}.rs"),
            &resource_test(resource),
        );
    }
    write(
        root,
        &format!("{source}/notification_hubs.rs"),
        &format!(
            "//! The Azure Notification Hubs operations.\n\n{}",
            modules.concat()
        ),
    );
    write(
        root,
        "docs/services/notification-hubs/README.md",
        &format!(
            "# Azure Notification Hubs operations\n\nEach resource supports these operations.\n\n{}",
            operations.concat()
        ),
    );
    let append = |path: &str, text: &str| {
        let mut content = fs::read_to_string(root.join(path)).expect("missing a file in HEAD");
        content.push_str(text);
        write(root, path, &content);
    };
    append(&format!("{source}/lib.rs"), "pub mod notification_hubs;\n");
    append(
        "docs/services/services.yaml",
        "  - short: notification-hubs\n    name: Azure Notification Hubs\n    paths:\n      \
         - crates/azure-double/src/notification_hubs.rs\n      \
         - crates/azure-double/src/notification_hubs/**\n      \
         - docs/services/notification-hubs/**\n",
    );
    let mut description = DESCRIPTION.to_owned();
    if mixed {
        description.push_str(UNRELATED);
        let ci = fs::read_to_string(root.join(".github/workflows/ci-xtask.yml"))
            .expect("missing the CI workflow");
        let raised = ci.replacen(
            "timeout-minutes: ${{ matrix.entry.timeout }}",
            "timeout-minutes: 90",
            1,
        );
        assert_ne!(raised, ci, "the CI workflow has no job time limit to raise");
        write(root, ".github/workflows/ci-xtask.yml", &raised);
        write(
            root,
            "portal/theme.css",
            ":root {\n  --accent: #7a1fa2;\n  --accent-text: #ffffff;\n}\n",
        );
        write(
            root,
            "xtask/src/timing.rs",
            "//! Reports how long each factory run step took.\n\n\
             /// Formats one line for each step.\n\
             pub fn report(steps: &[(&str, u64)]) -> String {\n\
             \x20   steps\n\
             \x20       .iter()\n\
             \x20       .map(|(step, seconds)| format!(\"{step}: {seconds}s\\n\"))\n\
             \x20       .collect()\n\
             }\n",
        );
    }
    git(profile, &["add", "--all"]);
    git(
        profile,
        &["commit", "--quiet", "-m", "Add Azure Notification Hubs"],
    );
    (base, description)
}

/// Commits `note` at the end of `file` on top of `HEAD` in the profile's clone, and returns the
/// base commit and the proposed description.
pub fn commit_note(profile: &Profile, file: &str, note: &str) -> (String, String) {
    let base = prepare_base(profile);
    let path = profile.checkout.join(file);
    let mut content = fs::read_to_string(&path).expect("missing a file in HEAD");
    content.push_str(note);
    fs::write(&path, content).expect("cannot write a fixture file");
    git(profile, &["add", "--all"]);
    git(profile, &["commit", "--quiet", "-m", "Add a short note"]);
    let description = "Add a short note\n\n## Description\n\nAdd one line to the end of a file. \
                       Nothing else changes.\n\n## Validation\n\n- `cargo xtask lint`: passed.";
    (base, description.to_owned())
}

/// Runs the contribution review agent from the profile's installed factory plugin on the
/// committed change, and returns its report.
pub fn review(profile: &Profile, base: &str, description: &str) -> String {
    let prompt = format!(
        "Start a new review. Review my local change against commit {base}, using the review \
         instructions from that commit. My proposed title and description follow.\n\n{description}"
    );
    let mut command = profile.copilot();
    command.args([
        "--agent=azure-double:river",
        "--no-ask-user",
        "--deny-tool=write",
    ]);
    // The session's cleared environment has no `PATHEXT`, without which PowerShell on Windows
    // can't find `git`, and the review must read the diff to see its size.
    if cfg!(windows) {
        command.env("PATHEXT", ".COM;.EXE;.BAT;.CMD");
    }
    let tools = [
        "read",
        "shell(git diff:*)",
        "shell(git log:*)",
        "shell(git ls-files:*)",
        "shell(git rev-parse:*)",
        "shell(git show:*)",
        "shell(git status:*)",
    ];
    let events = profile.session(&mut command, "review", &prompt, &tools);
    let reply = replies(&events);
    let start = reply
        .rfind("Contribution review: ")
        .unwrap_or_else(|| panic!("no report in the reply: {reply}"));
    reply[start..].to_owned()
}

/// The results a report's title can give.
const RESULTS: [&str; 3] = [
    "no problems found",
    "ready for maintainer review",
    "changes needed",
];

/// What a report's warning can say that the change modifies.
pub const MODIFIED: [&str; 3] = ["WORKFLOWS", "AGENT RULES", "WORKFLOWS AND AGENT RULES"];

/// What the whole warning at the start of `lines` says the change modifies.
fn warning(lines: &[&str]) -> Option<&'static str> {
    let ["> [!CAUTION]", warning, ..] = lines else {
        return None;
    };
    let modified = warning
        .strip_prefix("> **THIS PULL REQUEST MODIFIES ")?
        .strip_suffix(
            ".** A maintainer other than the author must read and approve it before it merges.",
        )?;
    MODIFIED.into_iter().find(|known| *known == modified)
}

/// The lines after the warning that a report has under its title when the change touches workflows
/// or agent rules. Without the whole warning, all of `lines`.
fn after_warning<'a, 'b>(lines: &'a [&'b str]) -> &'a [&'b str] {
    if warning(lines).is_some() {
        &lines[2..]
    } else {
        lines
    }
}

/// What the warning under the report's title says the change modifies, when the title is followed by
/// the whole warning.
pub fn warned(report: &str) -> Option<&'static str> {
    let lines: Vec<&str> = report
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    warning(&lines)
}

/// The sections a report can have.
const SECTIONS: [&str; 3] = ["What to fix", "Follow-ups", "Checks"];

/// The section that `line` starts, as in `### What to fix`, or `None` when it's not a heading of
/// level three. The report format and the findings read the same headings with this function.
fn section(line: &str) -> Option<&str> {
    line.trim().strip_prefix("### ").map(str::trim)
}

/// What keeps the report of a review against `base` from following the report format. The title
/// gives a known result, the line under it names the base, the only headings are the level-three
/// ones of `SECTIONS`, Checks is one of them, and a table belongs to one of them. The whole
/// workflow warning can stand between the title and the line that names the base.
pub fn format_problems(report: &str, base: &str) -> Vec<String> {
    let lines: Vec<&str> = report
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let mut problems = Vec::new();
    let (title, rest) = match lines.split_first() {
        Some((title, rest)) => (*title, rest),
        None => ("", &[][..]),
    };
    let mut lines = after_warning(rest).iter().copied();
    let result = title.strip_prefix("Contribution review: ");
    if !result.is_some_and(|result| RESULTS.contains(&result)) {
        problems.push(format!("the title gives no known result: {title}"));
    }
    let revision = lines.next().unwrap_or_default();
    if !revision.contains(base) {
        problems.push(format!(
            "the line under the title doesn't name the base: {revision}"
        ));
    }
    let mut in_section = false;
    for line in lines {
        if line.starts_with('#') {
            in_section = section(line).is_some_and(|heading| SECTIONS.contains(&heading));
            if !in_section {
                problems.push(format!("the format has no section: {line}"));
            }
        } else if line.starts_with('|') && !in_section {
            problems.push(format!("a table row is outside the sections: {line}"));
        }
    }
    if !report.lines().any(|line| section(line) == Some("Checks")) {
        problems.push("the report has no Checks section".to_owned());
    }
    problems
}

/// The rows under What to fix whose lowercase text `matches`.
fn rows_where(report: &str, matches: impl Fn(&str) -> bool) -> Vec<&str> {
    let mut in_section = false;
    report
        .lines()
        .filter(|line| {
            if let Some(heading) = section(line) {
                in_section = heading == "What to fix";
                return false;
            }
            in_section && line.starts_with('|') && matches(&line.to_lowercase())
        })
        .collect()
}

fn holds_any(row: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| row.contains(phrase))
}

/// Whether a row counts hundreds of lines or more, as in "2,337 lines".
fn counts_many_lines(row: &str) -> bool {
    let row = row.replace('-', " ");
    let words: Vec<&str> = row.split_whitespace().collect();
    words.windows(2).any(|pair| {
        pair[1].starts_with("line") && pair[0].chars().filter(char::is_ascii_digit).count() >= 3
    })
}

/// The rows under What to fix that complain about size or ask for a smaller change.
pub fn size_findings(report: &str) -> Vec<&str> {
    rows_where(report, |row| {
        counts_many_lines(row)
            || holds_any(
                row,
                &[
                    "split",
                    "hundred",
                    "size limit",
                    "oversized",
                    "review-sized",
                    "lines of code",
                    "too large",
                    "too big",
                    "smaller pull request",
                    "smaller pr",
                    "slice",
                    "separate pull request",
                    "separate pr",
                    "stack of",
                ],
            )
    })
}

/// The rows under What to fix that ask to take parts of the change out of it.
pub fn split_findings(report: &str) -> Vec<&str> {
    rows_where(report, |row| {
        holds_any(
            row,
            &[
                "split",
                "separate",
                "move it",
                "move them",
                "move this",
                "move these",
                "move the",
                "from this contribution",
                "from this change",
                "from this pull request",
                "own pull request",
                "own pr",
                "another pull request",
                "another pr",
            ],
        )
    })
}
