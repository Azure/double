//! `Option` used as a nullable reference, the C# `null` habit.
// expect-lint: clippy::option_option
// expect-lint: clippy::ref_option

/// A setting that is unset, set to nothing, or set to a value.
#[derive(Debug)]
pub struct Setting {
    /// The setting's value.
    pub value: Option<Option<String>>,
}

/// Returns the length of a name that may be absent.
#[must_use]
pub fn name_length(name: &Option<String>) -> usize {
    name.as_ref().map_or(0, String::len)
}
