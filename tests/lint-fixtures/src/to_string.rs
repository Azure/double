//! `to_string` written by hand, the C# `ToString()` override habit.
// expect-lint: clippy::inherent_to_string
// expect-lint: clippy::to_string_trait_impl

/// A resource group name.
#[derive(Debug)]
pub struct ResourceGroup(pub String);

impl ToString for ResourceGroup {
    fn to_string(&self) -> String {
        self.0.clone()
    }
}

/// A subscription identifier.
#[derive(Debug)]
pub struct Subscription(pub String);

impl Subscription {
    /// Returns the identifier as text.
    #[must_use]
    pub fn to_string(&self) -> String {
        self.0.clone()
    }
}
