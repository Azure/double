//! The factory runner: it validates workflows and runs them, step by step, keeping a durable
//! record of each run in a state directory outside the repository.
//!
//! The `runner` program is [`main`]. [`evidence`] gives a run's evidence in the parts
//! `runner summary` prints, so a check can look for each part in a pull request description.
//! [`agent`] reads factory agent definitions the one way the `agent-routing` check and the
//! runner both need.
pub mod agent;
mod cli;
pub mod evidence;
mod isolate;
pub mod pointer;
mod runs_report;
mod schema {
    pub(crate) mod workflow;
    pub(crate) mod yaml;
}
mod run {
    pub(crate) mod clock;
    pub(crate) mod digest;
    pub(crate) mod dispatch;
    pub(crate) mod machine;
    pub(crate) mod quote;
    pub(crate) mod record;
    pub(crate) mod report;
    pub(crate) mod spending;
}
mod validate;

pub use cli::main;
