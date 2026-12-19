//! Validate a specification pack from standard input before emitting any matrix rows.
use std::error::Error;
use std::io::{self, Read, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn run() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mode = args.next();
    if !matches!(mode.as_deref(), Some("validate" | "table")) || args.next().is_some() {
        return Err("usage: factory-schemas <validate|table> (read pack JSON from stdin)".into());
    }
    let mut pack = String::new();
    io::stdin().lock().read_to_string(&mut pack)?;
    let matrix = factory_schemas::check(&pack)?;
    let mut out = io::stdout().lock();
    if mode.as_deref() == Some("table") {
        writeln!(
            out,
            "| Scenario | Evidence level | Investigation |\n| --- | --- | --- |"
        )?;
        for row in &matrix {
            writeln!(
                out,
                "| {} | {} | {} |",
                row["scenario"].as_str().unwrap_or_default(),
                row["level"].as_str().unwrap_or_default(),
                row["investigation"].as_str().unwrap_or("—")
            )?;
        }
    } else {
        serde_json::to_writer_pretty(&mut out, &matrix)?;
        writeln!(out)?;
    }
    Ok(())
}
