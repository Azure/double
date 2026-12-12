//! A run's evidence: the commands that started it, resumed it, and changed its inputs or budget,
//! the state it ended in, and each action taken after it ended, with the commit that action
//! produced.
use crate::run::kill_during_build;
use crate::support::{BUILD, FLOW, PLAN, Scratch, commit_all, git_command, start_args, text};
use serde_json::{Value, json};
use std::{env, fs, path::MAIN_SEPARATOR, time::UNIX_EPOCH};

/// A run that fails, gets a recovery commit, and then completes keeps the exact command that
/// started it, the one that changed its input, and the one that resumed it, and each action
/// after it ended in order, tied to a full commit ID. The summary shows all three.
pub(crate) fn summary_lists_commands_state_and_actions() {
    let scratch = Scratch::new("evidence");
    let before = file_clock(&scratch);
    scratch.answers(&json!({
        "plan": [{ "exit": 1 }, { "exit": 1 }, { "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    commit_all(&scratch.work, "Add the flow");
    let out = scratch.start("evidence", "20");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let summary = scratch.ok("evidence", "summary", &[]);
    let failed = "Terminal state: failed at step `plan` (`attempts`).";
    assert!(summary.contains(failed), "{summary}");

    fs::write(scratch.work.join("scope.txt"), "gadgets\n").unwrap();
    let narrowed = commit_all(&scratch.work, "Narrow the scope");
    let recovery = [
        ("--by", "Operator"),
        ("--action", "Narrowed the scope to gadgets"),
        ("--reason", "The plan step used all its attempts"),
        ("--commit", "HEAD"),
    ];
    scratch.ok("evidence", "act", &flags(&recovery));
    scratch.ok("evidence", "supply", &["--input", "scope=scope.txt"]);
    let out = scratch.resume("evidence");
    assert!(out.status.success(), "{}", text(&out.stderr));

    fs::write(scratch.work.join("notes.md"), "Gadgets need a region.\n").unwrap();
    let noted = commit_all(&scratch.work, "Add a service note");
    let addition = [
        ("--by", "Reviewer"),
        ("--action", "Added a note on regional rules"),
        ("--reason", "The workflow has no step for regional rules"),
        ("--commit", &noted[..12]),
    ];
    scratch.ok("evidence", "act", &flags(&addition));

    let started = scratch.run_line("evidence", &start_args("20"));
    let supplied = scratch.line("evidence", "supply", &["--input", "scope=scope.txt"]);
    let resumed = scratch.run_line("evidence", &[]);
    let status = scratch.status("evidence");
    let at = stamps(&status, before, file_clock(&scratch));
    assert_eq!(
        status["invocations"],
        json!([
            { "command": started, "at": at[0] },
            {
                "command": supplied,
                "at": at[1],
                "changed": { "input": { "name": "scope", "from": 1, "to": 2 } },
            },
            { "command": resumed, "at": at[2] },
        ])
    );
    assert_eq!(
        status["actions"],
        json!([
            {
                "by": "Operator",
                "action": "Narrowed the scope to gadgets",
                "reason": "The plan step used all its attempts",
                "commit": narrowed,
                "after": "failed",
            },
            {
                "by": "Reviewer",
                "action": "Added a note on regional rules",
                "reason": "The workflow has no step for regional rules",
                "commit": noted,
                "after": "completed",
            },
        ])
    );

    // The summary shows the runner by name and the scratch root, the runner's home directory
    // here, as `~`. The record above keeps the exact command lines.
    let (sep, stand_in) = (MAIN_SEPARATOR, env::current_exe().unwrap());
    let dispatch = format!("-- {} (2 arguments not shown)", stand_in.display());
    let started = format!(
        "runner run --state ~{sep}state --run evidence --workflow flow.yaml --budget 20 --input scope=scope.txt {dispatch}"
    );
    let supplied =
        format!("runner supply --state ~{sep}state --run evidence --input scope=scope.txt");
    let resumed = format!("runner run --state ~{sep}state --run evidence {dispatch}");
    let (t0, t1, t2) = (&at[0], &at[1], &at[2]);
    let expected = format!(
        "### Workflow run `evidence`

Commands, in the order they ran:

1. Started the run at {t0}:
   `{started}`
2. Changed input `scope` from version 1 to version 2 at {t1}:
   `{supplied}`
3. Resumed the run at {t2}:
   `{resumed}`

Terminal state: completed.

Actions after the run ended:

1. Operator, after the run failed:
   - Action: Narrowed the scope to gadgets
   - Why: The plan step used all its attempts
   - Commit: {narrowed}
2. Reviewer, after the run completed:
   - Action: Added a note on regional rules
   - Why: The workflow has no step for regional rules
   - Commit: {noted}
"
    );
    assert_eq!(scratch.ok("evidence", "summary", &[]), expected);
}

fn flags<'a>(pairs: &[(&'a str, &'a str)]) -> Vec<&'a str> {
    pairs
        .iter()
        .flat_map(|(flag, value)| [*flag, *value])
        .collect()
}

/// The summary names the state a run ended in: interrupted when the runner stopped before the
/// run completed or was blocked, stopped over budget, or blocked.
pub(crate) fn summary_names_each_terminal_state() {
    let scratch = Scratch::new("states");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true }, { "output": BUILD, "spent": 4 }],
    }));
    kill_during_build(&scratch, "states", "10");
    let summary = scratch.ok("states", "summary", &[]);
    let interrupted = "Terminal state: interrupted at step `build`.";
    assert!(summary.contains(interrupted), "{summary}");
    assert!(
        summary.contains("Actions after the run ended: none."),
        "{summary}"
    );

    let out = scratch.resume("states");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let summary = scratch.ok("states", "summary", &[]);
    let over = "Terminal state: stopped over budget at step `build` (`spending`).";
    assert!(summary.contains(over), "{summary}");

    let out = scratch.launch("unsupplied", &["--workflow", "flow.yaml", "--budget", "5"]);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let summary = scratch.ok("unsupplied", "summary", &[]);
    let blocked = "Terminal state: blocked at step `plan` (`missing-input`).";
    assert!(summary.contains(blocked), "{summary}");
}

/// The summary goes into a public description, so it shows the dispatch program but not the
/// arguments forwarded to it, which can hold a token. It counts them instead.
pub(crate) fn summary_hides_forwarded_arguments() {
    let scratch = Scratch::new("forwarded");
    let out = scratch.launch_forwarding(
        "hidden",
        &start_args("20"),
        &["--token", "FICTIONAL-SECRET-123"],
    );
    assert!(out.status.code().is_some(), "{}", text(&out.stderr));
    let summary = scratch.ok("hidden", "summary", &[]);
    assert!(!summary.contains("FICTIONAL-SECRET"), "{summary}");
    assert!(!summary.contains("--token"), "{summary}");
    let shown = format!(
        "--input scope=scope.txt -- {} (4 arguments not shown)\n",
        env::current_exe().unwrap().display()
    );
    assert!(summary.contains(&shown), "{summary}");
}

/// A run that was started before it dispatched anything has no work in progress, so the summary
/// says it is not finished rather than interrupted, which is for pending work.
pub(crate) fn summary_names_a_run_that_has_not_finished() {
    let scratch = Scratch::new("unfinished");
    scratch.ok("fresh", "start", &start_args("20"));
    let summary = scratch.ok("fresh", "summary", &[]);
    let state = "Terminal state: not finished at step `plan`.";
    assert!(summary.contains(state), "{summary}");
    assert!(!summary.contains("interrupted"), "{summary}");
}

/// `FLOW` with a passing `build` routed to `blocked`; `record` is reached only when `build` fails.
fn gated() -> String {
    FLOW.replace(
        "success: record, failure: build",
        "success: blocked, failure: record",
    )
    .replace(
        "command: [git, hash-object, \"{input:build}\"]",
        "command: [git, hash-object, \"{input:scope}\"]",
    )
    .replace("inputs: [build]", "inputs: [scope]")
    .replace(
        "    transitions: { success: complete,",
        "    checks: [scenarios]\n    transitions: { success: complete,",
    )
}

/// A step whose check passed and whose success transition is `blocked` blocks the run; it didn't
/// fail. A step whose check failed and whose failure transition is `blocked` is a failed run.
pub(crate) fn summary_separates_a_blocked_pass_from_a_failure() {
    let scratch = Scratch::new("routes");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }, { "exit": 1 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let routes = [
        ("passes", gated(), "blocked at step `build`"),
        (
            "fails",
            FLOW.replace(
                "success: build, failure: plan",
                "success: build, failure: blocked",
            ),
            "failed at step `plan`",
        ),
    ];
    for (run, flow, state) in routes {
        assert_ne!(flow, FLOW);
        let workflow = format!("{run}.yaml");
        fs::write(scratch.work.join(&workflow), flow).unwrap();
        let rest = [
            "--workflow",
            &workflow,
            "--budget",
            "20",
            "--input",
            "scope=scope.txt",
        ];
        let out = scratch.launch(run, &rest);
        assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
        let summary = scratch.ok(run, "summary", &[]);
        let line = format!("Terminal state: {state} (`failure-transition`).");
        assert!(summary.contains(&line), "{summary}");
    }
}

/// The test repositories ignore the host's Git configuration and hooks: a global configuration
/// that points `core.hooksPath` at a `post-commit` hook doesn't run it.
pub(crate) fn test_git_ignores_host_configuration() {
    let scratch = Scratch::new("host-git");
    let home = scratch.root.join("host-home");
    let hooks = home.join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let marker = home.join("hook-ran");
    let hook = hooks.join("post-commit");
    fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    make_executable(&hook);
    let config = format!("[core]\n\thooksPath = {}\n", hooks.display());
    fs::write(home.join(".gitconfig"), config).unwrap();

    let host = |args: &[&str]| {
        let out = git_command(&scratch.work)
            .args(args)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_CONFIG_HOME", home.join("xdg"))
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
    };
    host(&["init", "--quiet"]);
    host(&[
        "commit",
        "--quiet",
        "--allow-empty",
        "--message",
        "A commit",
    ]);
    assert!(!marker.exists(), "the host's post-commit hook ran");
}

#[cfg(unix)]
fn make_executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn make_executable(_: &std::path::Path) {}
/// An action names a commit that exists in the run's working directory, and every part of it
/// is required. A rejected action leaves the record unchanged.
pub(crate) fn action_needs_a_commit_from_the_workdir() {
    let scratch = Scratch::new("actions");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    commit_all(&scratch.work, "Add the flow");
    let out = scratch.start("acted", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let unknown = "0123456789abcdef0123456789abcdef01234567";
    let action = [
        ("--by", "Operator"),
        ("--action", "Fixed a typo"),
        ("--reason", "It was wrong"),
        ("--commit", unknown),
    ];
    let out = scratch.invoke("acted", "act", &flags(&action));
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    assert!(text(&out.stderr).contains(unknown), "{}", text(&out.stderr));

    let out = scratch.invoke("acted", "act", &flags(&action[..3]));
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    let blank = [("--reason", " "), ("--commit", "HEAD")];
    let out = scratch.invoke("acted", "act", &flags(&[&action[..2], &blank].concat()));
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(scratch.status("acted")["actions"], json!([]));
}

/// `supply` and `authorize` change a run from outside it, so the record keeps each one with the
/// exact command, what it changed, and when it ran, in order with the commands that started and
/// resumed the run. The summary lists them all. A rejected command changes nothing and isn't
/// listed.
pub(crate) fn supply_and_authorize_are_recorded() {
    let scratch = Scratch::new("inputs");
    let before = file_clock(&scratch);
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }, { "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let opened = ["--workflow", "flow.yaml", "--budget", "5"];
    let out = scratch.launch("inputs", &opened);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let first = ["--input", "scope=scope.txt"];
    assert_eq!(
        scratch.ok("inputs", "supply", &first),
        "input `scope` changed\n"
    );
    let out = scratch.resume("inputs");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    scratch.ok("inputs", "authorize", &["--amount", "15"]);
    fs::write(scratch.work.join("scope2.txt"), "gadgets\n").unwrap();
    let second = ["--input", "scope=scope2.txt"];
    assert_eq!(
        scratch.ok("inputs", "supply", &second),
        "input `scope` changed\n"
    );
    let same = scratch.ok("inputs", "supply", &second);
    assert_eq!(same, "input `scope` is unchanged\n");
    let out = scratch.invoke("inputs", "supply", &["--input", "nope=scope2.txt"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let out = scratch.resume("inputs");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let status = scratch.status("inputs");
    let at = stamps(&status, before, file_clock(&scratch));
    let input = |from: Option<u32>, to: u32| {
        let mut change = json!({ "name": "scope", "to": to });
        if let Some(from) = from {
            change["from"] = json!(from);
        }
        json!({ "input": change })
    };
    let budget = json!({ "budget": { "from": 5, "to": 20 } });
    assert_eq!(
        status["invocations"],
        json!([
            { "command": scratch.run_line("inputs", &opened), "at": at[0] },
            {
                "command": scratch.line("inputs", "supply", &first),
                "at": at[1],
                "changed": input(None, 1),
            },
            { "command": scratch.run_line("inputs", &[]), "at": at[2] },
            {
                "command": scratch.line("inputs", "authorize", &["--amount", "15"]),
                "at": at[3],
                "changed": budget,
            },
            {
                "command": scratch.line("inputs", "supply", &second),
                "at": at[4],
                "changed": input(Some(1), 2),
            },
            {
                "command": scratch.line("inputs", "supply", &second),
                "at": at[5],
                "changed": input(Some(2), 2),
            },
            { "command": scratch.run_line("inputs", &[]), "at": at[6] },
        ])
    );

    let (sep, stand_in) = (MAIN_SEPARATOR, env::current_exe().unwrap());
    let base = format!("--state ~{sep}state --run inputs");
    let dispatch = format!("-- {} (2 arguments not shown)", stand_in.display());
    let expected = format!(
        "### Workflow run `inputs`

Commands, in the order they ran:

1. Started the run at {}:
   `runner run {base} --workflow flow.yaml --budget 5 {dispatch}`
2. Supplied input `scope` as version 1 at {}:
   `runner supply {base} --input scope=scope.txt`
3. Resumed the run at {}:
   `runner run {base} {dispatch}`
4. Raised the spending authorization from 5 to 20 units at {}:
   `runner authorize {base} --amount 15`
5. Changed input `scope` from version 1 to version 2 at {}:
   `runner supply {base} --input scope=scope2.txt`
6. Supplied input `scope` unchanged from version 2 at {}:
   `runner supply {base} --input scope=scope2.txt`
7. Resumed the run at {}:
   `runner run {base} {dispatch}`

Terminal state: completed.

Actions after the run ended: none.
",
        at[0], at[1], at[2], at[3], at[4], at[5], at[6]
    );
    assert_eq!(scratch.ok("inputs", "summary", &[]), expected);
}

/// Each invocation's time, checked: an RFC 3339 UTC time to the second, in order, and between
/// `before` and `after`, which the test reads from the file system rather than a clock.
fn stamps(status: &Value, before: u64, after: u64) -> Vec<String> {
    let invocations = &status["invocations"];
    let stamps: Vec<String> = invocations
        .as_array()
        .unwrap()
        .iter()
        .map(|invocation| match invocation["at"].as_str() {
            Some(at) => at.to_owned(),
            None => panic!("an invocation has no time: {invocations:#}"),
        })
        .collect();
    let seconds: Vec<u64> = stamps.iter().map(|stamp| seconds(stamp)).collect();
    assert!(seconds.is_sorted(), "{stamps:?}");
    assert!(
        seconds.iter().all(|&at| before <= at && at <= after + 1),
        "{stamps:?} isn't between {before} and {after}"
    );
    stamps
}

/// The seconds since the Unix epoch for a time such as `2026-12-12T05:00:01Z`, by Howard
/// Hinnant's `days_from_civil`.
fn seconds(stamp: &str) -> u64 {
    let shape = stamp.len() == 20
        && stamp.char_indices().all(|(at, c)| match at {
            4 | 7 => c == '-',
            10 => c == 'T',
            13 | 16 => c == ':',
            19 => c == 'Z',
            _ => c.is_ascii_digit(),
        });
    assert!(shape, "`{stamp}` isn't an RFC 3339 UTC time to the second");
    let part = |from: usize, to: usize| stamp[from..to].parse::<u64>().unwrap();
    let (month, day) = (part(5, 7), part(8, 10));
    let year = part(0, 4) - u64::from(month <= 2);
    let (era, of_era) = (year / 400, year % 400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    days * 86_400 + part(11, 13) * 3_600 + part(14, 16) * 60 + part(17, 19)
}

/// The file system's time now, in whole seconds since the Unix epoch. Each reading creates a new
/// file, because rewriting an empty file need not change its modification time.
fn file_clock(scratch: &Scratch) -> u64 {
    let mark = (0..1_000)
        .map(|reading| scratch.root.join(format!("clock-{reading}")))
        .find(|mark| !mark.exists())
        .expect("a test reads the file system's time fewer than 1000 times");
    fs::write(&mark, "reading").unwrap();
    let modified = fs::metadata(&mark).unwrap().modified().unwrap();
    modified.duration_since(UNIX_EPOCH).unwrap().as_secs()
}
