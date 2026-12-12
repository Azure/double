//! Each agent can call Copilot with its own model, so a workflow can put implementers on a
//! cheaper model and keep check, repair, and review agents on a stronger one.
use crate::support::{PLAN, Scratch, options, text};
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
        assert_eq!(out.status.code(), Some(2), "{value}");
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("--model-for needs <agent>=<model>"),
            "{stderr}"
        );
    }
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}
