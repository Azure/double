//! Stand in for cargo-verus so a test controls each root's report, and so an edit happens
//! between the checker's two reads.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

#[expect(
    clippy::disallowed_methods,
    reason = "the test supplies its disposable paths through the worker's arguments and environment"
)]
fn main() -> io::Result<()> {
    if let Some(path) = std::env::var_os("DOUBLE_TEST_VERUS_EDIT") {
        let mut source = OpenOptions::new().append(true).open(path)?;
        writeln!(source, "// Edited during verification.")?;
    }
    // With a folder of reports, print the one named after the root's manifest path.
    if let Some(reports) = std::env::var_os("DOUBLE_TEST_VERUS_REPORTS") {
        let args: Vec<String> = std::env::args().collect();
        let manifest = args
            .iter()
            .position(|arg| arg == "--manifest-path")
            .and_then(|at| args.get(at + 1))
            .ok_or_else(|| io::Error::other("missing --manifest-path"))?;
        let report = fs::read(Path::new(&reports).join(manifest.replace('/', "_")))?;
        return io::stdout().write_all(&report);
    }
    io::stdout().write_all(env!("DOUBLE_TEST_VERUS_REPORT").as_bytes())
}
