//! Runs released Azure clients against plain-HTTP endpoints and checks each outcome against
//! `tests/acceptance/client-endpoints/cases.json`.
//!
//! The task builds the Python and .NET probe images, pulls the released Azure CLI image, and
//! starts a Podman pod with no network. Inside the pod, a plain-HTTP stand-in listens on
//! 127.0.0.1, and the fixture host name resolves to the same address. The task checks that the
//! stand-in is reachable and that Azure Resource Manager is not, runs each probe suite, and
//! compares what the suites report with `cases.json`.

pub(crate) mod guard;
mod page;
mod report;

use std::collections::hash_map::RandomState;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::hash::BuildHasher;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

use guard::Guard;
pub(crate) use page::PAGE;
use report::{Cases, Fixtures, Reports};

use crate::moment::Moment;
use crate::{package, workspace_root};

const USAGE: &str = "\
Usage: cargo xtask client-endpoints [--pip-index-url <url>] [--nuget-source <source>]
                                    [--build-option <option>]... [--output-directory <directory>]";
/// The suite's directory, relative to the workspace root.
const SUITE: &str = "tests/acceptance/client-endpoints";
const ENGINE: &str = "podman";
/// How long the stand-in has to report that it is ready.
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// Connects to the stand-in, then fails if a connection to Azure Resource Manager succeeds. Its
/// arguments are the stand-in's port and, when there is one, the Resource Manager address.
const BOUNDARY: &str = "\
import socket, sys
socket.create_connection(('127.0.0.1', int(sys.argv[1])), timeout=5).close()
print('stand-in reachable')
for target in [('management.azure.com', 443)] + [(address, 443) for address in sys.argv[2:]]:
    try:
        socket.create_connection(target, timeout=5).close()
    except OSError as error:
        print(f'{target[0]} unreachable: {type(error).__name__}')
    else:
        sys.exit(f'{target[0]} reachable')
";

/// The task's options. An empty value means the same as leaving the option out.
#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    /// The Python package index that the Python image installs from.
    pip_index_url: Option<String>,
    /// The package source that the .NET image restores from.
    nuget_source: Option<String>,
    /// Extra options passed to every `podman build` command.
    build_flags: Vec<String>,
    /// The directory for the run's files.
    output_directory: Option<PathBuf>,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or(USAGE)?
            .into_string()
            .map_err(|value| format!("argument is not UTF-8: {}", value.display()))?;
        let set = (!value.is_empty()).then_some(value.clone());
        let flag = flag.to_string_lossy();
        match &*flag {
            "--build-option" => options.build_flags.extend(set),
            "--pip-index-url" | "--nuget-source" | "--output-directory"
                if value.starts_with("--") =>
            {
                return Err(format!(
                    "{flag} takes a value, not the flag {value}\n{USAGE}"
                ));
            }
            "--pip-index-url" => once(&mut options.pip_index_url, set, &flag)?,
            "--nuget-source" => once(&mut options.nuget_source, set, &flag)?,
            "--output-directory" => {
                once(&mut options.output_directory, set.map(PathBuf::from), &flag)?;
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(options)
}

/// Sets an option that takes one value, and refuses a second value.
fn once<T>(slot: &mut Option<T>, value: Option<T>, flag: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("specify {flag} only once\n{USAGE}"));
    }
    *slot = value;
    Ok(())
}

/// Runs the probes. Returns success when every probe and version matches `cases.json`.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, Podman isn't on `PATH`, an image can't be
/// built or pulled, the pod or stand-in can't start, the boundary check fails, a suite prints
/// a malformed result, or a file can't be written.
#[expect(
    clippy::disallowed_methods,
    reason = "contributor tooling draws a unique name, not a reproducible value"
)]
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let options = parse(args)?;
    if !Command::new(ENGINE)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|output| output.status.success())
    {
        return Err("client-endpoints needs Podman on PATH".into());
    }
    // The watcher needs `sh`, so start it before the builds rather than fail after them.
    let guard = Guard::start()?;
    let address = resource_manager_address()?;
    let root = workspace_root().join(SUITE);
    let cases = Cases::parse(&fs::read_to_string(root.join("cases.json"))?)?;
    let cli_version = cases
        .version("azure-cli", "azure-cli")
        .ok_or("cases.json has no azure-cli version for the azure-cli suite")?;
    let cli_image = format!("mcr.microsoft.com/azure-cli:{cli_version}");
    let random = RandomState::new().hash_one(0_u8);
    let pod = format!("client-endpoints-{:08x}", random >> 32);
    let port = 20_000 + u16::try_from(random % 40_000)?;
    let output = options
        .output_directory
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(&pod));
    fs::create_dir_all(&output)?;
    let output = std::path::absolute(output)?;

    let python_image = build(
        &root,
        "python",
        options
            .pip_index_url
            .as_deref()
            .map(|url| format!("PIP_INDEX_URL={url}"))
            .as_deref(),
        &options.build_flags,
    )?;
    let dotnet_image = build(
        &root,
        "dotnet",
        options
            .nuget_source
            .as_deref()
            .map(|source| format!("NUGET_SOURCE={source}"))
            .as_deref(),
        &options.build_flags,
    )?;
    if !podman(&["image", "exists", &cli_image])?.success() {
        podman_ok(&["pull", "--quiet", &cli_image])?;
    }

    // A pod with no network has only a loopback interface. The pod doesn't write its own hosts
    // file; each container mounts this one so the fixture host name resolves to the stand-in.
    let hosts = output.join("hosts");
    let fixtures = &cases.fixtures;
    fs::write(
        &hosts,
        format!(
            "127.0.0.1 localhost {}\n::1 localhost\n",
            fixtures.named_host
        ),
    )?;
    let pod = Pod::new(&pod, &output, &hosts, fixtures, port, address);
    let suites: [(&str, Vec<String>); 3] = [
        (
            "python",
            strings(&[&python_image, "python", "/probes/probes.py"]),
        ),
        ("dotnet", strings(&[&dotnet_image])),
        (
            "azure-cli",
            strings(&[
                "--volume",
                &format!("{}:/probes:ro", root.join("azure-cli").display()),
                "--entrypoint",
                "bash",
                &cli_image,
                "/probes/probes.sh",
            ]),
        ),
    ];
    let reports = probe_and_remove(guard, &pod, &python_image, &suites)?;
    finish(&cases, &reports, port, &output)
}

/// The variable that sets the address of Azure Resource Manager that the boundary check tries,
/// in place of the host's lookup, so tests control it. An empty value skips that check.
const ADDRESS_VARIABLE: &str = "DOUBLE_TEST_RESOURCE_MANAGER_ADDRESS";

/// The IPv4 address of Azure Resource Manager that the boundary check tries: the address in
/// `DOUBLE_TEST_RESOURCE_MANAGER_ADDRESS` when it is set, none when it is empty, and otherwise
/// the first IPv4 address the host's lookup gives, if any.
#[expect(
    clippy::disallowed_methods,
    reason = "contributor tooling reads its configuration from its own command line and environment"
)]
fn resource_manager_address() -> Result<Option<Ipv4Addr>, String> {
    if let Some(value) = std::env::var_os(ADDRESS_VARIABLE) {
        return address_override(&value);
    }
    Ok(("management.azure.com", 443)
        .to_socket_addrs()
        .ok()
        .and_then(|mut addresses| {
            addresses.find_map(|address| match address.ip() {
                IpAddr::V4(address) => Some(address),
                IpAddr::V6(_) => None,
            })
        }))
}

/// Reads the value of `DOUBLE_TEST_RESOURCE_MANAGER_ADDRESS`: empty for no address, or an IPv4
/// address.
fn address_override(value: &std::ffi::OsStr) -> Result<Option<Ipv4Addr>, String> {
    let text = value.to_string_lossy();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse().map(Some).map_err(|_ignored| {
        format!("{ADDRESS_VARIABLE} takes an IPv4 address or an empty value, not '{text}'")
    })
}

/// The arguments that run the boundary check for the stand-in's `port` and the Resource Manager
/// `address`. Without an address, the check tries Resource Manager by name only.
fn boundary_args(python_image: &str, port: u16, address: Option<Ipv4Addr>) -> Vec<String> {
    let mut args = strings(&[
        python_image,
        "python",
        "-c",
        BOUNDARY.trim_end(),
        &port.to_string(),
    ]);
    args.extend(address.map(|address| address.to_string()));
    args
}

/// Runs the probes in the pod and removes it, with a guard that removes it if the task ends
/// first. Reports both errors when the probes and the removal fail.
fn probe_and_remove(
    mut guard: Guard,
    pod: &Pod<'_>,
    python_image: &str,
    suites: &[(&str, Vec<String>)],
) -> Result<Reports, Box<dyn Error>> {
    let id = match pod.create() {
        Ok(id) => id,
        // Without a pod this run created, there's nothing to remove.
        Err(error) => {
            return match guard.release() {
                Ok(()) => Err(error),
                Err(released) => Err(format!("{error}\n{released}").into()),
            };
        }
    };
    let result = guard
        .watch(&id)
        .and_then(|()| pod.probe(python_image, suites));
    let cleanup = pod.remove(&id);
    let cleanup = match (cleanup, guard.release()) {
        (Ok(()), released) => released,
        (Err(error), Ok(())) => Err(error),
        (Err(error), Err(released)) => Err(format!("{error}\n{released}").into()),
    };
    match (result, cleanup) {
        (Ok(reports), Ok(())) => Ok(reports),
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
        (Err(error), Err(cleanup)) => Err(format!("{error}\n{cleanup}").into()),
    }
}

/// Calls `ready` until it returns true, with `pause` between calls, and fails once `elapsed`
/// passes `limit`.
fn wait_for(
    limit: Duration,
    mut elapsed: impl FnMut() -> Duration,
    mut ready: impl FnMut() -> Result<bool, Box<dyn Error>>,
    mut pause: impl FnMut(),
) -> Result<(), Box<dyn Error>> {
    loop {
        if ready()? {
            return Ok(());
        }
        if elapsed() > limit {
            return Err(format!(
                "The stand-in did not report ready within {} seconds.",
                limit.as_secs()
            )
            .into());
        }
        pause();
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// Compares the reports with `cases.json`, writes `results.json`, and prints the summary.
fn finish(
    cases: &Cases,
    reports: &Reports,
    port: u16,
    output: &Path,
) -> Result<ExitCode, Box<dyn Error>> {
    let comparison = report::compare(cases, reports);
    let results = report::results_json(port, reports, &comparison.rows);
    fs::write(
        output.join("results.json"),
        serde_json::to_string_pretty(&results)? + "\n",
    )?;
    let mut stdout = io::stdout().lock();
    write!(stdout, "{}", report::table(&comparison.rows))?;
    for line in report::version_lines(reports) {
        writeln!(stdout, "{line}")?;
    }
    writeln!(stdout, "Results: {}", output.display())?;
    if comparison.failures.is_empty() {
        writeln!(
            stdout,
            "All {} probes matched cases.json, and every client reported the expected versions.",
            comparison.rows.len()
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    for failure in &comparison.failures {
        writeln!(stdout, "FAIL {failure}")?;
    }
    writeln!(stdout, "{} check(s) failed.", comparison.failures.len())?;
    Ok(ExitCode::FAILURE)
}

/// A tag from the names and contents of the files in `directory`, so an unchanged directory
/// reuses the image from an earlier run.
fn content_tag(directory: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            files.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    files.sort_by_key(|name| name.to_lowercase());
    let mut contents = Vec::new();
    for name in files {
        contents.extend_from_slice(format!("{name}\n").as_bytes());
        contents.extend(fs::read(directory.join(name))?);
    }
    let hex = package::sha256_hex(&contents);
    Ok(hex[..12].to_owned())
}

/// Builds the image in the suite's `name` directory unless an image with its content tag
/// exists, and returns the image name.
fn build(
    root: &Path,
    name: &str,
    build_arg: Option<&str>,
    build_flags: &[String],
) -> Result<String, Box<dyn Error>> {
    let directory = root.join(name);
    let image = format!(
        "localhost/client-endpoints-{name}:{}",
        content_tag(&directory)?
    );
    if !podman(&["image", "exists", &image])?.success() {
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "Building {image}")?;
        stdout.flush()?;
        let directory = directory.display().to_string();
        let mut args = vec!["build", "--quiet", "--tag", &image];
        if let Some(build_arg) = build_arg {
            args.extend(["--build-arg", build_arg]);
        }
        args.extend(build_flags.iter().map(String::as_str));
        args.push(&directory);
        podman_ok(&args)?;
    }
    Ok(image)
}

/// Runs Podman with its standard output discarded and its standard error shown.
pub(crate) fn podman(args: &[&str]) -> Result<ExitStatus, Box<dyn Error>> {
    Command::new(ENGINE)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|error| format!("could not start {ENGINE}: {error}").into())
}

pub(crate) fn podman_ok(args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = podman(args)?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{ENGINE} {} failed with {status}", args[0]).into())
    }
}

/// Runs Podman and returns its status with its standard output and standard error together,
/// in the order it wrote them.
pub(crate) fn podman_combined<S: AsRef<str>>(
    args: &[S],
) -> Result<(ExitStatus, String), Box<dyn Error>> {
    let (mut reader, writer) = io::pipe()?;
    let mut child = {
        let mut command = Command::new(ENGINE);
        command
            .args(args.iter().map(AsRef::as_ref))
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        command
            .spawn()
            .map_err(|error| format!("could not start {ENGINE}: {error}"))?
    };
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let status = child.wait()?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

/// The run's pod and the options each of its containers shares.
#[derive(Debug)]
struct Pod<'a> {
    name: &'a str,
    output: &'a Path,
    common: Vec<String>,
    port: u16,
    /// The Resource Manager address that the boundary check tries, if any.
    address: Option<Ipv4Addr>,
}

impl<'a> Pod<'a> {
    /// The pod `name`, whose containers mount `hosts` and receive the fixtures and the port.
    fn new(
        name: &'a str,
        output: &'a Path,
        hosts: &Path,
        fixtures: &Fixtures,
        port: u16,
        address: Option<Ipv4Addr>,
    ) -> Self {
        let mut common = strings(&[
            "--pod",
            name,
            "--volume",
            &format!("{}:/etc/hosts:ro", hosts.display()),
        ]);
        for (variable, value) in [
            ("PROBE_TENANT_ID", fixtures.tenant_id.as_str()),
            ("PROBE_CLIENT_ID", &fixtures.client_id),
            ("PROBE_SUBSCRIPTION_ID", &fixtures.subscription_id),
            ("PROBE_USER_ID", &fixtures.user_id),
            ("PROBE_NAMED_HOST", &fixtures.named_host),
            ("PROBE_PORT", &port.to_string()),
        ] {
            common.extend(["--env".to_owned(), format!("{variable}={value}")]);
        }
        Self {
            name,
            output,
            common,
            port,
            address,
        }
    }

    fn stand_in(&self) -> String {
        format!("{}-stand-in", self.name)
    }

    /// Runs a container in the pod with `args` after the shared options, and returns its status
    /// and output.
    fn run(
        &self,
        options: &[&str],
        args: &[String],
    ) -> Result<(ExitStatus, String), Box<dyn Error>> {
        let mut command = strings(&["run"]);
        command.extend(strings(options));
        command.extend(self.common.iter().cloned());
        command.extend(args.iter().cloned());
        podman_combined(&command)
    }

    /// Creates the pod and returns the ID Podman gives it.
    fn create(&self) -> Result<String, Box<dyn Error>> {
        let output = Command::new(ENGINE)
            .args([
                "pod",
                "create",
                "--name",
                self.name,
                "--network",
                "none",
                "--no-hosts",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
            .map_err(|error| format!("could not start {ENGINE}: {error}"))?;
        if !output.status.success() {
            return Err(format!("{ENGINE} pod failed with {}", output.status).into());
        }
        let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("{ENGINE} pod create printed no pod ID: '{id}'").into());
        }
        Ok(id)
    }

    /// Starts the stand-in in the created pod, checks the boundary, and runs each suite.
    fn probe(
        &self,
        python_image: &str,
        suites: &[(&str, Vec<String>)],
    ) -> Result<Reports, Box<dyn Error>> {
        let stand_in = strings(&[python_image, "python", "/probes/stand_in.py"]);
        let (status, output) = self.run(&["--detach", "--name", &self.stand_in()], &stand_in)?;
        if !status.success() {
            return Err(format!("{ENGINE} run failed with {status}: {}", output.trim()).into());
        }
        self.wait_ready()?;
        self.boundary(python_image)?;
        let mut reports = Reports::default();
        for (suite, args) in suites {
            let mut stdout = io::stdout().lock();
            writeln!(stdout, "Running {suite} probes")?;
            stdout.flush()?;
            drop(stdout);
            let (_, output) = self.run(&["--rm"], args)?;
            fs::write(self.output.join(format!("{suite}.log")), &output)?;
            reports.add(suite, &output)?;
        }
        Ok(reports)
    }

    fn wait_ready(&self) -> Result<(), Box<dyn Error>> {
        let start = Moment::now();
        wait_for(
            READY_TIMEOUT,
            || start.elapsed(),
            || {
                let (_, logs) = podman_combined(&["logs", &self.stand_in()])?;
                Ok(logs.contains("\"ready\": true"))
            },
            || thread::sleep(Duration::from_millis(250)),
        )
    }

    /// Checks that a connection to the stand-in succeeds and that connections to Azure Resource
    /// Manager, by name and by the address the host resolves it to, fail.
    fn boundary(&self, python_image: &str) -> Result<(), Box<dyn Error>> {
        let args = boundary_args(python_image, self.port, self.address);
        let (status, output) = self.run(&["--rm"], &args)?;
        fs::write(self.output.join("boundary.log"), &output)?;
        if !status.success() {
            let lines: Vec<&str> = output.lines().collect();
            return Err(format!(
                "The pod's network boundary check failed: {}",
                lines.join(" ")
            )
            .into());
        }
        let mut stdout = io::stdout().lock();
        for line in output.lines() {
            writeln!(stdout, "Boundary: {line}")?;
        }
        Ok(())
    }

    /// Saves the stand-in's request log and asks Podman to remove the pod with the ID `id`, which
    /// this run created, with its containers. It asks even when the log can't be saved.
    fn remove(&self, id: &str) -> Result<(), Box<dyn Error>> {
        let saved = podman_combined(&["logs", &self.stand_in()]).and_then(|(_, logs)| {
            fs::write(self.output.join("stand-in.log"), logs).map_err(Into::into)
        });
        // With --ignore, Podman succeeds when the pod is already gone.
        let (status, output) = podman_combined(&["pod", "rm", "--force", "--ignore", id])?;
        if !status.success() {
            return Err(format!("could not remove pod {}: {}", self.name, output.trim()).into());
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn without_arguments_every_option_is_unset() {
        assert_eq!(parse(args(&[])).unwrap(), Options::default());
    }

    #[test]
    fn each_option_takes_the_next_argument_and_build_flags_repeat() {
        let options = parse(args(&[
            "--pip-index-url",
            "https://pypi.example/simple",
            "--build-option",
            "--network=host",
            "--nuget-source",
            "https://nuget.example/v3/index.json",
            "--build-option",
            "--pull=never",
            "--output-directory",
            "out",
        ]))
        .unwrap();
        assert_eq!(
            options,
            Options {
                pip_index_url: Some("https://pypi.example/simple".to_owned()),
                nuget_source: Some("https://nuget.example/v3/index.json".to_owned()),
                build_flags: vec!["--network=host".to_owned(), "--pull=never".to_owned()],
                output_directory: Some(PathBuf::from("out")),
            }
        );
    }

    #[test]
    fn an_empty_value_leaves_the_option_unset() {
        let options = parse(args(&[
            "--pip-index-url",
            "",
            "--nuget-source",
            "",
            "--output-directory",
            "",
            "--build-option",
            "",
        ]))
        .unwrap();
        assert_eq!(options, Options::default());
    }

    #[test]
    fn an_unknown_flag_a_missing_value_or_a_repeated_option_is_refused() {
        assert_eq!(parse(args(&["--verbose", "1"])).unwrap_err(), USAGE);
        assert_eq!(parse(args(&["--verbose", "--x"])).unwrap_err(), USAGE);
        assert_eq!(parse(args(&["--nuget-source"])).unwrap_err(), USAGE);
        let error = parse(args(&["--pip-index-url", "a", "--pip-index-url", "b"])).unwrap_err();
        assert!(
            error.starts_with("specify --pip-index-url only once"),
            "{error}"
        );
    }

    #[test]
    fn a_flag_in_place_of_a_value_is_refused_but_a_build_option_may_start_with_dashes() {
        for flag in ["--output-directory", "--pip-index-url", "--nuget-source"] {
            let error = parse(args(&[flag, "--bogus"])).unwrap_err();
            assert!(
                error.starts_with(&format!("{flag} takes a value, not the flag --bogus\n")),
                "{error}"
            );
        }
        let options = parse(args(&["--build-option", "--output-directory"])).unwrap();
        assert_eq!(options.build_flags, ["--output-directory"]);
        assert_eq!(options.output_directory, None);
    }

    #[test]
    fn the_boundary_check_gets_the_port_and_the_address_as_arguments() {
        let address = Ipv4Addr::new(192, 0, 2, 10);
        let args = boundary_args("image", 40_000, Some(address));
        assert_eq!(args[..3], ["image", "python", "-c"]);
        assert_eq!(args[4..], ["40000", "192.0.2.10"]);
        assert!(args[3].contains("int(sys.argv[1])"), "{}", args[3]);
        assert!(
            args[3].contains("for address in sys.argv[2:]"),
            "{}",
            args[3]
        );
        assert_eq!(boundary_args("image", 40_000, None)[4..], ["40000"]);
    }

    #[test]
    fn the_address_override_is_an_ipv4_address_or_empty() {
        use std::ffi::OsStr;
        assert_eq!(address_override(OsStr::new("")), Ok(None));
        assert_eq!(
            address_override(OsStr::new("192.0.2.10")),
            Ok(Some(Ipv4Addr::new(192, 0, 2, 10)))
        );
        for value in [
            "management.azure.com",
            "2001:db8::1",
            "192.0.2.10; rm -rf /",
            " 192.0.2.10",
        ] {
            assert_eq!(
                address_override(OsStr::new(value)),
                Err(format!(
                    "DOUBLE_TEST_RESOURCE_MANAGER_ADDRESS takes an IPv4 address or an empty value, not '{value}'"
                ))
            );
        }
    }

    #[test]
    fn waiting_for_readiness_ends_when_ready_or_after_the_limit() {
        let limit = Duration::from_secs(30);
        let now = std::cell::Cell::new(Duration::ZERO);
        let mut checks = 0;
        let error = wait_for(
            limit,
            || now.get(),
            || {
                checks += 1;
                Ok(false)
            },
            || now.set(now.get() + Duration::from_secs(10)),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "The stand-in did not report ready within 30 seconds."
        );
        assert_eq!(checks, 5);

        let mut checks = 0;
        wait_for(
            limit,
            || Duration::ZERO,
            || {
                checks += 1;
                Ok(checks == 3)
            },
            || (),
        )
        .unwrap();
        assert_eq!(checks, 3);

        let error = wait_for(
            limit,
            || Duration::ZERO,
            || Err("logs failed".into()),
            || (),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "logs failed");
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its process's environment, arguments, and scratch directories"
    )]
    fn the_content_tag_changes_with_a_file_name_or_its_contents() {
        let directory = std::env::temp_dir().join(format!(
            "xtask-client-endpoints-tag-{:016x}",
            RandomState::new().hash_one(0_u8)
        ));
        fs::create_dir_all(directory.join("nested")).unwrap();
        fs::write(directory.join("Containerfile"), "FROM scratch\n").unwrap();
        let first = content_tag(&directory).unwrap();
        assert_eq!(first.len(), 12);
        assert!(
            first
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        fs::write(directory.join("nested").join("ignored"), "x").unwrap();
        assert_eq!(content_tag(&directory).unwrap(), first);
        fs::write(directory.join("Containerfile"), "FROM scratch \n").unwrap();
        let changed = content_tag(&directory).unwrap();
        assert_ne!(changed, first);
        fs::rename(
            directory.join("Containerfile"),
            directory.join("Dockerfile"),
        )
        .unwrap();
        assert_ne!(content_tag(&directory).unwrap(), changed);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn the_committed_cases_json_parses_and_names_the_azure_cli_image() {
        let cases = Cases::parse(
            &fs::read_to_string(workspace_root().join(SUITE).join("cases.json")).unwrap(),
        )
        .unwrap();
        assert!(cases.version("azure-cli", "azure-cli").is_some());
        assert_eq!(cases.fixtures.named_host, "double.test");
    }
}
