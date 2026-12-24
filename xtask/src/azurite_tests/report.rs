//! Reads `expected.toml` and Mocha's JSON reports, and compares them.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;

use serde_json::Value;

/// What `expected.toml` says about one test file, by each test's full title.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Listed {
    /// Tests that must pass.
    pass: BTreeSet<String>,
    /// Tests whose pass doesn't show correct behavior, so they may pass or fail.
    unproven: BTreeSet<String>,
}

/// The content of `expected.toml`.
#[derive(Debug, Default)]
pub(super) struct Expected {
    /// The test files that run.
    pub(super) files: BTreeMap<String, Listed>,
    /// The test files that don't run.
    not_run: BTreeSet<String>,
}

impl Expected {
    pub(super) fn parse(text: &str) -> Result<Self, Box<dyn Error>> {
        let mut table: toml::Table = text.parse()?;
        let mut expected = Self {
            not_run: titles(table.remove("not_run"), "not_run")?,
            files: BTreeMap::new(),
        };
        for (file, value) in table {
            let toml::Value::Table(mut entries) = value else {
                return Err(format!("expected.toml: {file} is not a table").into());
            };
            let listed = Listed {
                pass: titles(entries.remove("pass"), &file)?,
                unproven: titles(entries.remove("unproven"), &file)?,
            };
            if let Some(key) = entries.keys().next() {
                return Err(format!("expected.toml: {file} has the unknown key {key}").into());
            }
            if let Some(title) = listed.pass.intersection(&listed.unproven).next() {
                return Err(
                    format!("expected.toml: {file} lists {title} in pass and unproven").into(),
                );
            }
            expected.files.insert(file, listed);
        }
        Ok(expected)
    }

    /// The differences between the test files that `expected.toml` names and `found`.
    pub(super) fn unaccounted(&self, found: &[String]) -> Vec<String> {
        let named: BTreeSet<&String> = self.files.keys().chain(&self.not_run).collect();
        let found: BTreeSet<&String> = found.iter().collect();
        let new = found.difference(&named).map(|file| {
            format!(
                "{file}: Azurite has this test file and expected.toml doesn't name it. Add a \
                 table for it, or add it to not_run."
            )
        });
        let gone = named.difference(&found).map(|file| {
            format!("{file}: Azurite has no such test file. Remove it from expected.toml.")
        });
        new.chain(gone).collect()
    }
}

/// The strings of an optional array, each of them once.
fn titles(value: Option<toml::Value>, context: &str) -> Result<BTreeSet<String>, Box<dyn Error>> {
    let Some(value) = value else {
        return Ok(BTreeSet::new());
    };
    let wrong = || format!("expected.toml: {context} takes arrays of strings");
    let mut titles = BTreeSet::new();
    for item in value.as_array().ok_or_else(wrong)? {
        let title = item.as_str().ok_or_else(wrong)?;
        if !titles.insert(title.to_owned()) {
            return Err(format!("expected.toml: {context} repeats {title}").into());
        }
    }
    Ok(titles)
}

/// The outcome of each test that one Mocha report holds. Two tests with one title share an
/// outcome, and pass only when both pass.
#[derive(Debug, Default)]
pub(super) struct Results {
    passed: BTreeSet<String>,
    /// Each failed title with the first line of its error.
    failed: BTreeMap<String, String>,
    skipped: BTreeSet<String>,
}

impl Results {
    pub(super) fn parse(json: &str) -> Result<Self, String> {
        let report: Value = serde_json::from_str(json)
            .map_err(|error| format!("Mocha's report is not JSON: {error}"))?;
        let list = |key: &str| {
            report[key]
                .as_array()
                .ok_or_else(|| format!("Mocha's report has no {key} array."))
        };
        let title = |test: &Value| test["fullTitle"].as_str().unwrap_or_default().to_owned();
        let failed: BTreeMap<String, String> = list("failures")?
            .iter()
            .map(|test| {
                let message = test["err"]["message"].as_str().unwrap_or_default();
                let line = message.lines().next().unwrap_or_default();
                (title(test), line.to_owned())
            })
            .collect();
        let skipped: BTreeSet<String> = list("pending")?.iter().map(title).collect();
        let passed: BTreeSet<String> = list("passes")?
            .iter()
            .map(title)
            .filter(|title| !failed.contains_key(title) && !skipped.contains(title))
            .collect();
        if passed.is_empty() && failed.is_empty() && skipped.is_empty() {
            return Err("Mocha ran no test.".to_owned());
        }
        Ok(Self {
            passed,
            failed,
            skipped,
        })
    }

    pub(super) fn summary(&self) -> String {
        format!(
            "{} passed, {} failed, {} skipped",
            self.passed.len(),
            self.failed.len(),
            self.skipped.len()
        )
    }
}

/// Counts over every file that reported results.
#[derive(Debug, Default)]
pub(super) struct Totals {
    passed: usize,
    failed: usize,
    skipped: usize,
    listed: usize,
    unproven: usize,
}

impl Totals {
    pub(super) fn add(&mut self, results: &Results, listed: &Listed) {
        self.passed += results.passed.len();
        self.failed += results.failed.len();
        self.skipped += results.skipped.len();
        self.listed += results.passed.intersection(&listed.pass).count();
        self.unproven += results.passed.intersection(&listed.unproven).count();
    }
}

impl fmt::Display for Totals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            passed,
            failed,
            skipped,
            listed,
            unproven,
        } = self;
        write!(
            f,
            "Tests: {passed} passed, {failed} failed, {skipped} skipped. Of the passes, {listed} \
             are listed in pass and {unproven} in unproven."
        )
    }
}

/// What differs between one file's `listed` tests and its `results`.
pub(super) fn compare(
    file: &str,
    listed: &Listed,
    results: Result<Results, String>,
) -> Vec<String> {
    let results = match results {
        Ok(results) => results,
        Err(error) => return vec![format!("{file}: {error}")],
    };
    let mut failures = Vec::new();
    for title in listed.pass.difference(&results.passed) {
        let outcome = match results.failed.get(title) {
            Some(error) => format!("it failed: {error}"),
            None => "it did not run".to_owned(),
        };
        failures.push(format!(
            "{file}: \"{title}\" is listed as passing, but {outcome}"
        ));
    }
    for title in &results.passed {
        if !listed.pass.contains(title) && !listed.unproven.contains(title) {
            failures.push(format!(
                "{file}: \"{title}\" passes and is not listed. Add it to pass in expected.toml, \
                 or to unproven if the pass doesn't show correct behavior."
            ));
        }
    }
    for title in &listed.unproven {
        if !results.passed.contains(title)
            && !results.failed.contains_key(title)
            && !results.skipped.contains(title)
        {
            failures.push(format!(
                "{file}: \"{title}\" is listed as unproven, but no such test ran. Remove it."
            ));
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const EXPECTED: &str = r#"
not_run = ["blob/https.test.ts"]

["blob/a.test.ts"]
pass = ["A creates", "A deletes"]
unproven = ["A refuses"]
"#;

    fn report(passes: &[&str], failures: &[&str], pending: &[&str]) -> Result<Results, String> {
        let tests = |titles: &[&str]| {
            titles
                .iter()
                .map(|title| json!({ "fullTitle": title, "err": { "message": "boom\nat x" } }))
                .collect::<Vec<_>>()
        };
        Results::parse(
            &json!({
                "passes": tests(passes),
                "failures": tests(failures),
                "pending": tests(pending),
            })
            .to_string(),
        )
    }

    fn differences(results: Result<Results, String>) -> Vec<String> {
        let expected = Expected::parse(EXPECTED).expect("the list is valid");
        compare("blob/a.test.ts", &expected.files["blob/a.test.ts"], results)
    }

    #[test]
    fn accepts_listed_passes_and_either_outcome_of_an_unproven_test() {
        for results in [
            report(&["A creates", "A deletes", "A refuses"], &["B"], &["C"]),
            report(&["A creates", "A deletes"], &["A refuses"], &[]),
        ] {
            assert_eq!(differences(results), [""; 0]);
        }
    }

    #[test]
    fn reports_regressions_new_passes_and_stale_entries() {
        let failures = differences(report(&["B"], &["A creates"], &[]));
        assert_eq!(failures.len(), 4, "{failures:?}");
        assert!(failures[0].ends_with("but it failed: boom"), "{failures:?}");
        assert!(failures[1].ends_with("but it did not run"), "{failures:?}");
        assert!(failures[2].contains("\"B\" passes and is not listed"));
        assert!(failures[3].contains("no such test ran"), "{failures:?}");
    }

    #[test]
    fn a_title_passes_only_when_each_test_with_it_passes() {
        let failures = differences(report(
            &["A creates", "A deletes", "A refuses"],
            &["A creates"],
            &[],
        ));
        assert_eq!(failures.len(), 1, "{failures:?}");
    }

    #[test]
    fn refuses_a_report_without_tests() {
        for results in [
            report(&[], &[], &[]),
            Results::parse("not JSON"),
            Results::parse("{}"),
        ] {
            assert_eq!(differences(results).len(), 1);
        }
    }

    #[test]
    fn reports_test_files_that_the_list_does_not_account_for() {
        let expected = Expected::parse(EXPECTED).expect("the list is valid");
        let failures = expected.unaccounted(&["blob/a.test.ts".into(), "queue/new.test.ts".into()]);
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert!(failures[0].starts_with("queue/new.test.ts:"));
        assert!(failures[1].starts_with("blob/https.test.ts:"));
    }

    #[test]
    fn refuses_a_list_that_is_wrong() {
        for text in [
            "not_run = 1",
            "a = 1",
            "[a]\nother = []",
            "[a]\npass = [1]",
            "[a]\npass = [\"t\", \"t\"]",
            "[a]\npass = [\"t\"]\nunproven = [\"t\"]",
        ] {
            assert!(Expected::parse(text).is_err(), "{text}");
        }
    }
}
