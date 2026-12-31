//! The agent of an order with `read_only` only reads and searches files: `agent-dispatch` sets
//! what limits it, and takes its result from its reply.
use crate::{
    dispatch::refusal,
    stand_in::{KNOWN, value},
    support::{PLAN, Scratch, options, program, same, text},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

/// Runs `agent-dispatch` on a `read_only` order whose agent replies with the plan, with `extra`
/// as the arguments for the agent program, after `change` changes the process.
fn read(
    test: &'static str,
    extra: &[&str],
    change: impl FnOnce(&Scratch, &mut Command),
) -> (Scratch, Output) {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN }));
    let mut order = scratch.order(Some(&prompt));
    order["read_only"] = json!(true);
    let mut options = options();
    options.extend(extra.iter().map(|arg| (*arg).to_owned()));
    let mut dispatch = scratch.dispatcher(&order, &options);
    change(&scratch, &mut dispatch);
    let out = dispatch.output().unwrap();
    (scratch, out)
}

/// The arguments of the one call the agent program got.
fn call(scratch: &Scratch, out: &Output) -> Vec<String> {
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let mut calls = scratch.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    calls.remove(0)
}

/// The agent is asked to end its reply with the result, gets no directory to write one in, and
/// its reply becomes the step's output.
pub(crate) fn a_readers_reply_is_the_output() {
    let (scratch, out) = read("reply", &[], |_, _| {});
    let args = call(&scratch, &out);
    let prompt = if program() == "claude" {
        scratch.sent()
    } else {
        value(&args, "-p").to_owned()
    };
    assert!(
        prompt.starts_with("Plan.\n\n") && prompt.contains("end your reply with the JSON object"),
        "{prompt}"
    );
    assert!(!prompt.contains("result.json"), "{prompt}");
    let order = scratch.root.join("order");
    assert!(!order.join("result").exists());
    let added: Vec<&str> = args
        .windows(2)
        .filter(|pair| pair[0] == "--add-dir")
        .map(|pair| pair[1].as_str())
        .collect();
    assert_eq!(added.len(), 1, "{added:?}");
    assert!(same(Path::new(added[0]), &scratch.work), "{added:?}");
    let output: Value =
        serde_json::from_slice(&fs::read(order.join("output.json")).unwrap()).unwrap();
    assert_eq!(output, serde_json::from_str::<Value>(PLAN).unwrap());
}

/// A step that only reads accepts the model and the effort for the agent program, in either
/// form, and nothing else, so no argument widens what its agent may use.
pub(crate) fn a_reader_accepts_only_a_model_and_an_effort() {
    let (scratch, out) = read(
        "choices",
        &["--effort", "high", "--model=stand-in"],
        |_, _| {},
    );
    let args = call(&scratch, &out);
    assert_eq!(value(&args, "--effort"), "high");
    assert!(args.iter().any(|arg| arg == "--model=stand-in"), "{args:?}");
    for (extra, named) in [
        (vec!["--allow-all"], "--allow-all"),
        (vec!["--allow-tool=write"], "--allow-tool=write"),
        (vec!["--effort", "high", "--add-dir", "/"], "--add-dir"),
        (vec!["--permission-mode", "auto"], "--permission-mode"),
        (vec!["--effort", "--allow-all"], "--effort"),
        (vec!["--effort"], "--effort"),
        (vec!["--reasoning-effort", "high"], "--reasoning-effort"),
    ] {
        let (scratch, out) = read("refused", &extra, |_, _| {});
        let reason = refusal(&out);
        assert!(
            reason.contains(&format!("remove `{named}`")) && reason.contains("step `plan`"),
            "{reason}"
        );
        assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
    }
}

/// `--supports` says that orders with `read_only` are supported, and refuses anything else, as a
/// dispatch program without the option does.
pub(crate) fn a_caller_can_ask_for_support_of_readers() {
    let ask = |feature: &str| {
        Command::new(env!("CARGO_BIN_EXE_agent-dispatch"))
            .args(["--supports", feature])
            .output()
            .unwrap()
    };
    let out = ask("read-only");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "read-only");
    let reason = refusal(&ask("another"));
    assert!(
        reason.contains("`--supports` isn't an agent program"),
        "{reason}"
    );
}

/// The agent program starts without the GitHub tokens of whoever starts the run.
pub(crate) fn a_reader_starts_without_github_tokens() {
    let tokens = [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
    ];
    let (scratch, out) = read("tokens", &[], |_, dispatch| {
        for token in tokens {
            dispatch.env(token, KNOWN);
        }
        dispatch.env("OTHER_SETTING", KNOWN);
    });
    call(&scratch, &out);
    let names = scratch.environment();
    for token in tokens {
        assert!(!names.contains_key(token), "{token}");
    }
    assert_eq!(names["OTHER_SETTING"], true);
}

/// Copilot gets only the tools that view and search, and a new, empty home beside the order in
/// place of the operator's, without the variables that change what it approves. What says how it
/// signs in stays.
pub(crate) fn copilot_reads_with_a_home_of_its_own() {
    let (scratch, out) = read("own-home", &[], |scratch, dispatch| {
        let stale = scratch.root.join("order").join("copilot-home");
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("config.json"), "{}").unwrap();
        dispatch
            .env("COPILOT_ALLOW_ALL", KNOWN)
            .env("COPILOT_GITHUB_TOKEN", KNOWN)
            .env("COPILOT_PROVIDER_BASE_URL", KNOWN);
    });
    let args = call(&scratch, &out);
    for option in [
        "--available-tools=view,grep,glob",
        "--disable-builtin-mcps",
        "--disallow-temp-dir",
    ] {
        assert!(args.iter().any(|arg| arg == option), "{option}: {args:?}");
    }
    let names = scratch.environment();
    let home = scratch.root.join("order").join("copilot-home");
    assert!(same(
        Path::new(names["COPILOT_HOME"].as_str().unwrap()),
        &home
    ));
    assert_eq!(fs::read_dir(&home).unwrap().count(), 0);
    assert_eq!(names["COPILOT_PLUGIN_DIR_ONLY"], "true");
    assert!(!names.contains_key("COPILOT_ALLOW_ALL"));
    assert_eq!(names["COPILOT_GITHUB_TOKEN"], true);
    assert_eq!(names["COPILOT_PROVIDER_BASE_URL"], true);
}

/// Claude Code gets the tools that read and search of those the definition grants, and denies
/// what would need an approval.
pub(crate) fn claude_reads_with_the_tools_that_read() {
    let (scratch, out) = read("reader-tools", &[], |_, _| {});
    let args = call(&scratch, &out);
    assert_eq!(value(&args, "--tools"), "Read,Grep");
    assert_eq!(value(&args, "--permission-mode"), "dontAsk");
    assert!(args.iter().any(|arg| arg == "--restricted"), "{args:?}");
    let system = fs::read_to_string(value(&args, "--append-system-prompt-file")).unwrap();
    assert!(system.contains("you change none"), "{system}");
    assert!(!system.contains("result file"), "{system}");

    // A definition from before definitions named tools grants tool groups.
    let (scratch, out) = read("reader-groups", &[], |scratch, _| {
        scratch.define(
            "---\ndescription: \"Plans.\"\ntools: [read, search, edit, shell]\n---\n\n# Sage\n",
        );
    });
    let args = call(&scratch, &out);
    assert_eq!(value(&args, "--tools"), "Read,Glob,Grep");
}

/// An agent whose definition grants no tool that reads or searches can't do a step that only
/// reads, so the order is refused.
pub(crate) fn claude_without_a_tool_that_reads_is_refused() {
    let (scratch, out) = read("no-reader", &[], |scratch, _| {
        scratch.define("---\ndescription: \"Plans.\"\ntools: [Bash]\n---\n\n# Sage\n");
    });
    let reason = refusal(&out);
    assert!(
        reason.contains("grants none of `Read`, `Glob`, and `Grep`"),
        "{reason}"
    );
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}
