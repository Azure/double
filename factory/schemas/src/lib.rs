//! Check a specification pack and derive one coverage matrix row per scenario.
//!
//! The `factory-schemas` command reads a pack on standard input and calls [`check`]. The factory's
//! step checks call it directly, so a step refuses the same packs acceptance refuses, with the
//! same message.
mod matrix;
mod pack;

use serde_json::Value;

/// Checks the pack JSON in `pack` and returns its checked matrix rows.
///
/// Each row holds the `scenario` ID, its evidence `level`, its open `investigation` if any, and
/// the scenario as `evidence`.
///
/// # Errors
///
/// Returns why the pack is invalid: a JSON or shape error, or `<case id>: <reason>` for the
/// first scenario the matrix refuses.
pub fn check(pack: &str) -> Result<Vec<Value>, String> {
    let pack = serde_json::from_str(pack).map_err(|error| error.to_string())?;
    let rows = matrix::checked(&pack)?;
    rows.iter()
        .map(|row| serde_json::to_value(row).map_err(|error| error.to_string()))
        .collect()
}
