//! Polls a long-running operation until it finishes.

/// The states an operation reports.
pub enum State {
    Running,
    Succeeded,
    Failed(String),
}

/// Reads the state from a status field.
pub fn parse(status: &str, error: Option<&str>) -> State {
    match status.to_ascii_lowercase().as_str() {
        "succeeded" => State::Succeeded,
        "failed" | "canceled" => State::Failed(error.unwrap_or("no error").to_owned()),
        _ => State::Running,
    }
}
