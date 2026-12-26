//! The model an agent runs on: its own model from `--model-for`, the repair model for a repair
//! attempt, or the `--model` among the arguments for the agent program.
use super::{Options, brief, warn};
use serde_json::Value;

/// The model the order's agent runs on when it isn't the one in the arguments for the agent
/// program: the repair model for a repair attempt, or else the agent's own model. When a repair
/// attempt changes the model, says so on standard error, with the failure that caused it.
pub(super) fn model(options: &Options, order: &Value, step: &str, agent: &str) -> Option<String> {
    let own = options.models.get(&agent.to_lowercase());
    let Some(repair) = &options.repair else {
        return own.cloned();
    };
    let attempt = order["attempt"].as_u64().unwrap_or(1);
    let why = match order["repairs"].as_array().and_then(|tasks| tasks.last()) {
        Some(task) => format!(
            "step `{}`, attempt {}, failed its check: {}",
            task["step"].as_str().unwrap_or("unnamed"),
            task["attempt"],
            brief(task["actual"].as_str().unwrap_or_default())
        ),
        None if attempt > 1 => format!("attempt {attempt} repeats the step"),
        None => return own.cloned(),
    };
    let default = format!("{}'s default", options.name);
    let usual = own
        .map(String::as_str)
        .or_else(|| shared(&options.extra))
        .unwrap_or(&default);
    if usual != repair {
        warn(&format!(
            "repair escalation for step `{step}`, attempt {attempt}, agent {agent}: model \
             {repair} instead of {usual}, because {why}"
        ));
    }
    Some(repair.clone())
}

/// The last `--model` among the arguments for the agent program, in either form.
fn shared(extra: &[String]) -> Option<&str> {
    extra
        .iter()
        .zip(extra.iter().skip(1).map(Some).chain([None]))
        .filter_map(|(arg, next)| match arg.strip_prefix("--model=") {
            Some(model) => Some(model),
            None if arg == "--model" => next.map(String::as_str),
            None => None,
        })
        .last()
}

/// The arguments for the agent program without their `--model` options, in either the `--model <model>`
/// or the `--model=<model>` form, for an agent that has its own model.
pub(super) fn without_model(extra: &[String]) -> impl Iterator<Item = &String> {
    let mut skip = false;
    extra.iter().filter(move |arg| {
        if std::mem::take(&mut skip) {
            return false;
        }
        skip = *arg == "--model";
        !skip && !arg.starts_with("--model=")
    })
}
