//! Long-running operations the service tracks.

use crate::states::State;

/// One tracked operation.
pub struct Operation;

impl Operation {
    /// Reads the state from a status field.
    pub fn parse(status: &str, error: Option<&str>) -> State {
        match status.to_ascii_lowercase().as_str() {
            "succeeded" => State::Succeeded,
            "failed" | "canceled" => State::Failed(error.unwrap_or("no error").to_owned()),
            _ => State::Running,
        }
    }
}
