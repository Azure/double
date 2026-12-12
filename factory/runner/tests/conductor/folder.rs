//! An operator can prepare a run's folder, such as with notes or inputs, before starting it.
use crate::support::{BUILD, PLAN, Scratch, text};
use serde_json::json;
use std::fs;

/// `run` starts in an existing run folder that holds no record and keeps what was there. A
/// second start of the same run is refused, and so is a folder that already holds one of the
/// names the runner writes.
pub(crate) fn start_accepts_a_prepared_run_folder() {
    let scratch = Scratch::new("prepared");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 1 }],
        "build": [{ "output": BUILD, "spent": 1 }],
    }));
    let folder = scratch.state.join("runs").join("prepared");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("notes.md"), "Use the west region.\n").unwrap();

    let out = scratch.start("prepared", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.status("prepared")["status"], "complete");
    let notes = fs::read_to_string(folder.join("notes.md")).unwrap();
    assert_eq!(notes, "Use the west region.\n", "the note is kept");

    let again = scratch.start("prepared", "20");
    assert_eq!(again.status.code(), Some(1), "{}", text(&again.stdout));
    let stderr = text(&again.stderr);
    assert!(stderr.contains("run `prepared` already exists"), "{stderr}");
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);

    let clash = scratch.state.join("runs").join("clash");
    fs::create_dir_all(clash.join("steps")).unwrap();
    let out = scratch.start("clash", "20");
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("`steps`"), "{stderr}");
    assert!(!clash.join("record").exists(), "no record was started");
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);
}
