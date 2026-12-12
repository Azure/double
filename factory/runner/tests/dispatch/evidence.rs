//! A run's evidence: the commands that started it, resumed it, and changed its inputs or budget,
//! the state it ended in, and each action taken after it ended, with the commit that action
//! produced.
use crate::run::kill_during_build;
use crate::support::{BUILD, PLAN, Scratch, commit_all, start_args, text};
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
    let narrowing = scratch.line("evidence", "act", &flags(&recovery));
    let supplied = scratch.line("evidence", "supply", &["--input", "scope=scope.txt"]);
    let resumed = scratch.run_line("evidence", &[]);
    let noting = scratch.line("evidence", "act", &flags(&addition));
    let status = scratch.status("evidence");
    let at = stamps(&status, before, file_clock(&scratch));
    assert_eq!(
        status["invocations"],
        json!([
            { "command": started, "at": at[0] },
            { "command": narrowing, "at": at[1], "changed": { "acted": { "action": 1 } } },
            {
                "command": supplied,
                "at": at[2],
                "changed": { "input": { "name": "scope", "from": 1, "to": 2 } },
            },
            { "command": resumed, "at": at[3] },
            { "command": noting, "at": at[4], "changed": { "acted": { "action": 2 } } },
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
    assert_eq!(
        scratch.ok("evidence", "summary", &[]),
        evidence_summary(&at, &narrowed, &noted)
    );
}

/// The summary `summary_lists_commands_state_and_actions` expects, with each command's time from
/// `at` and the two actions' commits. It shows the runner by name and the scratch root, the
/// runner's home directory there, as `~`. The record keeps the exact command lines.
fn evidence_summary(at: &[String], narrowed: &str, noted: &str) -> String {
    let (sep, stand_in) = (MAIN_SEPARATOR, env::current_exe().unwrap());
    let dispatch = format!("-- {} stand-in ~{sep}script.json", stand_in.display());
    let started = format!(
        "runner run --state ~{sep}state --run evidence --workflow flow.yaml --budget 20 --input scope=scope.txt {dispatch}"
    );
    let supplied =
        format!("runner supply --state ~{sep}state --run evidence --input scope=scope.txt");
    let resumed = format!("runner run --state ~{sep}state --run evidence {dispatch}");
    let act = format!("runner act --state ~{sep}state --run evidence");
    let narrowing = format!(
        "{act} --by Operator --action \"Narrowed the scope to gadgets\" --reason \"The plan step used all its attempts\" --commit HEAD"
    );
    let noting = format!(
        "{act} --by Reviewer --action \"Added a note on regional rules\" --reason \"The workflow has no step for regional rules\" --commit {}",
        &noted[..12]
    );
    let (t0, t1, t2, t3, t4) = (&at[0], &at[1], &at[2], &at[3], &at[4]);
    format!(
        "### Workflow run `evidence`

Commands, in the order they ran:

1. Started the run at {t0}:
   `{started}`
2. Recorded action 1 at {t1}:
   `{narrowing}`
3. Changed input `scope` from version 1 to version 2 at {t2}:
   `{supplied}`
4. Resumed the run at {t3}:
   `{resumed}`
5. Recorded action 2 at {t4}:
   `{noting}`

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
    )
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
    let dispatch = format!("-- {} stand-in ~{sep}script.json", stand_in.display());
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

/// `next`, `submit`, and `act` are recorded like the commands that start, resume, and change a
/// run: `next` as resuming it, `submit` with the attempt it ended and the spending it reported,
/// and `act` with the number of the action it added. The summary lists each one.
pub(crate) fn next_submit_and_act_are_recorded() {
    let scratch = Scratch::new("manual");
    let before = file_clock(&scratch);
    commit_all(&scratch.work, "Add the flow");
    scratch.ok("manual", "start", &start_args("20"));
    let next = scratch.line("manual", "next", &[]);
    let mut submitted = Vec::new();
    for (step, output, spent) in [("plan", PLAN, "2"), ("build", BUILD, "4")] {
        let order: Value = serde_json::from_str(&scratch.ok("manual", "next", &[])).unwrap();
        assert_eq!(order["step"], step, "{order}");
        let file = scratch.root.join(format!("{step}-output.json"));
        fs::write(&file, output).unwrap();
        let rest = [
            "--step",
            step,
            "--output",
            file.to_str().unwrap(),
            "--spent",
            spent,
        ];
        let verdict = scratch.ok("manual", "submit", &rest);
        assert_eq!(verdict, format!("step `{step}` passed its check\n"));
        submitted.push(scratch.line("manual", "submit", &rest));
    }
    let done = scratch.ok("manual", "next", &[]);
    assert_eq!(done, "run `manual` is complete\n");
    let action = [
        ("--by", "Operator"),
        ("--action", "Added a service note"),
        ("--reason", "The flow has no step for notes"),
        ("--commit", "HEAD"),
    ];
    scratch.ok("manual", "act", &flags(&action));

    let status = scratch.status("manual");
    let at = stamps(&status, before, file_clock(&scratch));
    let submit = |step: &str, spent: u64| json!({ "submitted": { "step": step, "attempt": 1, "spent": spent } });
    assert_eq!(
        status["invocations"],
        json!([
            { "command": scratch.line("manual", "start", &start_args("20")), "at": at[0] },
            { "command": next, "at": at[1] },
            { "command": submitted[0], "at": at[2], "changed": submit("plan", 2) },
            { "command": next, "at": at[3] },
            { "command": submitted[1], "at": at[4], "changed": submit("build", 4) },
            { "command": next, "at": at[5] },
            {
                "command": scratch.line("manual", "act", &flags(&action)),
                "at": at[6],
                "changed": { "acted": { "action": 1 } },
            },
        ])
    );
    let summary = scratch.ok("manual", "summary", &[]);
    for listed in [
        "2. Resumed the run at",
        "3. Submitted attempt 1 of step `plan`, reporting 2 units at",
        "5. Submitted attempt 1 of step `build`, reporting 4 units at",
        "6. Resumed the run at",
        "7. Recorded action 1 at",
    ] {
        assert!(summary.contains(listed), "{summary}");
    }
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
