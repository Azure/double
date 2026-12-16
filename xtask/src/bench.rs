//! Measures Azure Double, as `cargo xtask bench`.
//!
//! The task times the startup and the requests of an optimized `azure-double` executable, then
//! runs the state store's benchmark, and prints the median, 90th percentile, minimum, and maximum
//! of each measurement. It only reports: it fails when a measurement can't be taken, never
//! because one is slow. Continuous integration doesn't run it, because shared runners give
//! timings too noisy to compare.

mod server;

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::{cargo, package};

const USAGE: &str = "Usage: cargo xtask bench [--exe <path>] [--samples <count>]";
const DEFAULT_SAMPLES: usize = 100;
/// The measurements the store benchmark takes, each once per sample.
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
        None => package::build(&[])?,
    };
    let mut measurements = Measurements::default();
    server::startup(&executable, options.samples, &mut measurements)?;
    server::requests(&executable, options.samples, &mut measurements)?;
    server::first_keys(&executable, options.samples, &mut measurements)?;
    store(&cargo(), options.samples, &mut measurements)?;
    let mut out = io::stdout().lock();
    out.write_all(table(&measurements).as_bytes())?;
    Ok(())
}

fn options(mut args: impl Iterator<Item = OsString>) -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        executable: None,
        samples: DEFAULT_SAMPLES,
    };
    while let Some(arg) = args.next() {
        match (arg.to_str(), args.next()) {
            (Some("--exe"), Some(path)) if options.executable.is_none() => {
                options.executable = Some(path.into());
            }
            (Some("--samples"), Some(count)) => {
                options.samples = count
                    .to_str()
                    .and_then(|count| count.parse().ok())
                    .filter(|&count| count > 0)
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
    let mut benchmark = Command::new(package::built(build, "store")?);
    benchmark.arg(samples.to_string());
    store_rows(benchmark, samples, measurements)
}

/// Runs a command that prints the store benchmark's lines and adds each as a sample. Fails
/// unless the command succeeds and prints each of `STORE_ROWS` `samples` times and nothing
/// else. The command's process has ended when this returns.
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
    let mut counts = [0; STORE_ROWS.len()];
    for line in BufReader::new(stdout).lines() {
        let line = line?;
        let (row, nanos) = line
            .split_once('\t')
            .and_then(|(name, nanos)| {
                let row = STORE_ROWS.iter().position(|row| *row == name)?;
                Some((row, nanos.parse().ok()?))
            })
            .ok_or_else(|| format!("unexpected line from the store benchmark: {line}"))?;
        counts[row] += 1;
        measurements.add(STORE_ROWS[row], Duration::from_nanos(nanos));
    }
    let status = process.0.wait()?;
    if !status.success() {
        return Err(format!("the store benchmark failed: {status}").into());
    }
    for (row, count) in STORE_ROWS.iter().zip(counts) {
        if count != samples {
            return Err(format!(
                "the store benchmark printed {count} samples of {row}, expected {samples}"
            )
            .into());
        }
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

/// Formats a duration with three significant digits in the largest unit below it.
fn duration(duration: Duration) -> String {
    let micros = duration.as_secs_f64() * 1e6;
    if micros < 1.0 {
        format!("{} ns", duration.as_nanos())
    } else if micros < 1_000.0 {
        format!("{micros:.1} µs")
    } else if micros < 1_000_000.0 {
        format!("{:.2} ms", micros / 1e3)
    } else {
        format!("{:.2} s", micros / 1e6)
    }
}

/// Measures real elapsed time for a benchmark.
#[derive(Debug, Clone, Copy)]
struct Stopwatch(Instant);

impl Stopwatch {
    #[expect(
        clippy::disallowed_methods,
        reason = "A benchmark measures real elapsed time, which no injected clock models."
    )]
    fn start() -> Self {
        Self(Instant::now())
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "A benchmark measures real elapsed time, which no injected clock models."
    )]
    fn elapsed(self) -> Duration {
        self.0.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a command that runs a shell script, and the file the script's process writes its
    /// ID to before anything else. The name keeps each test's file apart.
    #[cfg(unix)]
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

    /// A script that prints one line for each row but `skip`, `samples` times.
    #[cfg(unix)]
    fn rows(samples: usize, skip: Option<&str>) -> String {
        let lines: Vec<String> = STORE_ROWS
            .iter()
            .filter(|row| Some(**row) != skip)
            .map(|row| format!(r"printf '{row}\t7\n'; "))
            .collect();
        lines.concat().repeat(samples)
    }

    #[cfg(unix)]
    #[test]
    fn store_rows_accepts_each_row_once_per_sample() {
        let mut measurements = Measurements::default();
        let (command, process) = shell("complete", &rows(2, None));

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

    #[cfg(unix)]
    #[test]
    fn store_rows_fails_when_a_row_is_missing() {
        let (result, running) = store_rows_of("missing", &rows(2, Some("store: reset")), 2);

        assert_eq!(
            result,
            Err("the store benchmark printed 0 samples of store: reset, expected 2".to_owned())
        );
        assert!(!running, "the process still runs");
    }

    #[cfg(unix)]
    #[test]
    fn store_rows_fails_when_a_row_has_too_few_samples() {
        let (result, running) = store_rows_of("short", &rows(1, None), 2);

        assert_eq!(
            result,
            Err("the store benchmark printed 1 samples of store: put, expected 2".to_owned())
        );
        assert!(!running, "the process still runs");
    }

    #[cfg(unix)]
    #[test]
    fn store_rows_ends_a_process_that_prints_an_unexpected_line() {
        let (result, running) =
            store_rows_of("unexpected", "echo 'not a timing'; exec sleep 600", 1);

        assert_eq!(
            result,
            Err("unexpected line from the store benchmark: not a timing".to_owned())
        );
        assert!(!running, "the process still runs");
    }

    /// Writes an executable shell script. A child process writes it, so no process that another
    /// test thread starts holds the file open for writing when the script runs.
    #[cfg(unix)]
    fn script(path: &std::path::Path, text: &str) {
        let mut writer = Command::new("/bin/sh")
            .args(["-c", r#"cat > "$0" && chmod 700 "$0""#])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .expect("the shell starts");
        writer
            .stdin
            .take()
            .expect("the shell reads the script")
            .write_all(text.as_bytes())
            .expect("the script is sent");
        assert!(writer.wait().expect("the shell ends").success());
    }

    #[cfg(unix)]
    #[test]
    fn store_leaves_neither_cargo_nor_the_benchmark_running_after_an_unexpected_line() {
        // The apostrophe checks that no stand-in depends on how a shell quotes its path.
        let dir = std::env::temp_dir().join(format!("xtask-bench-{}-o'clock", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        let (cargo, benchmark) = (dir.join("cargo"), dir.join("store"));
        let (cargo_id, benchmark_id) = (dir.join("cargo.pid"), dir.join("store.pid"));
        // The stand-in for Cargo reports the stand-in benchmark as the executable it built. Each
        // stand-in finds its files beside itself through its own path, so no path is written
        // into a script.
        std::fs::write(
            dir.join("cargo.json"),
            serde_json::json!({
                "reason": "compiler-artifact",
                "target": {"name": "store"},
                "executable": benchmark,
            })
            .to_string(),
        )
        .expect("the message is written");
        script(
            &cargo,
            "#!/bin/sh\necho $$ > \"$0.pid\"\ncat \"$0.json\"\necho\n",
        );
        script(
            &benchmark,
            "#!/bin/sh\necho $$ > \"$0.pid\"\necho 'not a timing'\nexec sleep 600\n",
        );

        let result = store(cargo.as_os_str(), 1, &mut Measurements::default())
            .map_err(|error| error.to_string());

        assert_eq!(
            result,
            Err("unexpected line from the store benchmark: not a timing".to_owned())
        );
        assert!(!running(&cargo_id), "the stand-in for Cargo still runs");
        assert!(!running(&benchmark_id), "the benchmark still runs");
        std::fs::remove_dir_all(dir).expect("the temporary directory is removed");
    }

    #[cfg(unix)]
    #[test]
    fn store_ends_a_cargo_that_prints_a_line_that_is_not_a_message() {
        let dir = std::env::temp_dir().join(format!("xtask-bench-{}-cargo's", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        let (cargo, cargo_id) = (dir.join("cargo"), dir.join("cargo.pid"));
        script(
            &cargo,
            "#!/bin/sh\necho $$ > \"$0.pid\"\necho 'not a message'\nexec sleep 600\n",
        );

        let error = store(cargo.as_os_str(), 1, &mut Measurements::default())
            .expect_err("the line is no message")
            .to_string();

        assert!(
            error.starts_with("could not read cargo's messages while building store: "),
            "{error}"
        );
        assert!(!running(&cargo_id), "the stand-in for Cargo still runs");
        std::fs::remove_dir_all(dir).expect("the temporary directory is removed");
    }

    #[cfg(unix)]
    #[test]
    fn store_rows_fails_when_the_command_fails_after_every_row() {
        let (result, running) = store_rows_of("failed", &format!("{}exit 3", rows(1, None)), 1);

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
