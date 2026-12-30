//! The named pipe rule: only the shared test helper makes a named pipe. The helper's guard removes
//! the pipe when it goes out of scope, including during panic unwinding. A leftover pipe can block
//! a tool that opens it for reading in blocking mode.

use std::path::Path;

use super::Finding;

/// The helper that makes a named pipe and removes it.
pub(super) const HELPER: &str = "xtask/tests/support/pipe.rs";

/// The program that makes a named pipe, written so that this file doesn't break the rule.
const PROGRAM: &str = concat!("mk", "fifo");

/// What the rule reads of a tracked path.
pub(super) fn applies(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "rs")
        && path != HELPER
}

/// A finding for each line of the Rust source `text` that names the program in a string.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    let quoted = format!("\"{PROGRAM}\"");
    text.lines()
        .enumerate()
        .filter(|(_, line)| line.contains(&quoted))
        .map(|(index, _)| {
            Finding::error(
                path,
                index + 1,
                format!(
                    "This line contains the quoted program name `{PROGRAM}`. Use `Pipe::make` from {HELPER} to create named pipes in tests."
                ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(path: &str, text: &str) -> Vec<String> {
        if !applies(path) {
            return Vec::new();
        }
        check(path, text).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_source_that_runs_the_program_fails_on_that_line() {
        let text = format!("fn pipe() {{\n    Command::new(\"{PROGRAM}\");\n}}\n");
        let found = messages("tests/pipe.rs", &text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("tests/pipe.rs:2:"), "{found:?}");
        assert!(found[0].contains("Pipe::make"), "{found:?}");
    }

    #[test]
    fn the_helper_and_other_files_pass() {
        let text = format!("Command::new(\"{PROGRAM}\");\n");
        assert_eq!(messages(HELPER, &text), Vec::<String>::new());
        assert_eq!(messages("docs/xtask.md", &text), Vec::<String>::new());
    }

    #[test]
    fn a_comment_that_names_the_program_passes() {
        let text = format!("// The test needs {PROGRAM} on PATH.\n");
        assert_eq!(messages("tests/pipe.rs", &text), Vec::<String>::new());
    }
}
