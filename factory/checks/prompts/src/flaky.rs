//! Whether the check may run a failed package build once more: only when every test that failed
//! is one the run's commits left alone, so a test the build added or changed fails the package on
//! its first failure.
use crate::late::{changed, commit_id, git, text_at};
use std::{collections::BTreeSet, path::Path};

/// What starts the list of flaky tests that ends a report line.
const MARKER: &str = "Flaky tests: ";

/// What cargo adds to its error when a test program ends without the test harness's own status
/// for failed tests, 101, as when a test ends the process.
const ENDED: &str = "process didn't exit successfully";

/// Why a list of failing tests can't be used.
const MISMATCH: &str = "its list of failing tests doesn't match the number it says failed";

/// The failing tests of a run that printed `stdout` and `stderr`, each with the file that defines
/// it, when no Rust file the run's commits changed since `base`, the target base's commit, names
/// one of them.
/// Otherwise why the check can't tell that the tests are unchanged. The test harness gives a
/// test's path within its test program and not the file, so every file that names the test's
/// function counts: a changed file that only names it is taken for a change to the test.
/// A test that a macro defines has no `fn` line, so the check can't find its file.
pub(crate) fn unchanged(
    root: &Path,
    base: &str,
    stdout: &str,
    stderr: &str,
) -> Result<Vec<String>, String> {
    if stderr.contains(ENDED) {
        return Err("a test program ended before it reported its results".to_owned());
    }
    let names = failing(stdout)?;
    if !commit_id(base) {
        return Err(
            "the check has no target base commit to compare its failing tests with".to_owned(),
        );
    }
    let changed: BTreeSet<String> = changed(root, base, "HEAD")?.into_iter().collect();
    names
        .into_iter()
        .map(|name| {
            let function = name.rsplit("::").next().unwrap_or(name);
            let unknown = || format!("the check can't find the file that defines `{name}`");
            // A documentation test's name holds a path and a line number, not a function. The
            // name also goes into a draft issue, so no other text may stand in for one.
            if function.is_empty() || !is_name(name) {
                return Err(unknown());
            }
            let found = git(
                root,
                &[
                    "-c",
                    "core.quotepath=off",
                    "grep",
                    "--name-only",
                    "--word-regexp",
                    "--fixed-strings",
                    "-e",
                    function,
                    "HEAD",
                    "--",
                    "*.rs",
                ],
            )
            // `git grep` fails when no file matches.
            .map_err(|_no_match| unknown())?;
            let found = String::from_utf8_lossy(&found);
            let mut files = Vec::new();
            for file in found.lines().filter_map(|line| line.strip_prefix("HEAD:")) {
                if changed.contains(file) {
                    return Err(format!(
                        "the build added or changed `{file}`, which names `{name}`"
                    ));
                }
                if text_at(root, "HEAD", file)?
                    .is_some_and(|text| text.contains(&format!("fn {function}(")))
                {
                    if !is_path(file) {
                        return Err(unknown());
                    }
                    files.push(format!("`{file}`"));
                }
            }
            if files.is_empty() {
                return Err(unknown());
            }
            Ok(format!("`{name}` in {}", files.join(" or ")))
        })
        .collect()
}

/// The failing tests that the test harness lists by name under `failures:`, or why the list can't
/// be used. The harness prints the list and then a result line that counts the failures. A list
/// with no result line, or with another count, may be incomplete or a test's own output. A test
/// that writes past the harness's capture can print a whole false list and result line and end its
/// process before the harness prints its own. [`unchanged`] refuses that by what cargo prints,
/// unless the test ends the process with the harness's own status.
fn failing(stdout: &str) -> Result<BTreeSet<&str>, String> {
    let mut names = BTreeSet::new();
    let mut list = Vec::new();
    let mut listed = false;
    for line in stdout.lines() {
        if let Some(counts) = line.strip_prefix("test result: FAILED. ") {
            let count = counts
                .split("; ")
                .find_map(|part| part.strip_suffix(" failed")?.parse::<usize>().ok());
            if list.is_empty() || count != Some(list.len()) {
                return Err(MISMATCH.to_owned());
            }
            names.extend(list.drain(..));
        } else if line == "failures:" || line.starts_with("test result: ok. ") {
            list.clear();
        }
        match line.strip_prefix("    ") {
            Some(name) if listed => list.push(name),
            _ => listed = line == "failures:",
        }
    }
    if !list.is_empty() {
        return Err(MISMATCH.to_owned());
    }
    if names.is_empty() {
        return Err("it named no failing test".to_owned());
    }
    Ok(names)
}

/// The entries of `tests`, as [`unchanged`] gives them, that a later run which printed `stdout`
/// doesn't list as failing.
pub(crate) fn unlisted(tests: &[String], stdout: &str) -> Vec<String> {
    let again = failing(stdout).unwrap_or_default();
    tests
        .iter()
        .filter(|entry| {
            entry
                .split('`')
                .nth(1)
                .is_none_or(|name| !again.contains(name))
        })
        .cloned()
        .collect()
}

/// The end of a report line that names `tests`, which [`reported`] reads back.
pub(crate) fn listed(tests: &[String]) -> String {
    format!("{MARKER}{}.", tests.join(", "))
}

/// The flaky tests a report line ends with, as [`listed`] wrote them. Empty for any other line,
/// and for one with an entry [`unchanged`] can't have given.
pub(crate) fn reported(line: &str) -> Vec<String> {
    let Some(tests) = line
        .split_once(MARKER)
        .and_then(|(_, tests)| tests.strip_suffix('.'))
    else {
        return Vec::new();
    };
    let tests: Vec<String> = tests.split(", ").map(str::to_owned).collect();
    if tests.iter().all(|entry| is_entry(entry)) {
        tests
    } else {
        Vec::new()
    }
}

/// Whether `text` is an entry [`unchanged`] can give: a test's name and the files that may define
/// it, each in backticks and made only of the characters a name or a path may have.
fn is_entry(text: &str) -> bool {
    let quoted = |text: &str, allowed: fn(&str) -> bool| {
        text.strip_prefix('`')
            .and_then(|text| text.strip_suffix('`'))
            .is_some_and(allowed)
    };
    text.split_once(" in ").is_some_and(|(name, files)| {
        quoted(name, is_name) && files.split(" or ").all(|file| quoted(file, is_path))
    })
}

/// Whether `name` has only the characters of a test's path within its test program.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
}

/// Whether `path` is relative, stays in the repository, and has only the characters this
/// repository's Rust file paths have.
fn is_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.split('/').any(|part| part == "..")
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./-".contains(c))
}

#[cfg(test)]
mod tests {
    use super::{failing, listed, reported, unchanged, unlisted};
    use std::path::Path;

    /// What the test harness prints when `names` fail.
    fn printed(names: &[&str]) -> String {
        let list: String = names
            .iter()
            .fold(String::new(), |list, name| list + "    " + name + "\n");
        format!(
            "failures:\n{list}\ntest result: FAILED. 2 passed; {} failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n",
            names.len()
        )
    }

    /// A run whose test process died lists no failing test. Indented lines of a test's own output
    /// aren't taken for names.
    #[test]
    fn a_test_s_own_output_names_no_failing_test() {
        let stdout =
            "running 1 test\nfailures:\n\n---- tests::aborts stdout ----\n    indented output\n";
        let error = failing(stdout).unwrap_err();
        assert!(error.contains("named no failing test"), "{error}");
        let named = format!("{stdout}\n{}", printed(&["tests::late"]));
        assert_eq!(
            failing(&named).unwrap().into_iter().collect::<Vec<_>>(),
            ["tests::late"]
        );
    }

    /// A list the harness's result line doesn't confirm may leave out the test that failed, so it
    /// names nothing. A list a test printed doesn't replace the harness's own.
    #[test]
    fn a_missing_or_false_list_is_refused() {
        let list = "failures:\n    tests::old\n\n";
        let result = |failed: &str| format!("test result: FAILED. 0 passed; {failed}; 0 ignored\n");
        for stdout in [
            list.to_owned(),
            result("1 failed"),
            format!("{list}{}", result("2 failed")),
            format!("{list}{}", result("some failed")),
            format!("{list}failures:\n\n{}", result("1 failed")),
            format!("{}{list}", printed(&["tests::late"])),
        ] {
            let error = failing(&stdout).unwrap_err();
            assert!(error.contains("doesn't match"), "{error}:\n{stdout}");
        }
        let both = format!("{}{}", printed(&["tests::old"]), printed(&["tests::new"]));
        assert_eq!(
            failing(&both).unwrap().into_iter().collect::<Vec<_>>(),
            ["tests::new", "tests::old"]
        );
        let passed = format!(
            "{list}test result: ok. 1 passed; 0 failed; 0 ignored\n{}",
            printed(&["tests::new"])
        );
        assert_eq!(
            failing(&passed).unwrap().into_iter().collect::<Vec<_>>(),
            ["tests::new"]
        );
    }

    /// Without the target base's commit, or with a documentation test, whose name isn't a
    /// function's, the check can't tell that a test is unchanged.
    #[test]
    fn a_test_the_check_cannot_trace_is_not_unchanged() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let error = unchanged(root, "", &printed(&["tests::late"]), "").unwrap_err();
        assert!(error.contains("no target base commit"), "{error}");
        let head = crate::late::git(root, &["rev-parse", "HEAD"]).unwrap();
        let head = String::from_utf8(head).unwrap();
        for name in ["src/lib.rs - answer (line 3)", "see @someone::late"] {
            let error = unchanged(root, head.trim(), &printed(&[name]), "").unwrap_err();
            assert!(error.contains("can't find the file"), "{error}");
        }
    }

    /// Only the tests a second failing run doesn't list are left over from the first.
    #[test]
    fn a_failure_the_second_run_does_not_list_is_kept() {
        let tests = ["`tests::a` in `src/a.rs`", "`tests::b` in `src/b.rs`"].map(str::to_owned);
        assert_eq!(unlisted(&tests, &printed(&["tests::a"])), tests[1..]);
        assert_eq!(unlisted(&tests, "error: could not compile"), tests);
    }

    /// The report line gives back the tests it was written with, and nothing else is read as one.
    #[test]
    fn a_report_line_gives_back_its_tests() {
        let tests =
            ["`tests::a` in `src/a.rs`", "`b` in `x/b.rs` or `y-z/b.rs`"].map(str::to_owned);
        assert_eq!(reported(&format!("It failed. {}", listed(&tests))), tests);
        for line in [
            "It failed.",
            "Flaky tests: .",
            "Flaky tests: `a` in `src/a.rs`",
            "Flaky tests: `a` in `src/a.rs` @someone.",
            "Flaky tests: `a b` in `src/a.rs`.",
            "Flaky tests: `a` in `src/a.rs`, $(id).",
            "Flaky tests: `a` in `/src/a.rs`.",
            "Flaky tests: `a` in `../someone/a.rs`.",
        ] {
            assert!(reported(line).is_empty(), "{line}");
        }
    }
}
