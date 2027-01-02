//! Measures Azure Double, as `cargo xtask bench`.
//!
//! The task times the startup and the requests of an optimized `azure-double` executable, then
//! runs the state store's benchmark, and prints the median, 90th percentile, minimum, and
//! maximum of each measurement. It is a measurement tool: it fails when a measurement can't be
//! taken, never because one is slow. Continuous integration doesn't run it, because shared
//! runners give timings too noisy to compare.

pub(crate) mod server;

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::{cargo, package};

const USAGE: &str = "Usage: cargo xtask bench [--exe <path>] [--samples <count>] [--table]";
const DEFAULT_SAMPLES: usize = 100;
/// The measurements the store benchmark takes, in the order it prints them in each sample.
const STORE_ROWS: [&str; 5] = [
    "store: put",
    "store: get",
    "store: snapshot",
    "store: restore after one write",
    "store: reset",
];

/// A process the task started. Dropping it ends the process and waits for it, so no path out
/// of the task leaves it running.
#[derive(Debug)]
struct Owned(Child);

impl Drop for Owned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The timings of one measurement, in the order they were taken.
#[derive(Debug)]
struct Measurement {
    name: String,
    samples: Vec<Duration>,
}

/// Collects each measurement's samples, keeping the order in which names first appear.
#[derive(Debug, Default)]
struct Measurements(Vec<Measurement>);

impl Measurements {
    fn add(&mut self, name: &str, sample: Duration) {
        match self
            .0
            .iter_mut()
            .find(|measurement| measurement.name == name)
        {
            Some(measurement) => measurement.samples.push(sample),
            None => self.0.push(Measurement {
                name: name.to_owned(),
                samples: vec![sample],
            }),
        }
    }
}

/// A measurement's median, 90th percentile, minimum, and maximum.
#[derive(Debug, PartialEq, Eq)]
struct Summary {
    median: Duration,
    p90: Duration,
    min: Duration,
    max: Duration,
}

/// The options of one run.
#[derive(Debug)]
struct Options {
    executable: Option<PathBuf>,
    samples: usize,
    table: bool,
}

/// Runs every benchmark and prints the summary table.
///
/// # Errors
///
/// Returns the usage for invalid arguments, or an error when a benchmark can't run.
pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let options = options(args)?;
    let executable = match options.executable {
        Some(executable) => executable,
        None => package::build(&cargo(), &[])?,
    };
    let mut measurements = Measurements::default();
    server::startup(&executable, options.samples, &mut measurements)?;
    server::requests(&executable, options.samples, &mut measurements)?;
    server::first_keys(&executable, options.samples, &mut measurements)?;
    server::signed_in(&executable, options.samples, &mut measurements)?;
    if options.table {
        server::table_requests(&executable, options.samples, &mut measurements)?;
    }
    store(&cargo(), options.samples, &mut measurements)?;
    let mut out = io::stdout().lock();
    out.write_all(table(&measurements).as_bytes())?;
    Ok(())
}

fn options(mut args: impl Iterator<Item = OsString>) -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        executable: None,
        samples: DEFAULT_SAMPLES,
        table: false,
    };
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--table") if !options.table => options.table = true,
            Some("--exe") if options.executable.is_none() => {
                options.executable = Some(args.next().ok_or(USAGE)?.into());
            }
            Some("--samples") => {
                options.samples = args
                    .next()
                    .ok_or(USAGE)?
                    .to_str()
                    .and_then(|count| count.parse::<usize>().ok())
                    // The task expects one row per measurement per sample, so a count whose
                    // row total doesn't fit is invalid too.
                    .filter(|&count| count > 0 && count.checked_mul(STORE_ROWS.len()).is_some())
                    .ok_or(USAGE)?;
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(options)
}

/// Builds the state store's benchmark, runs it, and adds each line it prints as a sample.
///
/// `cargo` only builds the benchmark and has ended before it runs. The task starts the built
/// executable itself, so the benchmark is a process the task ends and waits for.
fn store(
    cargo: &OsStr,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    let mut build = Command::new(cargo);
    build
        .args(["bench", "--locked", "--package", "azure-double-state"])
        .args(["--bench", "store", "--no-run"]);
    let mut benchmark = Command::new(package::run_build(build, "store")?);
    benchmark.arg(samples.to_string());
    store_rows(benchmark, samples, measurements)
}

/// Runs a command that prints the store benchmark's lines and adds each as a sample. Fails
/// unless the command succeeds and prints `samples` samples, each with every row of
/// `STORE_ROWS` once in that order, and nothing else. The command's process has ended when
/// this returns.
fn store_rows(
    mut command: Command,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    let child = command
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start the store benchmark: {error}"))?;
    let mut process = Owned(child);
    let stdout = process
        .0
        .stdout
        .take()
        .ok_or("the store benchmark has no standard output")?;
    let expected = samples * STORE_ROWS.len();
    let mut taken = 0;
    for line in BufReader::new(stdout).lines() {
        let line = line?;
        if taken == expected {
            return Err(format!("the store benchmark printed more than {expected} timings").into());
        }
        let row = STORE_ROWS[taken % STORE_ROWS.len()];
        let nanos = line
            .strip_prefix(row)
            .and_then(|rest| rest.strip_prefix('\t'))
            .and_then(|nanos| nanos.parse().ok())
            .ok_or_else(|| {
                let sample = taken / STORE_ROWS.len() + 1;
                format!("the store benchmark printed `{line}` where sample {sample} times {row}")
            })?;
        measurements.add(row, Duration::from_nanos(nanos));
        taken += 1;
    }
    let status = process.0.wait()?;
    if !status.success() {
        return Err(format!("the store benchmark failed: {status}").into());
    }
    if taken != expected {
        return Err(
            format!("the store benchmark printed {taken} timings, expected {expected}").into(),
        );
    }
    Ok(())
}

/// Summarizes samples by nearest rank: the median is the smallest sample that half of them
/// don't exceed.
fn summary(samples: &[Duration]) -> Option<Summary> {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let (&min, &max) = (sorted.first()?, sorted.last()?);
    let rank = |percent: usize| sorted[(sorted.len() * percent).div_ceil(100) - 1];
    Some(Summary {
        median: rank(50),
        p90: rank(90),
        min,
        max,
    })
}

fn table(measurements: &Measurements) -> String {
    let width = measurements
        .0
        .iter()
        .map(|measurement| measurement.name.len())
        .max()
        .unwrap_or_default();
    let mut table = format!(
        "{:width$}  {:>7}  {:>9}  {:>9}  {:>9}  {:>9}\n",
        "benchmark", "samples", "median", "p90", "min", "max"
    );
    for measurement in &measurements.0 {
        let Some(summary) = summary(&measurement.samples) else {
            continue;
        };
        let _ = writeln!(
            table,
            "{:width$}  {:>7}  {:>9}  {:>9}  {:>9}  {:>9}",
            measurement.name,
            measurement.samples.len(),
            duration(summary.median),
            duration(summary.p90),
            duration(summary.min),
            duration(summary.max),
        );
    }
    table
}

/// Formats a duration in the largest of nanoseconds, microseconds, milliseconds, and seconds
/// that keeps it at 1 or more: whole nanoseconds, microseconds to one decimal, and
/// milliseconds and seconds to two decimals. A value that would round up to 1,000 of a unit is
/// shown in the next unit.
fn duration(duration: Duration) -> String {
    let nanos = duration.as_nanos();
    let micros = duration.as_secs_f64() * 1e6;
    if nanos < 1_000 {
        format!("{nanos} ns")
    } else if micros < 999.95 {
        format!("{micros:.1} µs")
    } else if micros < 999_995.0 {
        format!("{:.2} ms", micros / 1e3)
    } else {
        format!("{:.2} s", micros / 1e6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a command that runs a shell script, and the file the script's process writes its
    /// ID to before anything else. The name keeps each test's file apart.
    #[cfg(unix)]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub(super) fn shell(name: &str, script: &str) -> (Command, PathBuf) {
        let process =
            std::env::temp_dir().join(format!("xtask-bench-{}-{name}", std::process::id()));
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", &format!(r#"echo $$ > "$0"; {script}"#)])
            .arg(&process);
        (command, process)
    }

    /// Whether the process that wrote its ID to the file still exists, running or ended but
    /// not waited for. Removes the file.
    #[cfg(unix)]
    pub(super) fn running(process: &std::path::Path) -> bool {
        let id = std::fs::read_to_string(process).expect("the script wrote its process ID");
        std::fs::remove_file(process).expect("the process ID file is removed");
        Command::new("/bin/sh")
            .args(["-c", r#"kill -0 "$0" 2> /dev/null"#, id.trim()])
            .status()
            .expect("the shell starts")
            .success()
    }

    /// Runs `store_rows` on a shell script that stands in for the store benchmark.
    #[cfg(unix)]
    fn store_rows_of(name: &str, script: &str, samples: usize) -> (Result<(), String>, bool) {
        let (command, process) = shell(name, script);
        let result = store_rows(command, samples, &mut Measurements::default())
            .map_err(|error| error.to_string());
        (result, running(&process))
    }

    /// A script that prints one sample's lines: one for each row but `skip`, and `extra` once
    /// more at the end.
    #[cfg(unix)]
    fn sample(skip: Option<&str>, extra: Option<&str>) -> String {
        let mut script = String::new();
        for row in STORE_ROWS
            .iter()
            .filter(|row| Some(**row) != skip)
            .chain(&extra)
        {
            let _ = write!(script, r"printf '{row}\t7\n'; ");
        }
        script
    }

    #[cfg(unix)]
    #[test]
    fn store_rows_accepts_each_row_once_per_sample() {
        let mut measurements = Measurements::default();
        let (command, process) = shell("complete", &sample(None, None).repeat(2));

        let result = store_rows(command, 2, &mut measurements);

        assert!(result.is_ok(), "{result:?}");
        assert!(!running(&process), "the process still runs");
        let taken: Vec<(&str, usize)> = measurements
            .0
            .iter()
            .map(|measurement| (measurement.name.as_str(), measurement.samples.len()))
            .collect();
        assert_eq!(taken, STORE_ROWS.map(|row| (row, 2)));
    }

    /// A sample that prints a row twice and a later sample that omits it print every row as
    /// often as the samples require, and still fail.
    #[cfg(unix)]
    #[test]
    fn store_rows_fails_when_a_duplicate_row_makes_up_for_an_omitted_one() {
        let script = sample(None, Some("store: reset")) + &sample(Some("store: reset"), None);

        let (result, running) = store_rows_of("duplicate", &script, 2);

        assert_eq!(
            result,
            Err(
                "the store benchmark printed `store: reset\t7` where sample 2 times store: put"
                    .to_owned()
            )
        );
        assert!(!running, "the process still runs");
    }

    #[cfg(unix)]
    #[test]
    fn store_rows_fails_when_too_few_samples_are_printed() {
        let (result, running) = store_rows_of("short", &sample(None, None), 2);

        assert_eq!(
            result,
            Err("the store benchmark printed 5 timings, expected 10".to_owned())
        );
        assert!(!running, "the process still runs");
    }

    #[cfg(unix)]
    #[test]
    fn store_rows_fails_when_too_many_samples_are_printed() {
        let script = sample(None, None).repeat(2) + "exec sleep 600";

        let (result, running) = store_rows_of("long", &script, 1);

        assert_eq!(
            result,
            Err("the store benchmark printed more than 5 timings".to_owned())
        );
        assert!(!running, "the process still runs");
    }

    #[cfg(unix)]
    #[test]
    fn store_rows_fails_when_the_command_fails_after_every_row() {
        let script = sample(None, None) + "exit 3";

        let (result, running) = store_rows_of("failed", &script, 1);

        assert_eq!(
            result,
            Err("the store benchmark failed: exit status: 3".to_owned())
        );
        assert!(!running, "the process still runs");
    }

    fn micros(values: &[u64]) -> Vec<Duration> {
        values.iter().copied().map(Duration::from_micros).collect()
    }

    #[test]
    fn summary_uses_nearest_rank() {
        let samples = micros(&[9, 1, 8, 2, 7, 3, 6, 4, 5, 10]);

        assert_eq!(
            summary(&samples),
            Some(Summary {
                median: Duration::from_micros(5),
                p90: Duration::from_micros(9),
                min: Duration::from_micros(1),
                max: Duration::from_micros(10),
            })
        );
    }

    #[test]
    fn summary_of_one_sample_is_that_sample() {
        let one = Duration::from_micros(42);

        assert_eq!(
            summary(&[one]),
            Some(Summary {
                median: one,
                p90: one,
                min: one,
                max: one,
            })
        );
    }

    #[test]
    fn summary_of_no_samples_is_none() {
        assert_eq!(summary(&[]), None);
    }

    #[test]
    fn durations_use_the_largest_unit_below_them() {
        assert_eq!(duration(Duration::from_nanos(417)), "417 ns");
        assert_eq!(duration(Duration::from_nanos(12_345)), "12.3 µs");
        assert_eq!(duration(Duration::from_micros(8_210)), "8.21 ms");
        assert_eq!(duration(Duration::from_millis(1_500)), "1.50 s");
    }

    #[test]
    fn a_duration_that_would_round_to_1000_uses_the_next_unit() {
        assert_eq!(duration(Duration::from_nanos(999)), "999 ns");
        assert_eq!(duration(Duration::from_nanos(1_000)), "1.0 µs");
        assert_eq!(duration(Duration::from_nanos(999_940)), "999.9 µs");
        assert_eq!(duration(Duration::from_nanos(999_960)), "1.00 ms");
        assert_eq!(duration(Duration::from_micros(999_994)), "999.99 ms");
        assert_eq!(duration(Duration::from_micros(999_996)), "1.00 s");
    }

    #[test]
    fn measurements_keep_the_order_names_first_appear() {
        let mut measurements = Measurements::default();
        measurements.add("b", Duration::from_micros(1));
        measurements.add("a", Duration::from_micros(2));
        measurements.add("b", Duration::from_micros(3));

        let table = table(&measurements);
        let rows: Vec<&str> = table.lines().skip(1).collect();

        assert_eq!(rows.len(), 2, "{table}");
        assert!(
            rows[0].starts_with("b ") && rows[0].contains("  2  "),
            "{table}"
        );
        assert!(
            rows[1].starts_with("a ") && rows[1].contains("  1  "),
            "{table}"
        );
    }
}
