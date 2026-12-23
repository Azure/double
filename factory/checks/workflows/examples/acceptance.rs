//! A stand-in for the `acceptance` check that the official-integration cases put on `PATH`, so
//! the `run-client-tests` step runs without a container engine. It reads `<suite>.stand-in.json`
//! from the working directory, `{"exit": N, "report": {...}}`, writes the report with the
//! `--image` it was given as `product` to `--report`, and exits with `exit`. A suite without
//! that file exits 2, as `acceptance` does when it can't run the suite, such as with no engine
//! or no local image.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    process::ExitCode,
};

/// Says why the suite didn't run on standard error and exits 2, as `acceptance` does.
fn unavailable(why: &str) -> ExitCode {
    let _ = writeln!(io::stderr().lock(), "acceptance: {why}");
    ExitCode::from(2)
}

/// The value after `name` in `args`.
fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == name)?;
    args.get(at + 1).map(String::as_str)
}

#[expect(
    clippy::disallowed_methods,
    reason = "a stand-in program reads its own command line"
)]
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let (Some(image), Some(suite), Some(report)) = (
        flag(&args, "--image"),
        flag(&args, "--suite"),
        flag(&args, "--report"),
    ) else {
        return unavailable("--image, --suite, and --report are required");
    };
    let Ok(script) = fs::read(format!("{suite}.stand-in.json")) else {
        return unavailable(&format!("cannot run {suite}: no container engine"));
    };
    let Ok(script) = serde_json::from_slice::<Value>(&script) else {
        return unavailable(&format!("{suite}.stand-in.json isn't JSON"));
    };
    let mut written = script["report"].clone();
    written["product"] = json!(image);
    if let Err(error) = fs::write(report, written.to_string()) {
        return unavailable(&format!("cannot write {report}: {error}"));
    }
    let code = script["exit"]
        .as_u64()
        .and_then(|code| u8::try_from(code).ok());
    ExitCode::from(code.unwrap_or(2))
}
