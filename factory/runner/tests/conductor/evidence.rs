//! A run's evidence: the commands that started and resumed it, the state it ended in, and each
//! action taken after it ended, with the commit that action produced.
use crate::run::kill_during_build;
use crate::support::{BUILD, PLAN, Scratch, commit_all, start_args, text};
use serde_json::json;
use std::{env, fs, path::MAIN_SEPARATOR};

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

    // The summary shows the runner by name and the scratch root, the runner's home directory
    // here, as `~`. The record above keeps the exact command lines.
    let (sep, stand_in) = (MAIN_SEPARATOR, env::current_exe().unwrap());
    let dispatch = format!("-- {} stand-in ~{sep}script.json", stand_in.display());
    let started = format!(
        "runner run --state ~{sep}state --run evidence --workflow flow.yaml --budget 20 --input scope=scope.txt {dispatch}"
    );
    let resumed = format!("runner run --state ~{sep}state --run evidence {dispatch}");
    let expected = format!(
        "### Workflow run `evidence`

Started with:

```text
{started}
```

Resumed with:

```text
{resumed}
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
