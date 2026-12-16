//! Copilot prints the agent's reply from a stream of events. When its log says it dropped events
//! from that stream, the printed reply can be missing parts and still parse, so the dispatch
//! program keeps no output from it and fails the attempt with the call's spending.
use crate::support::{PLAN, Scratch, options, started_then_spent, text};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

/// The warning Copilot 1.0.125 writes to its process log when it drops events from a session's
/// stream.
const DROPPED: &str = "2026-12-12T15:08:29.988Z [WARNING] [rust:copilot_sdk::router] dropped \
                       events held for an unregistered session: too many events or bytes held \
                       for unregistered sessions {\"session_id\":\"\
                       00000000-0000-4000-8000-000000000001\",\"dropped\":8192,\
                       \"dropped_bytes\":4470787,\"request_ids\":\"[]\"}\n";

/// A warning from the same log about Copilot's own analytics, which carry none of the reply.
const ANALYTICS: &str = "2026-12-12T15:04:30.672Z [WARNING] [rust:task_analytics::service] Task \
                         analytics lost input to backpressure or a lagged subscription \
                         {\"dropped\":1}\n";

/// Runs `copilot-dispatch` on an order whose agent replies with the passing plan while Copilot
/// writes `log` to its process log, and returns its result with the order.
fn dispatched(test: &str, log: &str) -> (Scratch, Value, Output) {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN, "nano": 1_000_000_000_u64, "log": log }));
    let order = scratch.order(Some(&prompt));
    let out = scratch.dispatch(&order, &options());
    (scratch, order, out)
}

/// A reply printed after Copilot dropped events gives the step no output, although it ends in
/// an object that parses. The dispatch program still reports the call's spending, exits 1, and
/// names the dropped events and the log that reports them.
pub(crate) fn dropped_events_keep_no_output() {
    let (_scratch, order, out) = dispatched("dropped", DROPPED);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("reply-incomplete"), "{stderr}");
    assert!(stderr.contains("8192 events"), "{stderr}");
    assert!(stderr.contains("process-1-1.log"), "{stderr}");
}

/// A warning about events Copilot dropped elsewhere, such as from its analytics, leaves the
/// reply whole, so the step keeps its result.
pub(crate) fn other_dropped_events_keep_the_reply() {
    let (_scratch, order, out) = dispatched("analytics", ANALYTICS);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, PLAN);
}

/// Only the logs of the call itself count. A drop that an earlier call in the same folder
/// logged leaves a later call's reply whole.
pub(crate) fn earlier_drops_leave_a_later_reply() {
    let (scratch, order, out) = dispatched("earlier", DROPPED);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    scratch.answer(&json!({ "output": PLAN, "nano": 1_000_000_000_u64 }));
    let out = scratch.dispatch(&order, &options());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, PLAN);
}

/// Through the runner, a reply printed after dropped events fails the attempt, although it
/// would pass the step's check. The step keeps no output, the attempt is charged what Copilot
/// spent, and the repair task names the incomplete reply.
pub(crate) fn dropped_events_fail_the_attempt() {
    let scratch = Scratch::new("dropped-run");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "output": PLAN, "nano": 30_000_000_000_u64, "log": DROPPED }));
    let out = scratch.run("dropped", &["--credits-per-unit", "10"]);
    assert!(!out.status.success(), "{}", text(&out.stdout));
    let status = scratch.status("dropped");
    assert_eq!(status["status"], "blocked", "{status}");
    assert_eq!(status["results"][0]["passed"], false, "{status}");
    let actual = status["repairs"][0]["actual"].as_str().unwrap_or_default();
    assert!(actual.contains("reply-incomplete"), "{status}");
    let budget = json!({ "authorized": 20, "spent": 3, "reserved": 0 });
    assert_eq!(status["budget"], budget);
}
