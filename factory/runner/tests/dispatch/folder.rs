//! An operator can prepare a run's folder, such as with notes or inputs, before starting it.
use crate::support::{BUILD, PLAN, Scratch, start_args, text};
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

/// `runner start` alone records the run's first version and dispatches nothing. A second `start`
/// is refused and leaves the record as it was.
pub(crate) fn standalone_start_records_the_run_once() {
    let scratch = Scratch::new("standalone");
    let args = start_args("20");

    let out = scratch.invoke("solo", "start", &args);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.versions("solo"), 1);
    assert_eq!(scratch.dispatched_steps(), Vec::<String>::new());

    let again = scratch.invoke("solo", "start", &args);
    assert_eq!(again.status.code(), Some(1), "{}", text(&again.stdout));
    assert!(text(&again.stderr).contains("run `solo` already exists"));
    assert_eq!(scratch.versions("solo"), 1);
}

/// A folder a stopped `start` left with an empty `record` and its kept inputs is taken over. One
/// that also holds a dispatched step or the dispatch folder is not, and keeps what it holds.
pub(crate) fn start_takes_over_a_folder_a_stopped_start_left() {
    let scratch = Scratch::new("takeover");
    let args = start_args("20");

    let left = scratch.state.join("runs").join("left");
    fs::create_dir_all(left.join("record")).unwrap();
    fs::create_dir_all(left.join("inputs")).unwrap();
    let out = scratch.invoke("left", "start", &args);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.versions("left"), 1);

    for name in ["steps", "dispatch"] {
        let run = format!("holds-{name}");
        let folder = scratch.state.join("runs").join(&run);
        fs::create_dir_all(folder.join("record")).unwrap();
        fs::create_dir_all(folder.join(name)).unwrap();
        fs::write(folder.join(name).join("note.md"), "keep\n").unwrap();

        let out = scratch.invoke(&run, "start", &args);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
        assert!(text(&out.stderr).contains(&format!("`{name}`")));
        assert_eq!(
            fs::read_to_string(folder.join(name).join("note.md")).unwrap(),
            "keep\n"
        );
        assert_eq!(scratch.versions(&run), 0, "no record was started");
    }
}

/// A link with a reserved name counts as holding it, whether or not its target exists, and so
/// does a `record` that isn't a folder.
#[cfg(unix)]
pub(crate) fn start_refuses_names_the_runner_writes_even_as_links() {
    let scratch = Scratch::new("links");
    let args = start_args("20");
    let elsewhere = scratch.root.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();

    for (name, target) in [
        ("steps", scratch.root.join("missing")),
        ("inputs", elsewhere.clone()),
        ("dispatch", scratch.root.join("missing")),
    ] {
        let run = format!("link-{name}");
        let folder = scratch.state.join("runs").join(&run);
        fs::create_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink(&target, folder.join(name)).unwrap();

        let out = scratch.invoke(&run, "start", &args);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
        assert!(text(&out.stderr).contains(&format!("`{name}`")), "{name}");
        assert!(!folder.join("record").exists(), "no record was started");
    }
    assert_eq!(
        fs::read_dir(&elsewhere).unwrap().count(),
        0,
        "nothing was written through a link"
    );

    let file = scratch.state.join("runs").join("file-record");
    fs::create_dir_all(&file).unwrap();
    fs::write(file.join("record"), "not a folder\n").unwrap();
    let out = scratch.invoke("file-record", "start", &args);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    assert!(text(&out.stderr).contains("`record`"));
}

#[cfg(not(unix))]
pub(crate) fn start_refuses_names_the_runner_writes_even_as_links() {}

/// Starts that overlap claim the run once: one succeeds, the rest say the run exists, and none
/// blames the folder for holding a name the winner wrote.
pub(crate) fn overlapping_starts_claim_the_run_once() {
    let scratch = Scratch::new("overlap");
    let args = start_args("20");
    for round in 0..5 {
        let run = format!("race{round}");
        let children: Vec<_> = (0..6)
            .map(|_| scratch.spawn_invoke(&run, "start", &args))
            .collect();
        let outs: Vec<_> = children
            .into_iter()
            .map(|child| child.wait_with_output().unwrap())
            .collect();

        let winners = outs.iter().filter(|out| out.status.success()).count();
        assert_eq!(winners, 1, "{run}: exactly one start wins");
        for out in outs.iter().filter(|out| !out.status.success()) {
            let stderr = text(&out.stderr);
            assert!(
                stderr.contains(&format!("run `{run}` already exists"))
                    || stderr.contains("the run record changed"),
                "{run}: {stderr}"
            );
            assert!(!stderr.contains("already holds"), "{run}: {stderr}");
        }
        assert_eq!(scratch.versions(&run), 1);
    }
    assert_eq!(scratch.dispatched_steps(), Vec::<String>::new());
}
