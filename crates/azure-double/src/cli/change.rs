//! How a command that changes something outside Azure Double's own state reports the change.

use std::io::{self, Write};

/// States a change, what it affects, and how to undo it, before the command makes it.
pub(super) fn state_change(change: &str, affects: &str, undo: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "Change: {change}")?;
    writeln!(stdout, "Affects: {affects}")?;
    writeln!(stdout, "Undo: {undo}")?;
    stdout.flush()
}
