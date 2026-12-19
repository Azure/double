//! The plain test harness that the factory's test binaries share. Each binary also plays the
//! programs its tests start, so it keeps its own entry point and hands its tests to [`main`].
//!
//! The harness reads the libtest options that `cargo test` passes on: name filters, `--exact`,
//! `--skip`, `--list`, `--ignored`, and the worker count from `--test-threads` or `RUST_TEST_THREADS`. It
//! accepts other libtest options and ignores them. It also ignores an option that libtest doesn't
//! have, where libtest fails. Every argument after `--` is a name filter.

use std::{
    env, panic,
    process::ExitCode,
    slice,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

/// A test, by name.
pub(crate) type Test = (&'static str, fn());

/// What the command line asks the harness to do.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    /// Print the selected tests instead of running them.
    pub(crate) list: bool,
    /// A filter or skip matches only a test with exactly that name.
    pub(crate) exact: bool,
    /// Select only ignored tests. This harness registers no tests as ignored.
    ignored_only: bool,
    /// Run only tests whose names contain one of these.
    pub(crate) filters: Vec<String>,
    /// Leave out tests whose names contain one of these.
    pub(crate) skip: Vec<String>,
    /// How many tests run at once, if the command line or `RUST_TEST_THREADS` says.
    pub(crate) threads: Option<usize>,
}

impl Options {
    /// Reads `args` as libtest does, with `env_threads` as the value of `RUST_TEST_THREADS`. A
    /// worker count on the command line wins over the variable. Options end at `--`.
    ///
    /// # Errors
    ///
    /// Returns a message naming the option when a worker count isn't a positive number or an
    /// option is missing its value.
    pub(crate) fn parse(args: &[String], env_threads: Option<&str>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            if arg == "--" {
                options.filters.extend(rest.cloned());
                break;
            }
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with('-') => (name, Some(value)),
                _ => (arg.as_str(), None),
            };
            match name {
                "--test-threads" => {
                    options.threads = Some(count(name, value(name, inline, &mut rest)?)?);
                }
                "--skip" => options
                    .skip
                    .push(value(name, inline, &mut rest)?.to_owned()),
                "--color" | "--format" | "--logfile" | "--shuffle-seed" | "-Z" => {
                    value(name, inline, &mut rest)?;
                }
                "--list" => options.list = true,
                "--exact" => options.exact = true,
                "--ignored" => options.ignored_only = true,
                _ if name.starts_with('-') => {}
                _ => options.filters.push(arg.clone()),
            }
        }
        if options.threads.is_none()
            && let Some(threads) = env_threads
        {
            options.threads = Some(count("RUST_TEST_THREADS", threads)?);
        }
        Ok(options)
    }

    /// Whether the test called `name` runs.
    pub(crate) fn selects(&self, name: &str) -> bool {
        let matches = |pattern: &String| {
            if self.exact {
                name == pattern
            } else {
                name.contains(pattern.as_str())
            }
        };
        !self.ignored_only
            && (self.filters.is_empty() || self.filters.iter().any(matches))
            && !self.skip.iter().any(matches)
    }
}

/// The value of option `name`: after its `=`, otherwise the next argument.
fn value<'a>(
    name: &str,
    inline: Option<&'a str>,
    rest: &mut slice::Iter<'a, String>,
) -> Result<&'a str, String> {
    inline
        .or_else(|| rest.next().map(String::as_str))
        .ok_or_else(|| format!("`{name}` needs a value"))
}

/// A worker count that `source` gives as `value`.
fn count(source: &str, value: &str) -> Result<usize, String> {
    match value.parse() {
        Ok(count) if count > 0 => Ok(count),
        _ => Err(format!(
            "`{source}` must be a positive whole number, not `{value}`"
        )),
    }
}

/// Runs the tests that `args` select from `tests`, as libtest would, and reports each result.
#[expect(
    clippy::print_stderr,
    reason = "A plain harness reports a command-line error on standard error, as libtest does."
)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn main(tests: &[Test], args: &[String]) -> ExitCode {
    let env_threads = env::var("RUST_TEST_THREADS").ok();
    let processors = thread::available_parallelism().map_or(1, usize::from);
    let report = |line: &str| println!("{line}");
    match run(tests, args, env_threads.as_deref(), processors, report) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Lists or runs the tests that `args` select from `tests` and hands each line of the result to
/// `report`. `env_threads` is the value of `RUST_TEST_THREADS`. The tests run on `default_threads`
/// threads when neither `args` nor `env_threads` gives a worker count. Returns whether no test
/// failed.
///
/// # Errors
///
/// Returns the message from [`Options::parse`] when it can't read `args` or `env_threads`.
pub(crate) fn run(
    tests: &[Test],
    args: &[String],
    env_threads: Option<&str>,
    default_threads: usize,
    report: fn(&str),
) -> Result<bool, String> {
    let options = Options::parse(args, env_threads)?;
    let selected: Vec<&Test> = tests
        .iter()
        .filter(|(name, _)| options.selects(name))
        .collect();
    if options.list {
        for (name, _) in &selected {
            report(&format!("{name}: test"));
        }
        return Ok(true);
    }
    report(&format!("running {} tests", selected.len()));
    let threads = options.threads.unwrap_or(default_threads);
    let failed = run_all(&selected, threads, report);
    let passed = selected.len() - failed.len();
    report(&format!(
        "test result: {passed} passed; {} failed",
        failed.len()
    ));
    Ok(failed.is_empty())
}

/// Runs the tests on `threads` threads, hands each result to `report`, and returns the names of
/// those that failed, in the order the tests are listed. Each test keeps its files in a folder of
/// its own, so the tests share nothing but the processors.
fn run_all(tests: &[&Test], threads: usize, report: fn(&str)) -> Vec<&'static str> {
    let next = AtomicUsize::new(0);
    let mut failed: Vec<usize> = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(tests.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut failed = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some((name, test)) = tests.get(index) else {
                            return failed;
                        };
                        let outcome = panic::catch_unwind(test);
                        let result = if outcome.is_ok() { "ok" } else { "FAILED" };
                        report(&format!("test {name} ... {result}"));
                        if outcome.is_err() {
                            failed.push(index);
                        }
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect()
    });
    failed.sort_unstable();
    failed.into_iter().map(|index| tests[index].0).collect()
}
