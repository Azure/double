//! Validate a specification pack from standard input before emitting any matrix rows.
mod matrix;
mod pack;

use std::error::Error;
use std::io::{self, Write};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mode = args.next();
    if !matches!(mode.as_deref(), Some("validate" | "table")) || args.next().is_some() {
        return Err("usage: factory-schemas <validate|table> (read pack JSON from stdin)".into());
    }
    let pack = serde_json::from_reader(io::stdin().lock())?;
    let matrix = matrix::checked(&pack)?;
    let mut out = io::stdout().lock();
    if mode.as_deref() == Some("table") {
        writeln!(out, "| Scenario | Evidence level |\n| --- | --- |")?;
        for row in &matrix {
            writeln!(out, "| {} | {} |", row.scenario, row.level)?;
        }
    } else {
        serde_json::to_writer_pretty(&mut out, &matrix)?;
        writeln!(out)?;
    }
    Ok(())
}
