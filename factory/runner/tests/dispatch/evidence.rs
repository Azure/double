//! A run's evidence: the commands that started and resumed it, the state it ended in, and each
//! action taken after it ended, with the commit that action produced.
use crate::run::kill_during_build;
use crate::support::{BUILD, FLOW, PLAN, Scratch, commit_all, git_command, start_args, text};
use serde_json::json;
use std::{env, fs};

/// A command line as the summary shows it: arguments with spaces are quoted, and the arguments
/// after the dispatch program are counted, not shown.
fn shown(line: &[String]) -> String {
    let split = line.iter().position(|arg| arg == "--").unwrap();
    let mut parts: Vec<String> = line[..=split + 1]
        .iter()
        .map(|arg| {
            if arg.contains(' ') {
                format!("\"{arg}\"")
            } else {
                arg.clone()
            }
        })
        .collect();
    parts.push(format!("({} arguments not shown)", line.len() - split - 2));
    parts.join(" ")
}

/// A run that fails, gets a recovery commit, and then completes keeps the exact command that
/// started it and the one that resumed it, and each action after it ended in order, tied to a
/// full commit ID. The summary shows all three.
pub(crate) fn summary_lists_commands_state_and_actions() {
    let scratch = Scratch::new("evidence");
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
    let resumed = scratch.run_line("evidence", &[]);
    let status = scratch.status("evidence");
    assert_eq!(
        status["invocations"],
        json!([{ "command": started }, { "command": resumed }])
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

    let expected = format!(
        "### Workflow run `evidence`

Started with:

```text
{}
```

Resumed with:

```text
{}
```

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
",
        shown(&started),
        shown(&resumed),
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
