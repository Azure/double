//! The evidence check reads a run's record and a pull request description, and passes only when
//! the description shows each command the record keeps, the state the run ended in, and each
//! action taken after it ended with a commit the pull request adds. Each test builds a Git
//! repository and a state directory, and runs the check from the repository.
#![cfg(test)]

mod commands;
mod commits;
mod description;
mod sections;
mod support;
