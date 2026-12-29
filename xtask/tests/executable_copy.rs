//! A program that a test copies can run while other test threads start programs.

#[path = "support/executable_copy.rs"]
mod executable_copy;
#[path = "support/scratch.rs"]
mod scratch;

use scratch::Scratch;
use std::{
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

/// Copies this test binary many times and runs each copy at once, while other threads keep
/// starting programs. Every copy runs.
#[test]
fn a_copied_program_runs_while_other_threads_start_programs() {
    let scratch = Scratch::new("executable-copy", "race");
    let program = std::env::current_exe().expect("the test binary has a path");
    let done = AtomicBool::new(false);
    let failures: Vec<String> = thread::scope(|scope| {
        let _stop = StopOnDrop(&done);
        for _ in 0..8 {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    list(&program).expect("the test binary starts");
                }
            });
        }
        (0..100)
            .filter_map(|copy| {
                let to = scratch.path(&format!("copy-{copy}{}", std::env::consts::EXE_SUFFIX));
                executable_copy::copy_executable(&program, &to);
                list(&to).err().map(|error| format!("copy {copy}: {error}"))
            })
            .collect()
    });
    assert!(failures.is_empty(), "{failures:?}");
}

/// Tells the other threads to stop when the copies end, even if one panics. The scope waits for
/// those threads, so without this a failed copy would hang the test.
struct StopOnDrop<'a>(&'a AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Runs a copy of this test binary that only lists its tests.
fn list(program: &Path) -> std::io::Result<()> {
    let status = Command::new(program)
        .arg("--list")
        .stdout(Stdio::null())
        .status()?;
    assert!(status.success(), "{} ran: {status}", program.display());
    Ok(())
}
