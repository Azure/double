//! The spending a Copilot call reports while it works, read from Copilot's record of the session,
//! so a call stopped at its time limit is charged what it used rather than its reservation.
use crate::support::{Scratch, options, started_then_spent, text};
use serde_json::json;
use std::fs;

/// AI credits in billionths, as Copilot reports them.
const NANO: u64 = 1_000_000_000;

/// A session record whose model calls and compaction used 15.5 AI credits: two units of ten
/// credits, rounded up. Rounding each event on its own would give three.
fn record() -> String {
    [
        json!({ "type": "session.start", "data": {} }),
        json!({
            "type": "session.usage_record",
            "data": { "usage": { "copilotUsage": { "totalNanoAiu": 12 * NANO + NANO / 2 } } },
        }),
        json!({ "type": "assistant.message", "data": { "content": "Working." } }),
        json!({
            "type": "session.compaction_complete",
            "data": { "compactionTokensUsed": { "copilotUsage": { "totalNanoAiu": 3 * NANO } } },
        }),
    ]
    .map(|event| format!("{event}\n"))
    .concat()
}

/// A call stopped at its time limit never writes its usage report, so the attempt is charged
/// the spending Copilot's record of the session shows, which a usage report for the same events
/// would also give, rather than the step's whole reservation. A line Copilot is still writing
/// counts nothing.
pub(crate) fn time_limit_stop_charges_recorded_spending() {
    let scratch = Scratch::new("stopped-spending");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    let unfinished = json!({
        "type": "session.usage_record",
        "data": { "usage": { "copilotUsage": { "totalNanoAiu": 9 * NANO } } },
    });
    scratch.answer(&json!({
        "record": format!("{}{unfinished}", record()),
        "hold": 60_000,
        "nano": 15 * NANO + NANO / 2,
    }));
    let out = scratch.run_with_minute("stopped", "1", &["--credits-per-unit", "10"]);
    assert!(!out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("stopped");
    assert!(
        status.to_string().contains("5 minute limit"),
        "the step wasn't stopped at its limit: {status}"
    );
    assert_eq!(status["budget"]["spent"], 2, "{status}");
}

/// While Copilot works, the dispatch program reports the spending its record of the session
/// shows so far, and the usage report Copilot writes at the end gives the same amount.
pub(crate) fn recorded_spending_matches_the_usage_report() {
    let scratch = Scratch::new("recorded-spending");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({
        "record": record(),
        "hold": 2_000,
        "nano": 15 * NANO + NANO / 2,
    }));
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options());
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let expected = [
        json!({ "started": true }),
        json!({ "spending": 2 }),
        json!({ "spent": 2 }),
    ]
    .map(|line| line.to_string())
    .join("\n");
    assert_eq!(text(&out.stdout), expected);
}

/// A call stopped at its time limit with no record of the session to read is charged the
/// step's whole reservation, as a call that leaves no usage report is.
pub(crate) fn time_limit_stop_without_a_record_charges_the_reservation() {
    let scratch = Scratch::new("stopped-unrecorded");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "hold": 60_000, "nano": 15 * NANO + NANO / 2 }));
    let out = scratch.run_with_minute("stopped", "1", &["--credits-per-unit", "10"]);
    assert!(!out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("stopped");
    assert!(
        status.to_string().contains("5 minute limit"),
        "the step wasn't stopped at its limit: {status}"
    );
    assert_eq!(status["budget"]["spent"], 4, "{status}");
}

/// When the record gets shorter than what was already read, something rewrote it, so the
/// spending read from it is withdrawn and a call stopped at its time limit is charged its
/// whole reservation.
pub(crate) fn a_rewritten_record_withdraws_its_spending() {
    let scratch = Scratch::new("rewritten-spending");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({
        "record": record(),
        "shrink": 1_500,
        "hold": 60_000,
        "nano": 15 * NANO + NANO / 2,
    }));
    let out = scratch.run_with_minute("stopped", "1", &["--credits-per-unit", "10"]);
    assert!(!out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("stopped");
    assert!(
        status.to_string().contains("5 minute limit"),
        "the step wasn't stopped at its limit: {status}"
    );
    assert_eq!(status["budget"]["spent"], 4, "{status}");
}

/// Copilot arguments that already pick a session leave the session to Copilot: the dispatch
/// program adds no `--session-id` of its own and, not knowing which record to read, reports no
/// spending while Copilot works.
pub(crate) fn chosen_sessions_get_no_session_id_or_spending() {
    let id = "11111111-2222-4333-8444-555555555555";
    for picked in [
        vec!["--resume".to_owned()],
        vec![format!("--session-id={id}")],
    ] {
        let scratch = Scratch::new("chosen-session");
        let session = scratch
            .root
            .join("copilot-home")
            .join("session-state")
            .join(id);
        fs::create_dir_all(&session).unwrap();
        fs::write(session.join("events.jsonl"), record()).unwrap();
        let prompt = scratch.root.join("prompt.md");
        fs::write(&prompt, "Plan.\n").unwrap();
        scratch.answer(&json!({ "hold": 2_000, "nano": 15 * NANO + NANO / 2 }));
        let mut given = options();
        given.extend(picked.iter().cloned());
        let out = scratch.dispatch(&scratch.order(Some(&prompt)), &given);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        let calls = scratch.calls();
        assert_eq!(calls.len(), 1, "{calls:?}");
        let ids: Vec<&String> = calls[0]
            .iter()
            .filter(|arg| arg.starts_with("--session-id"))
            .collect();
        let expected: Vec<&String> = picked
            .iter()
            .filter(|arg| arg.starts_with("--session-id"))
            .collect();
        assert_eq!(ids, expected, "{picked:?} gave {calls:?}");
        assert!(
            calls[0].ends_with(&picked),
            "{picked:?} didn't reach Copilot as given: {calls:?}"
        );
        assert_eq!(text(&out.stdout), started_then_spent(2), "{picked:?}");
    }
}
