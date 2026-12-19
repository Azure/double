//! Stands in for Podman on each side of the concurrent check. It records each container the
//! side inspects, holds the side's acceptance container until the observer releases both
//! sides, and then runs the real engine with the same arguments.

use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its process's environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let observer =
        PathBuf::from(env::var_os("DOUBLE_TEST_OBSERVER").expect("the observer's directory"));
    let side = env::var("DOUBLE_TEST_SIDE").expect("the side's name");
    if args.len() > 2 && args[0] == "container" && args[1] == "inspect" {
        let mut inspected = OpenOptions::new()
            .create(true)
            .append(true)
            .open(observer.join(format!("{side}.inspected")))
            .expect("open the inspected list");
        let mut line = args[args.len() - 1].clone().into_encoded_bytes();
        line.push(b'\n');
        inspected
            .write_all(&line)
            .expect("record the inspected container");
    }
    if args.first().is_some_and(|arg| arg == "run")
        && has_pair(&args, "--network", "none")
        && has_pair(&args, "--workdir", "/build")
    {
        let name = args
            .windows(2)
            .find(|pair| pair[0] == "--name")
            .map(|pair| pair[1].clone())
            .expect("the acceptance container's name");
        let mut line = name.into_encoded_bytes();
        line.push(b'\n');
        let next = observer.join(format!("{side}.next"));
        fs::write(&next, line).expect("write the acceptance container's name");
        fs::rename(&next, observer.join(format!("{side}.ready"))).expect("report the side ready");
        while !observer.join("release").exists() {
            thread::sleep(Duration::from_millis(200));
        }
    }
    let error = Command::new(env::var_os("DOUBLE_TEST_REAL_PODMAN").expect("the real engine"))
        .args(&args)
        .exec();
    eprintln!("could not start the real engine: {error}");
    ExitCode::FAILURE
}

fn has_pair(args: &[OsString], flag: &str, value: &str) -> bool {
    args.windows(2)
        .any(|pair| pair[0] == flag && pair[1] == value)
}
