//! Operation states.

/// The states an operation reports.
pub enum State {
    Running,
    Succeeded,
    Failed(String),
}
