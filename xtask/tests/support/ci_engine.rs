use std::env;
use std::process::{self, Command, ExitCode};

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    let mut args: Vec<_> = env::args_os().skip(1).collect();
    let failure = env::var("DOUBLE_TEST_ENGINE_FAILURE").unwrap_or_default();
    if failure == "step"
        && args.first().is_some_and(|arg| arg == "run")
        && args
            .windows(2)
            .any(|pair| pair[0] == "--name" && pair[1].to_string_lossy().ends_with("-accept"))
    {
        args.splice(1..1, ["--env".into(), "RUSTFMT=/bin/false".into()]);
    }
    if failure == "cleanup"
        && args.first().is_some_and(|arg| arg == "image")
        && args.get(1).is_some_and(|arg| arg == "rm")
    {
        eprintln!("engine cleanup unavailable");
        return ExitCode::from(42);
    }
    let status =
        Command::new(env::var_os("DOUBLE_TEST_REAL_PODMAN").expect("the real engine executable"))
            .args(args)
            .status()
            .expect("start the real engine");
    match status.code().and_then(|code| u8::try_from(code).ok()) {
        Some(code) => ExitCode::from(code),
        None => {
            eprintln!("engine terminated without an exit code");
            process::exit(1);
        }
    }
}
