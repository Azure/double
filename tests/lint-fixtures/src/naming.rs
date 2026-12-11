//! Names in C# casing, such as `HTTPClient` and `GetName`.
// expect-lint: clippy::upper_case_acronyms
// expect-lint: non_snake_case

/// A client that sends HTTP requests.
#[derive(Debug)]
pub struct HTTPClient {
    name: String,
}

impl HTTPClient {
    /// Returns the client's name.
    #[must_use]
    pub fn GetName(&self) -> &str {
        &self.name
    }
}
