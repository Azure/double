//! Records that a runner wrote before it kept each command's time.
use crate::support::{BUILD, PLAN, Scratch, text};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// A record whose commands have no time still loads. The summary lists those commands without
/// a time, and the commands that follow record theirs.
pub(crate) fn commands_recorded_without_a_time_still_read() {
    let scratch = Scratch::new("untimed");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let out = scratch.launch("untimed", &["--workflow", "flow.yaml", "--budget", "20"]);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    untime(&latest(&scratch, "untimed"));

    let summary = scratch.ok("untimed", "summary", &[]);
    assert!(summary.contains("1. Started the run:\n"), "{summary}");

    scratch.clock("2026-01-05T09:20:00Z");
    scratch.ok("untimed", "supply", &["--input", "scope=scope.txt"]);
    scratch.clock("2026-01-05T09:25:00Z");
    let out = scratch.resume("untimed");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let status = scratch.status("untimed");
    let invocations = status["invocations"].as_array().unwrap();
    assert_eq!(invocations.len(), 3, "{status:#}");
    assert_eq!(invocations[0].get("at"), None, "{status:#}");
    assert_eq!(invocations[1]["at"], "2026-01-05T09:20:00Z", "{status:#}");
    assert_eq!(invocations[2]["at"], "2026-01-05T09:25:00Z", "{status:#}");
    let summary = scratch.ok("untimed", "summary", &[]);
    for listed in [
        "1. Started the run:\n",
        "2. Supplied input `scope` as version 1 at 2026-01-05T09:20:00Z:\n",
        "3. Resumed the run at 2026-01-05T09:25:00Z:\n",
    ] {
        assert!(summary.contains(listed), "{summary}");
    }
}

/// A record kept without commands has no start to show: the first command listed after the
/// runner resumes it is a resumption, not a start.
pub(crate) fn the_first_command_of_an_older_record_is_not_a_start() {
    let scratch = Scratch::new("nostart");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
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
    let out = scratch.launch_forwarding("nostart", &rest, &[]);
    assert_eq!(out.status.code(), Some(4), "{}", text(&out.stderr));
    let path = latest(&scratch, "nostart");
    let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    record.as_object_mut().unwrap().remove("invocations");
    fs::write(&path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();

    let out = scratch.resume("nostart");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let summary = scratch.ok("nostart", "summary", &[]);
    assert!(summary.contains("1. Resumed the run at "), "{summary}");
    assert!(!summary.contains("Started"), "{summary}");
}

/// The newest version of `run`'s record.
fn latest(scratch: &Scratch, run: &str) -> PathBuf {
    let dir = scratch.state.join("runs").join(run).join("record");
    fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            let stem = path.file_stem()?.to_str()?.parse::<u64>().ok()?;
            Some((stem, path))
        })
        .max_by_key(|(version, _)| *version)
        .map(|(_, path)| path)
        .unwrap()
}

/// Rewrites the record at `path` as a runner that kept no command times wrote it.
fn untime(path: &Path) {
    let mut record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    for invocation in record["invocations"].as_array_mut().unwrap() {
        invocation.as_object_mut().unwrap().remove("at");
    }
    fs::write(path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
}
