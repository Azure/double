//! `copilot-dispatch` turns a work order into one Copilot call and reports what it spent.
use crate::{
    stand_in::value,
    support::{PLAN, PLUGIN, Scratch, options, same, text},
};
use serde_json::json;
use std::{fs, path::Path};

/// The sentence the dispatch program adds after the prompt to say where the result goes.
const WRITE: &str = "Write the JSON object to this file, with nothing else in it: ";

/// Every `flag` value in `args`, in order.
fn values<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
        .collect()
}

/// The runner's agent step reaches Copilot as the plugin's agent, with the expanded prompt, a
/// spending limit, and access to its files; Copilot's usage comes back as the step's spending.
pub(crate) fn runs_the_step_agent_with_its_prompt() {
    let scratch = Scratch::new("agent");
    scratch.prompt("Plan the work for `{input:scope}`.\n\n## Output\n\nReturn one JSON object.\n");
    scratch.answer(&json!({ "output": PLAN, "nano": 25_000_000_000_u64 }));
    let extra = [
        "--credits-per-unit",
        "10",
        "--model",
        "stand-in",
        "--allow-all",
    ];
    let out = scratch.run("agent", &extra);
    assert!(out.status.success(), "{}", text(&out.stderr));

    let calls = scratch.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let args = &calls[0];
    assert_eq!(value(args, "--agent"), format!("{PLUGIN}:sage"));
    let plugin = Path::new(value(args, "--plugin-dir"));
    assert!(plugin.is_absolute(), "{}", plugin.display());
    assert!(same(plugin, &scratch.work.join("plugin")));

    let (body, last) = value(args, "-p").rsplit_once("\n\n").unwrap();
    let output = Path::new(last.strip_prefix(WRITE).unwrap());
    let scope = body.split('`').nth(1).unwrap();
    assert_eq!(fs::read_to_string(scope).unwrap(), "widgets\n");
    let expected = format!("Plan the work for `{scope}`.\n\n## Output\n\nReturn one JSON object.");
    assert_eq!(body, expected);

    let dir = output.parent().unwrap();
    let usage = Path::new(value(args, "--usage-output-file"));
    assert_eq!(usage.file_name().unwrap(), "usage.json");
    assert!(same(usage.parent().unwrap(), dir));
    let logs = Path::new(value(args, "--log-dir"));
    assert_eq!(logs.file_name().unwrap(), "copilot-logs");
    assert!(same(logs.parent().unwrap(), dir));
    assert_eq!(value(args, "--max-ai-credits"), "40");
    let added = values(args, "--add-dir");
    let parent = Path::new(scope).parent().unwrap();
    for needed in [dir, parent] {
        let found = added.iter().any(|path| same(Path::new(path), needed));
        assert!(found, "{} isn't in {added:?}", needed.display());
    }
    for flag in ["--no-ask-user", "-s"] {
        assert!(
            args.iter().any(|arg| arg == flag),
            "{flag} isn't in {args:?}"
        );
    }
    assert_eq!(
        args[args.len() - 3..],
        ["--model", "stand-in", "--allow-all"]
    );

    let status = scratch.status("agent");
    assert_eq!(status["status"], "complete");
    // 25 AI credits at 10 credits per unit is 2.5 units, rounded up.
    let budget = json!({ "authorized": 20, "spent": 3, "reserved": 0 });
    assert_eq!(status["budget"], budget);
}

/// Without a usage file, the dispatch program reports no spending, so the runner charges the
/// step's whole reservation rather than an invented amount.
pub(crate) fn missing_usage_charges_the_reservation() {
    let scratch = Scratch::new("usage");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "output": PLAN }));
    let out = scratch.run("usage", &["--credits-per-unit", "10"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.calls().len(), 1);
    let budget = json!({ "authorized": 20, "spent": 4, "reserved": 0 });
    assert_eq!(scratch.status("usage")["budget"], budget);
}

/// A failed Copilot call still spent credits. The dispatch program reports them on a line of
/// its own after the agent's reply, and exits with Copilot's exit code.
pub(crate) fn failed_copilot_still_reports_its_spending() {
    let scratch = Scratch::new("failed");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "nano": 1_500_000_000_u64, "exit": 3 }));
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options());
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "done.\n{\"spent\":2}\n"
    );
    assert_eq!(scratch.calls().len(), 1);
}

/// A step without a prompt template has no instructions to give an agent, so the dispatch
/// program refuses it without calling Copilot, and reports that nothing was spent.
pub(crate) fn step_without_a_prompt_is_refused() {
    let scratch = Scratch::new("prompt");
    scratch.answer(&json!({ "output": PLAN }));
    let out = scratch.dispatch(&scratch.order(None), &options());
    assert_eq!(out.status.code(), Some(2));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("step `plan` has no prompt"), "{stderr}");
    assert_eq!(text(&out.stdout), "{\"spent\":0}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}

/// A child workflow step is the runner's to start, not an agent's, so the dispatch program
/// refuses it without calling Copilot.
pub(crate) fn child_workflow_step_is_refused() {
    let scratch = Scratch::new("child");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let mut order = scratch.order(Some(&prompt));
    order["agent"] = json!(null);
    order["workflow"] = json!("child");
    let out = scratch.dispatch(&order, &options());
    assert_eq!(out.status.code(), Some(2));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("runs workflow `child`"), "{stderr}");
    assert_eq!(text(&out.stdout), "{\"spent\":0}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}

/// When Copilot can't be started, nothing was spent, and the error names the program.
pub(crate) fn missing_copilot_spends_nothing() {
    let scratch = Scratch::new("missing");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let absent = scratch.root.join("absent-copilot");
    let options = [
        "--copilot",
        absent.to_str().unwrap(),
        "--plugin-dir",
        "plugin",
    ]
    .map(str::to_owned);
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options);
    assert_eq!(out.status.code(), Some(2));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("cannot start"), "{stderr}");
    assert!(stderr.contains("absent-copilot"), "{stderr}");
    assert_eq!(text(&out.stdout), "{\"spent\":0}");
}

/// Copilot refuses a spending limit under 30 AI credits without doing any work. The dispatch
/// program refuses the order first, so the runner charges nothing for a call that never ran.
pub(crate) fn limit_under_copilot_minimum_is_refused() {
    let scratch = Scratch::new("minimum");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN }));
    let mut order = scratch.order(Some(&prompt));
    order["reserved"] = json!(5);
    let mut options = options();
    options.extend(["--credits-per-unit", "5"].map(str::to_owned));
    let out = scratch.dispatch(&order, &options);
    assert_eq!(out.status.code(), Some(2));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("25 AI credits"), "{stderr}");
    assert!(stderr.contains("at least 30"), "{stderr}");
    assert!(stderr.contains("--credits-per-unit 6"), "{stderr}");
    assert_eq!(text(&out.stdout), "{\"spent\":0}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}
