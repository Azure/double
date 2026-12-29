//! Each agent can call Copilot with its own model, so a workflow can put implementers on a
//! cheaper model and keep check, repair, and review agents on a stronger one.
use crate::{
    dispatch::refusal,
    support::{PLAN, Scratch, options, text},
};
use serde_json::json;
use std::fs;

/// Every `--model` value in `args`, in either the `--model X` or the `--model=X` form.
fn models(args: &[String]) -> Vec<&str> {
    args.iter()
        .enumerate()
        .filter_map(|(at, arg)| match arg.strip_prefix("--model=") {
            Some(model) => Some(model),
            None if arg == "--model" => args.get(at + 1).map(String::as_str),
            None => None,
        })
        .collect()
}

/// `--model-for` names an agent's model, whatever the case of the agent's name. That agent's
/// call carries only its own model, in place of the one passed to every call, and an agent
/// without its own model keeps the one passed to every call.
pub(crate) fn model_for_agent_replaces_the_shared_model() {
    let scratch = Scratch::new("models");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN, "nano": 1_000_000_000_u64 }));
    let mut options = options();
    options.extend(
        [
            "--model-for",
            "sage=strong",
            "--model-for",
            "Ellis=careful",
            "--model",
            "cheap",
            "--model=cheaper",
            "--allow-all",
        ]
        .map(str::to_owned),
    );

    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let mut order = scratch.order(Some(&prompt));
    order["agent"] = json!("Rowan");
    let out = scratch.dispatch(&order, &options);
    assert!(out.status.success(), "{}", text(&out.stderr));

    let calls = scratch.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(models(&calls[0]), ["strong"], "{:?}", calls[0]);
    assert!(calls[0].iter().any(|arg| arg == "--allow-all"));
    assert_eq!(models(&calls[1]), ["cheap", "cheaper"], "{:?}", calls[1]);
    for call in &calls {
        assert!(!call.iter().any(|arg| arg == "--model-for"), "{call:?}");
    }
}

/// A `--model-for` without both an agent and a model is refused before Copilot is called.
pub(crate) fn malformed_model_for_is_refused() {
    let scratch = Scratch::new("model-for");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    for value in ["strong", "=strong", "sage="] {
        let mut options = options();
        options.extend(["--model-for", value].map(str::to_owned));
        let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options);
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("--model-for needs <agent>=<model>"),
            "{stderr}"
        );
        let reason = refusal(&out);
        assert!(reason.contains("--model-for needs"), "{value}: {reason}");
    }
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}

/// An order that repeats its step, or that carries repair tasks from a failed check, is a
/// repair attempt. With `--repair-model`, a repair attempt runs on that model in place of the
/// agent's own model and the shared one, and the program says why on standard error, which the
/// runner keeps with the dispatch. A first attempt keeps its usual model, and without
/// `--repair-model` a repair attempt does too.
pub(crate) fn repair_attempt_runs_on_the_repair_model() {
    let scratch = Scratch::new("repair-model");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Build.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN, "nano": 1_000_000_000_u64 }));
    let mut escalating = options();
    escalating.extend(
        [
            "--model-for",
            "rowan=cheap",
            "--repair-model",
            "strong",
            "--model",
            "shared",
        ]
        .map(str::to_owned),
    );
    let mut plain = options();
    plain.extend(["--model-for", "rowan=cheap"].map(str::to_owned));
    let mut first = scratch.order(Some(&prompt));
    first["agent"] = json!("Rowan");
    first["step"] = json!("build-the-fake");
    let mut again = first.clone();
    again["attempt"] = json!(2);
    let mut sent_back = first.clone();
    sent_back["repairs"] = json!([{
        "step": "check-and-repair",
        "attempt": 1,
        "expected": "every scenario passes",
        "actual": "scenario `create-group`\nreturned 500",
        "artifacts": [],
        "role": "check",
    }]);

    let mut stderrs = Vec::new();
    for (order, options) in [
        (&first, &escalating),
        (&again, &escalating),
        (&sent_back, &escalating),
        (&again, &plain),
    ] {
        let out = scratch.dispatch(order, options);
        assert!(out.status.success(), "{}", text(&out.stderr));
        stderrs.push(text(&out.stderr));
    }

    let calls = scratch.calls();
    assert_eq!(calls.len(), 4, "{calls:?}");
    let chosen: Vec<Vec<&str>> = calls.iter().map(|call| models(call)).collect();
    assert_eq!(
        chosen,
        [vec!["cheap"], vec!["strong"], vec!["strong"], vec!["cheap"]]
    );
    for call in &calls {
        assert!(!call.iter().any(|arg| arg == "--repair-model"), "{call:?}");
    }
    assert!(!stderrs[0].contains("repair"), "{}", stderrs[0]);
    assert!(
        stderrs[1].contains(
            "repair escalation for step `build-the-fake`, attempt 2, agent Rowan: model strong \
             instead of cheap, because attempt 2 repeats the step"
        ),
        "{}",
        stderrs[1]
    );
    assert!(
        stderrs[2].contains(
            "because step `check-and-repair`, attempt 1, failed its check: scenario \
             `create-group` returned 500"
        ),
        "{}",
        stderrs[2]
    );
    assert!(!stderrs[3].contains("repair"), "{}", stderrs[3]);
}
