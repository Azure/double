//! `agent-dispatch` turns a work order into one call to the agent program and reports what it
//! spent.
use crate::{
    stand_in::value,
    support::{PLAN, PLUGIN, Scratch, options, options_as_copilot, same, started_then_spent, text},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Output, Stdio},
};

/// The sentences the dispatch program adds after the prompt to say how to return the result, for
/// an attempt whose directory is `dir`.
fn reply(dir: &Path) -> String {
    format!(
        "When you finish, write the JSON object to the file `{}`, and end your reply with a \
         sentence that says you did. If you have no tool that writes a file, end your reply with \
         the JSON object instead, with nothing after it.",
        dir.join("result").join("result.json").display()
    )
}

/// Every `flag` value in `args`, in order.
fn values<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
        .collect()
}

/// A step has the permissions of whoever starts the run: the call carries no option that changes
/// them, unless the arguments for the agent program do.
pub(crate) fn permissions_are_the_launchers() {
    let scratch = Scratch::new("permissions");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN }));
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let calls = scratch.calls();
    for option in [
        "allow",
        "deny",
        "disallow",
        "permission",
        "yolo",
        "dangerously",
    ] {
        let flag = format!("--{option}");
        assert!(
            !calls[0].iter().any(|arg| arg.starts_with(&flag)),
            "{flag}: {calls:?}"
        );
    }
}

/// The runner's agent step reaches Copilot as the plugin's agent, with the expanded prompt, a
/// spending limit, and read access to its inputs. The JSON object that ends the agent's reply
/// becomes the step's output, and Copilot's usage comes back as the step's spending.
pub(crate) fn runs_the_step_agent_with_its_prompt() {
    let scratch = Scratch::new("agent");
    scratch.prompt("Plan the work for `{input:scope}`.\n\n## Output\n\nReturn one JSON object.\n");
    scratch.answer(&json!({ "output": PLAN, "nano": 25_000_000_000_u64 }));
    let extra = [
        "--cents-per-unit",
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
    let scope = body.split('`').nth(1).unwrap();
    assert_eq!(fs::read_to_string(scope).unwrap(), "widgets\n");
    let expected = format!("Plan the work for `{scope}`.\n\n## Output\n\nReturn one JSON object.");
    assert_eq!(body, expected);

    let usage = Path::new(value(args, "--usage-output-file"));
    assert_eq!(usage.file_name().unwrap(), "usage.json");
    let dir = usage.parent().unwrap();
    assert_eq!(dir.file_name().unwrap(), "1");
    assert_eq!(last, reply(dir));
    let logs = Path::new(value(args, "--log-dir"));
    assert_eq!(logs.file_name().unwrap(), "copilot-logs");
    assert!(same(logs.parent().unwrap(), dir));
    assert_eq!(value(args, "--max-ai-credits"), "40");
    // The agent reads its input's directory and writes its result in a directory of its own, and
    // doesn't need to reach the rest of the run's record.
    let added = values(args, "--add-dir");
    let parent = Path::new(scope).parent().unwrap();
    assert!(
        added.iter().any(|path| same(Path::new(path), parent)),
        "{} isn't in {added:?}",
        parent.display()
    );
    assert!(
        added
            .iter()
            .any(|path| same(Path::new(path), &dir.join("result"))),
        "{added:?}"
    );
    assert!(
        !added.iter().any(|path| same(Path::new(path), dir)),
        "{added:?}"
    );
    // Copilot 1.0.125 documents `--disable-client-telemetry` in `copilot --help`.
    for flag in ["--no-ask-user", "-s", "--disable-client-telemetry"] {
        assert!(
            args.iter().any(|arg| arg == flag),
            "{flag} isn't in {args:?}"
        );
    }
    assert_eq!(
        args[args.len() - 3..],
        ["--model", "stand-in", "--allow-all"]
    );

    // The step's check passes only if the output is exactly the object the agent returned.
    let status = scratch.status("agent");
    assert_eq!(status["status"], "complete");
    // 25 AI credits at 10 credits per unit is 2.5 units, rounded up.
    let budget = json!({ "authorized": 20, "spent": 3, "reserved": 0 });
    assert_eq!(status["budget"], budget);
}

/// Without `--cents-per-unit`, one unit of the runner's budget is 10 AI credits: a 4-unit
/// reservation lets Copilot spend 40, and 25 AI credits of usage is charged as 3 units.
pub(crate) fn a_unit_is_ten_ai_credits_by_default() {
    let scratch = Scratch::new("per-unit");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "output": PLAN, "nano": 25_000_000_000_u64 }));
    let out = scratch.run("per-unit", &["--model", "stand-in"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = scratch.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(value(&calls[0], "--max-ai-credits"), "40");
    let budget = json!({ "authorized": 20, "spent": 3, "reserved": 0 });
    assert_eq!(scratch.status("per-unit")["budget"], budget);
}

/// A repair task names the output its failed check rejected, and the prompt gives that file's
/// path. The check quotes only its findings, so what the rejected output says beyond them, such
/// as the repairs an evaluation wrote, reaches the agent only when it can read the file. The
/// agent gets the directory of each artifact a repair task names. It doesn't get the directory
/// of a step that no input or repair task names.
pub(crate) fn repair_artifacts_are_readable() {
    let scratch = Scratch::new("artifacts");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let steps = scratch.state.join("runs").join("solo").join("steps");
    let (rejected, unrelated) = (steps.join("check"), steps.join("publish"));
    for dir in [&rejected, &unrelated] {
        fs::create_dir_all(dir).unwrap();
    }
    let evaluation = rejected.join("1");
    fs::write(
        &evaluation,
        r#"{"repairs":[{"defect":"The list is unsorted."}]}"#,
    )
    .unwrap();
    scratch.answer(&json!({ "output": PLAN, "nano": 1_000_000_000_u64 }));
    let mut order = scratch.order(Some(&prompt));
    order["repairs"] = json!([{
        "step": "check",
        "attempt": 1,
        "expected": "every scenario passes",
        "actual": "check: scenario-failed: list-sorted: failed",
        "artifacts": [evaluation],
        "role": "Sage",
    }]);
    let out = scratch.dispatch(&order, &options());
    assert!(out.status.success(), "{}", text(&out.stderr));

    let calls = scratch.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let added = values(&calls[0], "--add-dir");
    assert!(
        added.iter().any(|path| same(Path::new(path), &rejected)),
        "{} isn't in {added:?}",
        rejected.display()
    );
    assert!(
        !added.iter().any(|path| same(Path::new(path), &unrelated)),
        "{added:?}"
    );
}

/// Windows limits a command line to 32,767 characters, and a step's prompt with its repair
/// tasks can be longer. A long prompt goes to a file in the attempt's directory, in a directory
/// the agent may read, and Copilot gets a short prompt that points to it. The dispatch report
/// names the file, so the attempt's record says where the prompt went.
pub(crate) fn long_prompt_goes_to_a_file() {
    let scratch = Scratch::new("long");
    let filler = "Keep every scenario's evidence. ".repeat(1_250);
    scratch.prompt(&format!(
        "Plan the work for `{{input:scope}}`.\n\n{filler}\n"
    ));
    scratch.answer(&json!({ "output": PLAN, "nano": 30_000_000_000_u64 }));
    let out = scratch.run("long", &["--cents-per-unit", "10"]);
    assert!(out.status.success(), "{}", text(&out.stderr));

    let calls = scratch.calls();
    assert_eq!(calls.len(), 1);
    let args = &calls[0];
    let given = value(args, "-p");
    assert!(
        given.len() < 1_000,
        "Copilot got {} characters",
        given.len()
    );
    let file = Path::new(given.split('`').nth(1).unwrap());
    let attempt = file.parent().unwrap().parent().unwrap();
    assert!(given.ends_with(&reply(attempt)), "{given}");
    let full = fs::read_to_string(file).unwrap();
    assert!(full.starts_with("Plan the work for `"), "{}", &full[..80]);
    assert!(full.contains(filler.trim_end()));
    assert!(full.ends_with(&format!("\n\n{}", reply(attempt))));
    // The agent reads the file through a directory it was given.
    assert_eq!(scratch.read(), full);

    let dir = Path::new(value(args, "--usage-output-file"))
        .parent()
        .unwrap();
    assert!(same(file.parent().unwrap().parent().unwrap(), dir));
    let added = values(args, "--add-dir");
    assert!(
        added
            .iter()
            .any(|path| same(Path::new(path), &dir.join("result"))),
        "{added:?}"
    );
    assert!(
        !added.iter().any(|path| same(Path::new(path), dir)),
        "{added:?}"
    );
    let report = fs::read_to_string(dir.join("stdout.log")).unwrap();
    let report: Value = serde_json::from_str(report.lines().last().unwrap()).unwrap();
    assert!(same(Path::new(report["prompt"].as_str().unwrap()), file));
    let status = scratch.status("long");
    assert_eq!(status["status"], "complete");
    // The attempt's result cites the file, relative to the state directory like its others.
    let cited = &status["results"][0]["prompt_file"];
    assert_eq!(
        cited, "runs/long/dispatch/plan/1/prompt/prompt.md",
        "{status}"
    );
    assert!(same(&scratch.state.join(cited.as_str().unwrap()), file));
}
/// Without a usage file, the dispatch program reports no spending, so the runner charges the
/// step's whole reservation rather than an invented amount.
pub(crate) fn missing_usage_charges_the_reservation() {
    let scratch = Scratch::new("usage");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "output": PLAN }));
    let out = scratch.run("usage", &["--cents-per-unit", "10"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.calls().len(), 1);
    let budget = json!({ "authorized": 20, "spent": 4, "reserved": 0 });
    assert_eq!(scratch.status("usage")["budget"], budget);
}

/// A failed Copilot call still spent credits. The dispatch program reports that it started
/// Copilot, before Copilot can spend anything, and then the credits, as its only standard
/// output. It keeps the agent's reply beside the work order and exits with Copilot's exit code.
pub(crate) fn failed_agent_program_still_reports_its_spending() {
    let scratch = Scratch::new("failed");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "nano": 15_000_000_000_u64, "exit": 3 }));
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options());
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(2));
    assert_eq!(scratch.reply(), "done.");
    assert_eq!(scratch.calls().len(), 1);
}

/// Copilot that rejects an argument and exits before it starts the session the call picked did
/// no work, so the call is charged nothing, however often it is repeated. A call whose session
/// has a record that lost its usage report may have spent, so it is charged the whole
/// reservation.
pub(crate) fn rejected_argument_charges_nothing_but_a_lost_report_charges_the_reservation() {
    let scratch = Scratch::new("rejected-argument");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({
        "reply": "error: unexpected argument '--bogus' found",
        "exit": 1,
    }));
    let out = scratch
        .dispatcher_on_path(&scratch.order(Some(&prompt)), &[])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(0));
    assert!(
        text(&out.stderr).contains("started no session"),
        "{}",
        text(&out.stderr)
    );

    let scratch = Scratch::new("lost-report");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let started = format!("{}\n", json!({ "type": "session.start", "data": {} }));
    scratch.answer(&json!({ "record": started, "exit": 1 }));
    let out = scratch
        .dispatcher_on_path(&scratch.order(Some(&prompt)), &[])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(30));
}

/// A `--program` wrapper may start Copilot with a Copilot home of its own, where the dispatch
/// program doesn't look, so a failed call without a usage report is charged the reservation,
/// whatever the wrapper is called.
pub(crate) fn wrapper_with_another_home_charges_the_reservation() {
    for (test, wrapper) in [("wrapper-home", false), ("wrapper-named-copilot", true)] {
        wrapper_in_another_home(test, wrapper);
    }
}

fn wrapper_in_another_home(test: &str, named_copilot: bool) {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let started = format!("{}\n", json!({ "type": "session.start", "data": {} }));
    let other = scratch.root.join("other-home");
    scratch.answer(&json!({ "record": started, "home": other, "exit": 1 }));
    let options = if named_copilot {
        options_as_copilot(&scratch.root.join("bin"))
    } else {
        options()
    };
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(other.join("session-state").is_dir());
    assert_eq!(text(&out.stdout), started_then_spent(30));
}

/// A failed call whose session directory vanished after the dispatch program read spending from
/// it may have spent, so it is charged the whole reservation, not nothing. The stand-in removes
/// the directory only once the dispatch program has reported positive spending.
pub(crate) fn vanished_session_that_recorded_spending_charges_the_reservation() {
    let scratch = Scratch::new("vanished-session");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let spent = json!({
        "type": "session.usage_record",
        "data": { "usage": { "copilotUsage": { "totalNanoAiu": 15_000_000_000_u64 } } },
    });
    let go = scratch.root.join("remove-now");
    scratch.answer(&json!({ "record": format!("{spent}\n"), "remove_after": go, "exit": 1 }));
    let mut dispatch = scratch
        .dispatcher_on_path(&scratch.order(Some(&prompt)), &[])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(dispatch.stdout.take().unwrap()).lines();
    let mut reported = Vec::new();
    // The stand-in gives up waiting after a minute, which ends the dispatch and this loop.
    for line in lines.by_ref() {
        let line = line.unwrap();
        let seen = serde_json::from_str::<Value>(&line)
            .is_ok_and(|report| report["spending"].as_u64().is_some_and(|units| units > 0));
        reported.push(line);
        if seen {
            break;
        }
    }
    fs::write(&go, "").unwrap();
    reported.extend(lines.map(Result::unwrap));
    let out = dispatch.wait_with_output().unwrap();
    let stdout = reported.join("\n");
    assert!(
        stdout.contains("\"spending\":2"),
        "{stdout}\n{}",
        text(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(
        stdout.lines().last(),
        Some(json!({ "spent": 30 }).to_string().as_str()),
        "{}",
        text(&out.stderr)
    );
}
/// An empty `COPILOT_HOME` is unset, as Copilot treats it, so the records are under `.copilot`
/// in the user's home, and a failed call whose session exists there is charged the reservation.
pub(crate) fn empty_copilot_home_finds_the_session_in_the_user_home() {
    let scratch = Scratch::new("empty-copilot-home");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let spent = json!({
        "type": "session.usage_record",
        "data": { "usage": { "copilotUsage": { "totalNanoAiu": 15_000_000_000_u64 } } },
    });
    scratch.answer(&json!({ "record": format!("{spent}\n"), "exit": 1 }));
    let user = scratch.root.join("user");
    fs::create_dir_all(&user).unwrap();
    let out = scratch
        .dispatcher_on_path(&scratch.order(Some(&prompt)), &[])
        .env("COPILOT_HOME", "")
        .env("USERPROFILE", &user)
        .env("HOME", &user)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    // The dispatch program also reports the record's 2 units if it polls before the stand-in
    // exits, so that line is there or not by timing.
    let plain = started_then_spent(30);
    let (started, spent) = plain.split_once('\n').unwrap();
    let progress = "{\"spending\":2}";
    let valid = [plain.clone(), [started, progress, spent].join("\n")];
    let stdout = text(&out.stdout);
    assert!(valid.contains(&stdout), "{stdout}");
    for wrong in [
        [progress, started, spent].join("\n"),
        [started, spent, progress].join("\n"),
        [started, progress, progress, spent].join("\n"),
    ] {
        assert!(!valid.contains(&wrong), "{wrong}");
    }
}

/// A failed call without a usage report whose arguments pick the session is charged the whole
/// reservation, because nothing shows where its record would be.
pub(crate) fn failed_call_in_a_chosen_session_charges_the_reservation() {
    let scratch = Scratch::new("chosen-session-failure");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "reply": "error", "exit": 1 }));
    let out = scratch
        .dispatcher_on_path(&scratch.order(Some(&prompt)), &["--resume"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(30));
}

/// A reply without a JSON object gives the step no output. The dispatch program
/// says so, still reports the call's spending, and exits with a failure.
pub(crate) fn reply_without_json_fails() {
    let scratch = Scratch::new("reply");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "nano": 1_000_000_000_u64 }));
    let order = scratch.order(Some(&prompt));
    let out = scratch.dispatch(&order, &options());
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("reply has no JSON object"), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
}

/// The runner trusts the dispatch program's standard output, so the agent's reply stays out of
/// it. A reply that claims the call spent nothing, or never started, changes nothing: without a
/// usage report, the dispatch program reports the whole reservation.
pub(crate) fn agent_reply_stays_out_of_the_report() {
    let scratch = Scratch::new("claim");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let claim = "{\"started\": false, \"spent\": 0}";
    scratch.answer(&json!({ "output": claim }));
    let order = scratch.order(Some(&prompt));
    let out = scratch.dispatch(&order, &options());
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(30));
    let reply = scratch.reply();
    assert!(
        reply.ends_with(&format!("```json\n{claim}\n```\n")),
        "{reply}"
    );
    let output = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(output, format!("{claim}\n"));
}

/// A refused order's report says the work never started, and why, with no spending.
pub(crate) fn refusal(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    let report: Value = serde_json::from_str(&text(&out.stdout)).unwrap();
    assert_eq!(report["started"], false, "{report}");
    assert!(report.get("spent").is_none(), "{report}");
    report["reason"].as_str().unwrap().to_owned()
}

/// A step without a prompt template has no instructions to give an agent, so the dispatch
/// program refuses it without calling Copilot, and reports that nothing was spent.
pub(crate) fn step_without_a_prompt_is_refused() {
    let scratch = Scratch::new("prompt");
    scratch.answer(&json!({ "output": PLAN }));
    let out = scratch.dispatch(&scratch.order(None), &options());
    let stderr = text(&out.stderr);
    assert!(stderr.contains("step `plan` has no prompt"), "{stderr}");
    let reason = refusal(&out);
    assert!(reason.contains("step `plan` has no prompt"), "{reason}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}

/// When Copilot can't be started, the work never started, and the reason names the program.
pub(crate) fn absent_agent_program_spends_nothing() {
    let scratch = Scratch::new("missing");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let absent = scratch.root.join("absent-copilot");
    let options = [
        "--program",
        absent.to_str().unwrap(),
        "--plugin-dir",
        "plugin",
    ]
    .map(str::to_owned);
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options);
    let stderr = text(&out.stderr);
    assert!(stderr.contains("cannot start"), "{stderr}");
    let reason = refusal(&out);
    assert!(reason.contains("cannot start"), "{reason}");
    assert!(reason.contains("absent-copilot"), "{reason}");
}

/// The first argument names the agent program. A name the dispatch program doesn't know is
/// refused before anything starts, and the reason lists the names it knows.
pub(crate) fn unknown_agent_program_is_refused() {
    let scratch = Scratch::new("unknown-program");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN }));
    let mut dispatch = scratch.dispatcher_for("other", &scratch.order(Some(&prompt)), &options());
    let out = dispatch.output().unwrap();
    let reason = refusal(&out);
    assert!(
        reason.contains("`other` isn't an agent program"),
        "{reason}"
    );
    assert!(reason.contains("give one of: copilot, claude"), "{reason}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}

/// A unit worth more cents than the count of spending can hold still rounds any spending up to
/// one unit, both while Copilot works and when it exits.
pub(crate) fn spending_in_a_huge_unit_rounds_up_to_one() {
    let scratch = Scratch::new("huge-unit");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let used = json!({
        "type": "session.usage_record",
        "data": { "usage": { "copilotUsage": { "totalNanoAiu": 25_000_000_000_u64 } } },
    });
    scratch.answer(&json!({
        "output": PLAN,
        "record": format!("{used}\n"),
        "hold": 2_000,
        "nano": 25_000_000_000_u64,
    }));
    let mut options = options();
    options.extend(["--cents-per-unit", "20000000000"].map(str::to_owned));
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let expected = [
        json!({ "started": true }),
        json!({ "spending": 1 }),
        json!({ "spent": 1 }),
    ]
    .map(|line| line.to_string())
    .join("\n");
    assert_eq!(text(&out.stdout), expected);
}

/// A command line that names no agent program is refused with the usage line.
pub(crate) fn missing_agent_program_is_refused() {
    let out = Command::new(env!("CARGO_BIN_EXE_agent-dispatch"))
        .output()
        .unwrap();
    let reason = refusal(&out);
    assert!(
        reason.starts_with("usage: agent-dispatch <agent program>"),
        "{reason}"
    );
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
    options.extend(["--cents-per-unit", "5"].map(str::to_owned));
    let out = scratch.dispatch(&order, &options);
    let stderr = text(&out.stderr);
    assert!(stderr.contains("25 AI credits"), "{stderr}");
    let reason = refusal(&out);
    assert!(reason.contains("at least 30"), "{reason}");
    assert!(reason.contains("--cents-per-unit 6"), "{reason}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}

/// Copilot 1.0.129 refuses `--trust-folder` beside `--session-id` without doing any work. The
/// dispatch program refuses the order first, whether it adds `--session-id` itself or the
/// arguments pick a session, so the runner charges nothing for a call that never ran.
pub(crate) fn trust_folder_is_refused() {
    for given in [
        &["--trust-folder"][..],
        &["--trust-folder=."],
        &["--resume", "--trust-folder"],
    ] {
        let scratch = Scratch::new("trust-folder");
        let prompt = scratch.root.join("prompt.md");
        fs::write(&prompt, "Plan.\n").unwrap();
        scratch.answer(&json!({ "output": PLAN }));
        let mut options = options();
        options.extend(given.iter().copied().map(str::to_owned));
        let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options);
        let reason = refusal(&out);
        assert!(
            reason.contains("remove `--trust-folder"),
            "{given:?}: {reason}"
        );
        assert!(reason.contains("does not accept it"), "{given:?}: {reason}");
        assert_eq!(scratch.calls(), Vec::<Vec<String>>::new(), "{given:?}");
    }
}

/// A dispatch program that can't start the agent program uses none of the step's attempts. The
/// runner releases the reservation and stops with the reason, and the run continues from the
/// same step once the agent program can start, although the step allows one attempt.
pub(crate) fn missing_agent_program_uses_no_attempt() {
    let scratch = Scratch::new("unstarted");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "output": PLAN, "nano": 30_000_000_000_u64 }));
    let absent = scratch.root.join("absent-copilot");
    let absent = [
        "--cents-per-unit",
        "10",
        "--program",
        absent.to_str().unwrap(),
    ];
    let out = scratch.run("unstarted", &absent);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("didn't start the work"), "{stderr}");
    assert!(stderr.contains("absent-copilot"), "{stderr}");
    let status = scratch.status("unstarted");
    assert_eq!(status["status"], "running");
    assert!(status["pending"].is_null(), "{status}");
    assert_eq!(status["results"], json!([]));
    let budget = json!({ "authorized": 20, "spent": 0, "reserved": 0 });
    assert_eq!(status["budget"], budget);

    let out = scratch.resume("unstarted", &["--cents-per-unit", "10"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("unstarted");
    assert_eq!(status["status"], "complete");
    assert_eq!(status["results"][0]["attempt"], 1);
    assert_eq!(scratch.calls().len(), 1);
}
