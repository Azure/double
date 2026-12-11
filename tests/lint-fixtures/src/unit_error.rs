//! A failure that carries no information, the C# `bool TryParse` habit.
// expect-lint: clippy::result_unit_err

/// Parses a region name.
///
/// # Errors
///
/// Returns `Err(())` when `text` is empty.
pub fn parse_region(text: &str) -> Result<String, ()> {
    if text.is_empty() {
        Err(())
    } else {
        Ok(text.to_owned())
    }
}
