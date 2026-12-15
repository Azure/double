//! The factory runner's workflow commands.
mod schema {
    pub(crate) mod workflow;
    pub(crate) mod yaml;
}
mod validate;

use std::{
    env,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const USAGE: &str = "usage: runner validate --workflow <file>";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let (status, lines) = match args.as_slice() {
        [command, flag, path] if command == "validate" && flag == "--workflow" => {
            match validate::validate(Path::new(path)) {
                Ok(summary) => return report(&mut io::stdout().lock(), &[summary], 0),
                Err(findings) => (1, prefixed(path, findings)),
            }
        }
        _ => (2, vec![USAGE.to_owned()]),
    };
    report(&mut io::stderr().lock(), &lines, status)
}

fn prefixed(path: &str, findings: Vec<String>) -> Vec<String> {
    findings
        .into_iter()
        .map(|finding| format!("{path}: {finding}"))
        .collect()
}

fn report(out: &mut impl Write, lines: &[String], status: u8) -> ExitCode {
    for line in lines {
        if writeln!(out, "{line}").is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::from(status)
}
