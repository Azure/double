//! Stand in for cargo-verus so the edit happens between the checker's two reads.

use std::fs::OpenOptions;
use std::io::{self, Write};

#[expect(
    clippy::disallowed_methods,
    reason = "the test supplies the path of its disposable source through the worker's environment"
)]
fn main() -> io::Result<()> {
    if let Some(path) = std::env::var_os("DOUBLE_TEST_VERUS_EDIT") {
        let mut source = OpenOptions::new().append(true).open(path)?;
        writeln!(source, "// Edited during verification.")?;
    }
    io::stdout().write_all(env!("DOUBLE_TEST_VERUS_REPORT").as_bytes())
}
