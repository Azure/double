//! A run's evidence: the commands that started it, resumed it, and changed its inputs or budget,
//! the state it ended in, and each action taken after it ended, with the commit that action
//! produced.
use crate::run::kill_during_build;
use crate::support::{
    BUILD, CLOCK, FLOW, PLAN, Scratch, commit_all, git_command, start_args, text,
};
use serde_json::{Value, json};
use std::fs;

/// The times the tests give the runner's clock, one for each recorded command.
const TIMES: [&str; 7] = [
    "2026-01-05T09:00:00Z",
    "2026-01-05T09:20:00Z",
    "2026-01-05T09:25:00Z",
    "2026-01-05T09:30:00Z",
    "2026-01-05T10:00:00Z",
    "2026-01-05T10:05:00Z",
    "2026-01-05T10:10:00Z",
];

/// A run that fails, gets a recovery commit, and then completes keeps the exact command that
/// started it, the one that changed its input, and the one that resumed it, and each action
/// after it ended in order, tied to a full commit ID. The summary shows all three.
pub(crate) fn summary_lists_commands_state_and_actions() {
    let scratch = Scratch::new("evidence");
    scratch.answers(&json!({
        "plan": [{ "exit": 1 }, { "exit": 1 }, { "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    commit_all(&scratch.work, "Add the flow");
    scratch.clock(TIMES[0]);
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
    scratch.clock(TIMES[1]);
    scratch.ok("evidence", "act", &flags(&recovery));
    scratch.clock(TIMES[2]);
    scratch.ok("evidence", "supply", &["--input", "scope=scope.txt"]);
    scratch.clock(TIMES[3]);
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
    scratch.clock(TIMES[4]);
    scratch.ok("evidence", "act", &flags(&addition));

    let started = scratch.run_line("evidence", &start_args("20"));
    let narrowing = scratch.line("evidence", "act", &flags(&recovery));
    let supplied = scratch.line("evidence", "supply", &["--input", "scope=scope.txt"]);
    let resumed = scratch.run_line("evidence", &[]);
    let noting = scratch.line("evidence", "act", &flags(&addition));
    let status = scratch.status("evidence");
    let at = TIMES;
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
/// `at` and the two actions' commits. It shows the runner by name, the state directory as
/// `STATE`, and the stand-in dispatch program as `<path>`, followed by a count of the arguments
/// it was given, which the summary doesn't show. The record keeps the exact command lines.
fn evidence_summary(at: &[&str], narrowed: &str, noted: &str) -> String {
    let dispatch = "-- <path> (2 arguments not shown)";
    let started = format!(
        "runner run --state STATE --run evidence --workflow flow.yaml --budget 20 --input scope=scope.txt {dispatch}"
    );
    let supplied = "runner supply --state STATE --run evidence --input scope=scope.txt";
    let resumed = format!("runner run --state STATE --run evidence {dispatch}");
    let act = "runner act --state STATE --run evidence";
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
/// run completed or was blocked, stopped over budget, or blocked. An interrupted run says that
/// running the runner again continues it, which the next `run` then does.
pub(crate) fn summary_names_each_terminal_state() {
    let scratch = Scratch::new("states");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true }, { "output": BUILD, "spent": 4 }],
    }));
    kill_during_build(&scratch, "states", "10");
    let summary = scratch.ok("states", "summary", &[]);
    let interrupted = "Terminal state: interrupted at step `build`. The runner stopped with \
                       that step's work pending, and the run continues from that step when the \
                       runner runs it again.";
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
    let shown = "--input scope=scope.txt -- <path> (4 arguments not shown)`";
    assert!(summary.contains(shown), "{summary}");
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
    crate::executable::write_executable(
        &hook,
        &format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    );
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

    let (before, versions) = (scratch.status("acted"), scratch.versions("acted"));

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
    assert_eq!(text(&out.stdout), "");

    let out = scratch.invoke("acted", "act", &flags(&action[..3]));
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    let blank = [("--reason", " "), ("--commit", "HEAD")];
    let out = scratch.invoke("acted", "act", &flags(&[&action[..2], &blank].concat()));
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "");
    let after = scratch.status("acted");
    assert_eq!(after["actions"], json!([]));
    assert_eq!(after, before);
    assert_eq!(scratch.versions("acted"), versions);
}

/// `act --supersedes` keeps the full ID of each earlier recorded commit the new one replaces,
/// and the summary lists them. It refuses a commit no earlier action recorded, and one that
/// would make a replacement lead back to what it replaces. A refusal changes nothing.
pub(crate) fn action_supersedes_recorded_commits() {
    let scratch = Scratch::new("supersedes");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let first = commit_all(&scratch.work, "Add the flow");
    let out = scratch.start("replaced", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let commit = |name: &str| {
        fs::write(scratch.work.join(name), "text\n").unwrap();
        commit_all(&scratch.work, name)
    };
    let (second, third, fourth) = (commit("one.md"), commit("two.md"), commit("three.md"));
    let action = |commit: &str, supersedes: &[&str]| {
        let mut args = flags(&[
            ("--by", "Operator"),
            ("--action", "Committed"),
            ("--reason", "Review"),
            ("--commit", commit),
        ]);
        for replaced in supersedes {
            args.extend(["--supersedes", *replaced]);
        }
        scratch.invoke("replaced", "act", &args)
    };
    let refused = |commit: &str, supersedes: &str, why: &str| {
        let before = scratch.status("replaced");
        let out = action(commit, &[supersedes]);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
        assert!(text(&out.stderr).contains(why), "{}", text(&out.stderr));
        assert_eq!(scratch.status("replaced"), before);
    };
    let unrecorded = "no earlier action recorded";
    refused(&second, &first, unrecorded);
    for (commit, supersedes) in [(&first, vec![]), (&second, vec![&first[..12]])] {
        let out = action(commit, &supersedes);
        assert!(out.status.success(), "{}", text(&out.stderr));
    }
    refused(&third, &fourth, unrecorded);
    let cycle = "would lead back to it";
    refused(&second, &second, cycle);
    refused(&first, &second, cycle);
    let out = action(&third, &[&first, &second]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    refused(&first, &third, cycle);

    let actions = &scratch.status("replaced")["actions"];
    assert_eq!(actions[0].get("supersedes"), None);
    assert_eq!(actions[1]["supersedes"], json!([first]));
    assert_eq!(actions[2]["supersedes"], json!([first, second]));
    let summary = scratch.ok("replaced", "summary", &[]);
    let listed = format!("   - Supersedes: {first}, {second}\n   - Commit: {third}");
    assert!(summary.contains(&listed), "{summary}");
    let unchanged = format!("   - Why: Review\n   - Commit: {first}\n");
    assert!(summary.contains(&unchanged), "{summary}");
}

/// A replacement of a replacement can't lead back to the first commit, a commit named twice is
/// recorded once, and a commit an earlier action recorded can be named by its full ID after Git
/// has pruned it.
pub(crate) fn action_supersedes_chains_and_pruned_commits() {
    let scratch = Scratch::new("supersedes-chain");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    commit_all(&scratch.work, "Add the flow");
    let out = scratch.start("chain", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let commit = |name: &str| {
        fs::write(scratch.work.join(name), "text\n").unwrap();
        commit_all(&scratch.work, name)
    };
    let action = |commit: &str, supersedes: &[&str]| {
        let mut args = flags(&[
            ("--by", "Operator"),
            ("--action", "Committed"),
            ("--reason", "Review"),
            ("--commit", commit),
        ]);
        for replaced in supersedes {
            args.extend(["--supersedes", *replaced]);
        }
        scratch.invoke("chain", "act", &args)
    };
    let recorded = |commit: &str, supersedes: &[&str]| {
        let out = action(commit, supersedes);
        assert!(out.status.success(), "{}", text(&out.stderr));
    };
    let (first, second, third) = (commit("one.md"), commit("two.md"), commit("three.md"));
    recorded(&first, &[]);
    recorded(&second, &[&first, &first]);
    recorded(&third, &[&second]);
    let out = action(&first, &[&third]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("would lead back to it"), "{stderr}");

    let pruned = commit("four.md");
    recorded(&pruned, &[]);
    let git = |args: &[&str]| git_command(&scratch.work).args(args).output().unwrap();
    for args in [
        &["reset", "--quiet", "--hard", "HEAD~1"][..],
        &["update-ref", "-d", "ORIG_HEAD"],
        &["reflog", "expire", "--expire=now", "--all"],
        &["gc", "--quiet", "--prune=now"],
    ] {
        let out = git(args);
        assert!(out.status.success(), "{}", text(&out.stderr));
    }
    assert!(!git(&["cat-file", "-e", &pruned]).status.success());
    recorded(&commit("five.md"), &[&pruned]);

    let actions = &scratch.status("chain")["actions"];
    assert_eq!(actions.as_array().unwrap().len(), 5);
    assert_eq!(actions[1]["supersedes"], json!([first]));
    assert_eq!(actions[2]["supersedes"], json!([second]));
    assert_eq!(actions[4]["supersedes"], json!([pruned]));
}

/// `supply` and `authorize` change a run from outside it, so the record keeps each one with the
/// exact command, what it changed, and when it ran, in order with the commands that started and
/// resumed the run. The summary lists them all. A rejected command changes nothing and isn't
/// listed.
pub(crate) fn supply_and_authorize_are_recorded() {
    let scratch = Scratch::new("inputs");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }, { "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let opened = ["--workflow", "flow.yaml", "--budget", "5"];
    scratch.clock(TIMES[0]);
    let out = scratch.launch("inputs", &opened);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let first = ["--input", "scope=scope.txt"];
    scratch.clock(TIMES[1]);
    assert_eq!(
        scratch.ok("inputs", "supply", &first),
        "input `scope` changed\n"
    );
    scratch.clock(TIMES[2]);
    let out = scratch.resume("inputs");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    scratch.clock(TIMES[3]);
    scratch.ok("inputs", "authorize", &["--amount", "15"]);
    fs::write(scratch.work.join("scope2.txt"), "gadgets\n").unwrap();
    let second = ["--input", "scope=scope2.txt"];
    scratch.clock(TIMES[4]);
    assert_eq!(
        scratch.ok("inputs", "supply", &second),
        "input `scope` changed\n"
    );
    scratch.clock(TIMES[5]);
    let same = scratch.ok("inputs", "supply", &second);
    assert_eq!(same, "input `scope` is unchanged\n");
    let out = scratch.invoke("inputs", "supply", &["--input", "nope=scope2.txt"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    scratch.clock(TIMES[6]);
    let out = scratch.resume("inputs");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let status = scratch.status("inputs");
    let at = TIMES;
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

    let base = "--state STATE --run inputs";
    let dispatch = "-- <path> (2 arguments not shown)";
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

/// `next` that fails before it dispatches anything changes nothing, so the record doesn't keep
/// it as a resumption.
pub(crate) fn next_that_fails_is_not_recorded() {
    let scratch = Scratch::new("failing");
    commit_all(&scratch.work, "Add the flow");
    scratch.ok("failing", "start", &start_args("20"));
    let template = scratch.work.join("factory/prompts/flow/plan.md");
    fs::create_dir_all(&template).unwrap();
    let (before, versions) = (scratch.status("failing"), scratch.versions("failing"));

    let out = scratch.invoke("failing", "next", &[]);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("cannot read the prompt"), "{stderr}");
    assert_eq!(scratch.status("failing"), before);
    assert_eq!(scratch.versions("failing"), versions);
}

/// `next`, `submit`, and `act` are recorded like the commands that start, resume, and change a
/// run: `next` as resuming it, `submit` with the attempt it ended and the spending it reported,
/// and `act` with the number of the action it added. The summary lists each one.
pub(crate) fn next_submit_and_act_are_recorded() {
    let scratch = Scratch::new("manual");
    commit_all(&scratch.work, "Add the flow");
    scratch.clock(TIMES[0]);
    scratch.ok("manual", "start", &start_args("20"));
    let next = scratch.line("manual", "next", &[]);
    let mut submitted = Vec::new();
    let steps = [("plan", PLAN, "2"), ("build", BUILD, "4")];
    for (index, (step, output, spent)) in steps.into_iter().enumerate() {
        scratch.clock(TIMES[1 + 2 * index]);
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
        scratch.clock(TIMES[2 + 2 * index]);
        let verdict = scratch.ok("manual", "submit", &rest);
        assert_eq!(verdict, format!("step `{step}` passed its check\n"));
        submitted.push(scratch.line("manual", "submit", &rest));
    }
    scratch.clock(TIMES[5]);
    let done = scratch.ok("manual", "next", &[]);
    assert_eq!(done, "run `manual` is complete\n");
    let action = [
        ("--by", "Operator"),
        ("--action", "Added a service note"),
        ("--reason", "The flow has no step for notes"),
        ("--commit", "HEAD"),
    ];
    scratch.clock(TIMES[6]);
    let acted: Value = serde_json::from_str(&scratch.ok("manual", "act", &flags(&action))).unwrap();
    let recorded = &scratch.status("manual")["actions"][0];
    assert_eq!(acted, json!({ "action": recorded }));
    assert_eq!(acted["action"]["by"], "Operator", "{acted}");
    assert_eq!(acted["action"]["after"], "completed", "{acted}");
    assert_eq!(
        acted["action"]["commit"].as_str().map(str::len),
        Some(40),
        "{acted}"
    );

    let status = scratch.status("manual");
    let at = TIMES;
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

/// A command the runner refuses changes nothing: `supply` with an unreadable clock keeps no file
/// of the new input and writes no record version.
pub(crate) fn supply_refused_for_the_clock_leaves_nothing_behind() {
    let scratch = Scratch::new("refused");
    let rest = [
        "--workflow",
        "flow.yaml",
        "--budget",
        "20",
        "--input",
        "scope=scope.txt",
        "--stop-before",
        "plan",
    ];
    let out = scratch.launch_forwarding("refused", &rest, &[]);
    assert_eq!(out.status.code(), Some(4), "{}", text(&out.stderr));
    let kept = scratch
        .state
        .join("runs")
        .join("refused")
        .join("inputs")
        .join("scope");
    let files = || {
        let mut names: Vec<_> = fs::read_dir(&kept)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let (versions, before) = (scratch.versions("refused"), files());

    fs::write(scratch.work.join("scope.txt"), "a changed scope\n").unwrap();
    scratch.clock("not a time");
    let out = scratch.invoke("refused", "supply", &["--input", "scope=scope.txt"]);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(CLOCK), "{stderr}");
    assert_eq!(scratch.versions("refused"), versions);
    assert_eq!(files(), before);
}

/// The runner records the time `FACTORY_RUNNER_CLOCK` gives. A value that isn't a UTC time to
/// the second, in the form the record keeps, is refused before the run exists, so the run ID
/// stays free for a corrected command.
pub(crate) fn malformed_clock_is_refused() {
    let scratch = Scratch::new("clock");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    for wrong in [
        "2026-01-05 09:00:00",
        "2026-02-30T00:00:00Z",
        "2026-01-05T09:00:00+01:00",
    ] {
        scratch.clock(wrong);
        let out = scratch.start("clocked", "20");
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(CLOCK) && stderr.contains(wrong), "{stderr}");
    }
    scratch.clock(TIMES[0]);
    let out = scratch.start("clocked", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("clocked");
    assert_eq!(status["invocations"][0]["at"], TIMES[0], "{status:#}");
}
