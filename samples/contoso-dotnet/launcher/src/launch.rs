//! The launcher's work in the sample's Linux dev container.

use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process};
use tokio::signal::unix::{SignalKind, signal};

use crate::complain;

const APP_URL: &str = "http://localhost:5000";
/// The environment variable that names an address for Azure Double's listeners and the app to bind
/// in place of loopback, such as `0.0.0.0`, so a container's published ports reach them. Azure
/// Double's portal stays on loopback whatever this names.
const BIND_VARIABLE: &str = "CONTOSO_EXPENSES_BIND";
const AUTHORITY: &str = "https://localhost:7402";
/// The Microsoft Graph listener, which the app calls over HTTPS for the user's groups.
const GRAPH: &str = "https://localhost:7403";
const PORTAL_PORT: u16 = 7400;
const APP_PORT: u16 = 5000;

/// Every port the run needs, and what needs it. `azure-double start` opens 7400 to 7405.
const PORTS: [(u16, &str); 7] = [
    (7400, "Azure Double's portal"),
    (7401, "Azure Double's Resource Manager"),
    (7402, "Azure Double's sign-in authority"),
    (7403, "Azure Double's Microsoft Graph"),
    (7404, "Azure Double's Key Vault"),
    (7405, "Azure Double's Azure DevOps"),
    (APP_PORT, "Contoso Expenses"),
];

/// Each readiness wait checks every half second for up to 60 seconds.
const READY_POLLS: u32 = 120;
const POLL: Duration = Duration::from_millis(500);
/// A process the launcher stops gets 10 seconds to exit after SIGTERM.
const STOP_POLLS: u32 = 100;
const STOP_POLL: Duration = Duration::from_millis(100);

/// Why the run ended before the app stopped on its own.
#[derive(Debug)]
enum Stop {
    /// A step failed, with the message for the reader.
    Failed(String),
    /// Ctrl+C or SIGTERM arrived, and the run exits with this status.
    Signal(u8),
}

/// The long-running processes this run started, which the launcher stops when it exits.
#[derive(Debug, Default)]
struct Workloads {
    double: Option<Child>,
    app: Option<Child>,
}

impl Workloads {
    fn stop(&mut self) {
        for child in [self.app.as_mut(), self.double.as_mut()]
            .into_iter()
            .flatten()
        {
            terminate(child);
        }
    }
}

/// Ctrl+C and SIGTERM, as the exit status each one gives the run.
#[derive(Debug)]
struct Signals {
    received: Receiver<u8>,
}

impl Signals {
    /// Starts listening before any child starts, so a signal never ends the launcher before it
    /// stops its children.
    fn watch() -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (sender, received) = mpsc::channel();
        {
            let _context = runtime.enter();
            for (kind, code) in [
                (SignalKind::interrupt(), 130),
                (SignalKind::terminate(), 143),
            ] {
                let mut stream = signal(kind)?;
                let sender = sender.clone();
                runtime.spawn(async move {
                    while stream.recv().await.is_some() && sender.send(code).is_ok() {}
                });
            }
        }
        let _detached = thread::spawn(move || runtime.block_on(std::future::pending::<()>()));
        Ok(Self { received })
    }

    fn received(&self) -> Option<u8> {
        self.received.try_recv().ok()
    }

    fn check(&self) -> Result<(), Stop> {
        self.received()
            .map_or(Ok(()), |code| Err(Stop::Signal(code)))
    }
}

pub(crate) fn main() -> ExitCode {
    let signals = match Signals::watch() {
        Ok(signals) => signals,
        Err(error) => {
            complain(&format!("could not watch for Ctrl+C: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let mut workloads = Workloads::default();
    let code = match run(&signals, &mut workloads) {
        Ok(code) | Err(Stop::Signal(code)) => code,
        Err(Stop::Failed(message)) => {
            complain(&message);
            1
        }
    };
    workloads.stop();
    ExitCode::from(code)
}

struct Paths {
    sample: PathBuf,
    project: PathBuf,
    tenant: PathBuf,
    state: PathBuf,
    packages: PathBuf,
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn paths() -> Result<Paths, Stop> {
    let sample =
        env::current_dir().map_err(|error| failed("could not read the current folder", &error))?;
    let project = sample.join("app/ContosoExpenses.csproj");
    let tenant = sample.join("azure-double/tenant.json");
    if !project.is_file() || !tenant.is_file() {
        return Err(Stop::Failed(
            "run contoso-expenses-sample in the sample's folder, samples/contoso-dotnet, which holds app/ContosoExpenses.csproj and azure-double/tenant.json.".into(),
        ));
    }
    let home = env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            Stop::Failed("HOME isn't set, so the sample has no state directory.".into())
        })?;
    let state = env::var_os("XDG_STATE_HOME")
        .filter(|state| !state.is_empty())
        .map_or_else(|| home.join(".local/state"), PathBuf::from)
        .join("contoso-expenses-sample");
    let packages = env::var_os("NUGET_PACKAGES")
        .filter(|packages| !packages.is_empty())
        .map_or_else(|| home.join(".nuget/packages"), PathBuf::from);
    Ok(Paths {
        sample,
        project,
        tenant,
        state,
        packages,
    })
}

fn run(signals: &Signals, workloads: &mut Workloads) -> Result<u8, Stop> {
    let Paths {
        sample,
        project,
        tenant,
        state,
        packages,
    } = paths()?;
    let bind = bind_from_environment()?;
    check_ports(&PORTS)?;
    if let Some(address) = bind {
        step(&format!(
            "Binding Azure Double and the app to {address}, beyond loopback, because {BIND_VARIABLE} names it"
        ));
    }
    fs::create_dir_all(&state)
        .and_then(|()| fs::set_permissions(&state, fs::Permissions::from_mode(0o700)))
        .map_err(|error| failed(&format!("could not create {}", state.display()), &error))?;
    let mut random = [0_u8; 30];
    File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(&mut random))
        .map_err(|error| failed("could not read random bytes", &error))?;
    let (password, secret) = random.split_at(6);
    let password = format!("Contoso-{}", hex(password));
    let secret = hex(secret);

    step("Restoring the app's packages from the ones the image prepared");
    restore(&project, &packages, &state, signals)?;

    build(&project, signals)?;

    let log = state.join("azure-double.log");
    step(&format!(
        "Starting Azure Double (its output goes to {})",
        log.display()
    ));
    let output = File::create(&log)
        .map_err(|error| failed(&format!("could not create {}", log.display()), &error))?;
    let errors = output
        .try_clone()
        .map_err(|error| failed(&format!("could not open {}", log.display()), &error))?;
    let double = workloads.double.insert(spawn(
        Command::new("azure-double")
            .args(double_arguments(bind))
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(errors),
        "azure-double",
    )?);
    let see_log = format!("see {}", log.display());
    wait_until_ready(
        double,
        PORTAL_PORT,
        "/api/status",
        "Azure Double",
        &see_log,
        signals,
    )?;

    step("Loading the fictional Contoso tenant from azure-double/tenant.json");
    import_tenant(&tenant, &state, &password, &secret, signals)?;
    let certificate = Command::new("azure-double")
        .args(["certificate", "env"])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| failed("could not run azure-double certificate env", &error))?;
    if !certificate.status.success() {
        return Err(Stop::Failed(format!(
            "azure-double certificate env failed: {}",
            String::from_utf8_lossy(&certificate.stderr).trim()
        )));
    }
    let settings = exports(&certificate.stdout).map_err(Stop::Failed)?;

    step("Starting Contoso Expenses");
    // The app trusts Azure Double's installation root, which issued the sign-in authority's
    // certificate, through the settings `azure-double certificate env` prints, in its own
    // environment only.
    let app = workloads.app.insert(spawn(
        dotnet()
            .current_dir(sample.join("app"))
            .arg("bin/Release/net10.0/ContosoExpenses.dll")
            .envs(settings)
            .env("ASPNETCORE_URLS", app_url(bind))
            .env("ASPNETCORE_ENVIRONMENT", "Development")
            .env("AzureAd__ClientCredentials__0__ClientSecret", &secret),
        "dotnet",
    )?);
    wait_until_ready(
        app,
        APP_PORT,
        "/",
        "Contoso Expenses",
        "see the output above",
        signals,
    )?;

    let _ = write!(
        io::stdout().lock(),
        "\nSign in as either fictional user below, with the password {password}\n  adele.vance@contoso.example  Adele Vance\n  alex.wilber@contoso.example  Alex Wilber\nContoso Expenses is ready at {APP_URL}\nPress Ctrl+C to stop the app and Azure Double.\n"
    );
    watch(workloads, &see_log, signals)
}

fn build(project: &Path, signals: &Signals) -> Result<(), Stop> {
    step("Building the app");
    let mut build = spawn(
        dotnet()
            .arg("build")
            .arg(project)
            .args(["--no-restore", "--configuration", "Release", "--nologo"])
            .args(["--verbosity", "quiet", "--disable-build-servers"]),
        "dotnet",
    )?;
    if !finish(&mut build, signals)?.success() {
        return Err(Stop::Failed(
            "the app's build failed; see the output above.".into(),
        ));
    }
    Ok(())
}

fn watch(workloads: &mut Workloads, see_log: &str, signals: &Signals) -> Result<u8, Stop> {
    let Workloads { double, app } = workloads;
    let (Some(double), Some(app)) = (double.as_mut(), app.as_mut()) else {
        return Err(Stop::Failed("the run lost track of its processes.".into()));
    };
    loop {
        signals.check()?;
        if let Some(status) = app
            .try_wait()
            .map_err(|error| failed("could not check the app", &error))?
        {
            signals.check()?;
            return if status.success() {
                Ok(0)
            } else {
                Err(Stop::Failed(format!(
                    "Contoso Expenses stopped ({status}); see the output above."
                )))
            };
        }
        if let Some(status) = double
            .try_wait()
            .map_err(|error| failed("could not check Azure Double", &error))?
        {
            signals.check()?;
            return Err(Stop::Failed(format!(
                "Azure Double stopped ({status}); {see_log}."
            )));
        }
        thread::sleep(POLL);
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn bind_from_environment() -> Result<Option<IpAddr>, Stop> {
    bind_address(env::var(BIND_VARIABLE).ok().as_deref())
}

/// The address that `value` names, or none for loopback only when the variable is unset or empty.
fn bind_address(value: Option<&str>) -> Result<Option<IpAddr>, Stop> {
    match value {
        None | Some("") => Ok(None),
        Some(text) => text.parse().map(Some).map_err(|error| {
            Stop::Failed(format!(
                "{BIND_VARIABLE} is \"{text}\", which isn't an IP address ({error}). Name one, such as 0.0.0.0, or leave it unset to bind loopback only."
            ))
        }),
    }
}

/// The arguments of `azure-double start`: the HTTPS sign-in authority and Microsoft Graph, and
/// every listener but the portal on `bind` when it names an address.
fn double_arguments(bind: Option<IpAddr>) -> Vec<String> {
    let mut arguments: Vec<String> = [
        "start",
        "--authority-origin",
        AUTHORITY,
        "--graph-origin",
        GRAPH,
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(address) = bind {
        arguments.extend(["--bind".to_owned(), address.to_string()]);
    }
    arguments
}

/// The address the app listens on: `localhost`, or the port on `bind` when it names an address.
fn app_url(bind: Option<IpAddr>) -> String {
    bind.map_or_else(
        || APP_URL.to_owned(),
        |address| format!("http://{}", SocketAddr::new(address, APP_PORT)),
    )
}

fn failed(what: &str, error: &io::Error) -> Stop {
    Stop::Failed(format!("{what}: {error}"))
}

fn step(text: &str) {
    let _ = writeln!(io::stdout().lock(), "==> {text}");
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// A `dotnet` command with the settings that keep the SDK quiet and local.
fn dotnet() -> Command {
    let mut command = Command::new("dotnet");
    command
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_NOLOGO", "1")
        .env("DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE", "1")
        .stdin(Stdio::null());
    command
}

fn spawn(command: &mut Command, program: &str) -> Result<Child, Stop> {
    command.spawn().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            Stop::Failed(format!(
                "{program} isn't on PATH. Run the sample in its dev container, which has it."
            ))
        } else {
            failed(&format!("could not start {program}"), &error)
        }
    })
}

/// Fails when another program already listens on a port the run needs, before anything starts.
fn check_ports(ports: &[(u16, &str)]) -> Result<(), Stop> {
    for &(port, user) in ports {
        for address in [
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
        ] {
            match TcpListener::bind(address) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                    return Err(Stop::Failed(format!(
                        "port {port}, which {user} needs, is already in use. Stop the program that uses it, such as another Azure Double or an earlier run of the sample, and run the sample again."
                    )));
                }
                // A container without IPv6 has no ::1, so nothing can use the port there.
                Err(error) if error.kind() == io::ErrorKind::AddrNotAvailable => {}
                Err(error) => {
                    return Err(failed(
                        &format!("could not check port {port} on {address}"),
                        &error,
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Restores the app's locked packages with the image's prepared package folder as the only
/// source, so a missing package fails here instead of starting a download.
fn restore(project: &Path, packages: &Path, state: &Path, signals: &Signals) -> Result<(), Stop> {
    let log = state.join("restore.log");
    let output = File::create(&log)
        .map_err(|error| failed(&format!("could not create {}", log.display()), &error))?;
    let errors = output
        .try_clone()
        .map_err(|error| failed(&format!("could not open {}", log.display()), &error))?;
    let mut child = spawn(
        dotnet()
            .arg("restore")
            .arg(project)
            .args(["--locked-mode", "--source"])
            .arg(packages)
            .args([
                "-p:NuGetAudit=false",
                "--verbosity",
                "quiet",
                "--disable-build-servers",
            ])
            .stdout(output)
            .stderr(errors),
        "dotnet",
    )?;
    if finish(&mut child, signals)?.success() {
        return Ok(());
    }
    let text = fs::read_to_string(&log).unwrap_or_default();
    Err(Stop::Failed(restore_failure(&text, packages, &log)))
}

/// Explains a failed restore from its output, naming each package the image didn't prepare.
fn restore_failure(output: &str, packages: &Path, log: &Path) -> String {
    let mut missing = Vec::new();
    for line in output.lines() {
        if let Some((_, rest)) = line.split_once("Unable to find package ") {
            let name = rest
                .split(" with version")
                .next()
                .and_then(|name| name.split(". ").next())
                .unwrap_or(rest)
                .trim()
                .trim_end_matches('.');
            if !name.is_empty() && !missing.contains(&name) {
                missing.push(name);
            }
        }
    }
    let summary = if missing.is_empty() {
        format!(
            "restoring the app's packages from {} failed; see {}.",
            packages.display(),
            log.display()
        )
    } else {
        let (noun, verb) = if missing.len() == 1 {
            ("package", "isn't")
        } else {
            ("packages", "aren't")
        };
        format!(
            "the app needs the {noun} {}, which {verb} among the packages the image prepared in {}. The sample doesn't download packages: rebuild the dev container image, which restores the app's locked packages. See {}.",
            missing.join(", "),
            packages.display(),
            log.display()
        )
    };
    let errors = nuget_errors(output);
    if errors.is_empty() {
        summary
    } else {
        format!("{summary}\nNuGet reported:\n  {}", errors.join("\n  "))
    }
}

/// The distinct errors in restore's output, from each NU code to the end of its line, so the
/// message shows which source restore searched.
fn nuget_errors(output: &str) -> Vec<&str> {
    let mut errors = Vec::new();
    for line in output.lines() {
        if let Some(start) = line.find("error NU") {
            let error = line[start + "error ".len()..].trim();
            if !errors.contains(&error) {
                errors.push(error);
            }
        }
    }
    errors
}

fn import_tenant(
    tenant: &Path,
    state: &Path,
    password: &str,
    secret: &str,
    signals: &Signals,
) -> Result<(), Stop> {
    let document = fs::read_to_string(tenant)
        .map_err(|error| failed(&format!("could not read {}", tenant.display()), &error))?
        .replace("{{USER_PASSWORD}}", password)
        .replace("{{CLIENT_SECRET}}", secret);
    let copy = state.join("tenant.json");
    write_private(&copy, &document)
        .map_err(|error| failed(&format!("could not write {}", copy.display()), &error))?;
    let log = state.join("tenant-import.log");
    let output = File::create(&log)
        .map_err(|error| failed(&format!("could not create {}", log.display()), &error))?;
    let mut child = spawn(
        Command::new("azure-double")
            .args(["tenant", "import", "--document"])
            .arg(&copy)
            .stdin(Stdio::null())
            .stdout(output),
        "azure-double",
    )?;
    if finish(&mut child, signals)?.success() {
        Ok(())
    } else {
        Err(Stop::Failed(format!(
            "azure-double tenant import failed; see the output above and {}.",
            log.display()
        )))
    }
}

fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    file.write_all(text.as_bytes())
}

/// Reads the `export NAME='value'` lines `azure-double certificate env` prints.
fn exports(output: &[u8]) -> Result<Vec<(OsString, OsString)>, String> {
    let unreadable = || {
        format!(
            "azure-double certificate env printed a line the launcher can't read: {}",
            String::from_utf8_lossy(output).trim()
        )
    };
    let mut settings = Vec::new();
    for line in output
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let rest = line.strip_prefix(b"export ").ok_or_else(unreadable)?;
        let equals = rest
            .iter()
            .position(|&byte| byte == b'=')
            .ok_or_else(unreadable)?;
        let (name, quoted) = rest.split_at(equals);
        let mut inner = quoted
            .strip_prefix(b"='")
            .and_then(|quoted| quoted.strip_suffix(b"'"))
            .ok_or_else(unreadable)?;
        let mut value = Vec::new();
        while let Some(quote) = inner.windows(4).position(|window| window == b"'\\''") {
            let (before, after) = inner.split_at(quote);
            value.extend_from_slice(before);
            value.push(b'\'');
            inner = after.get(4..).unwrap_or_default();
        }
        value.extend_from_slice(inner);
        settings.push((OsString::from_vec(name.to_vec()), OsString::from_vec(value)));
    }
    Ok(settings)
}

/// Waits until `child`, which this run started, listens on `port` itself and answers `path`
/// there with 200. A response from another program on the port doesn't count.
fn wait_until_ready(
    child: &mut Child,
    port: u16,
    path: &str,
    name: &str,
    see: &str,
    signals: &Signals,
) -> Result<(), Stop> {
    for _ in 0..READY_POLLS {
        signals.check()?;
        if let Some(status) = child
            .try_wait()
            .map_err(|error| failed(&format!("could not check {name}"), &error))?
        {
            return Err(Stop::Failed(format!(
                "{name} stopped before it was ready ({status}); {see}."
            )));
        }
        if listens(child.id(), port).unwrap_or(false) && answers(port, path) {
            return Ok(());
        }
        thread::sleep(POLL);
    }
    Err(Stop::Failed(format!(
        "{name} wasn't listening and answering on port {port} within 60 seconds; {see}."
    )))
}

/// Whether the process `pid` holds a TCP socket listening on `port`, from its open files and
/// the kernel's socket tables.
fn listens(pid: u32, port: u16) -> io::Result<bool> {
    let mut sockets = HashSet::new();
    for entry in fs::read_dir(format!("/proc/{pid}/fd"))? {
        let Ok(target) = fs::read_link(entry?.path()) else {
            continue;
        };
        if let Some(inode) = target
            .to_str()
            .and_then(|target| target.strip_prefix("socket:["))
            .and_then(|target| target.strip_suffix(']'))
        {
            sockets.insert(inode.to_owned());
        }
    }
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = fs::read_to_string(table) else {
            continue;
        };
        for line in text.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (Some(local), Some(&state), Some(&inode)) = (
                fields.get(1).and_then(|local| local.rsplit(':').next()),
                fields.get(3),
                fields.get(9),
            ) else {
                continue;
            };
            // State 0A is LISTEN.
            if state == "0A"
                && u16::from_str_radix(local, 16).ok() == Some(port)
                && sockets.contains(inode)
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Whether `GET path` on the loopback port answers with status 200.
fn answers(port: u16, path: &str) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_secs(2)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut start = [0_u8; 12];
    stream.read_exact(&mut start).is_ok()
        && (start.starts_with(b"HTTP/1.1 200") || start.starts_with(b"HTTP/1.0 200"))
}

/// Ends `child` with SIGTERM, then SIGKILL if it hasn't exited after 10 seconds.
fn terminate(child: &mut Child) {
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    let _ = kill_process(Pid::from_child(child), Signal::TERM);
    for _ in 0..STOP_POLLS {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(STOP_POLL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Waits for a short-lived step, such as the build, and stops it if Ctrl+C arrives.
fn finish(child: &mut Child, signals: &Signals) -> Result<ExitStatus, Stop> {
    loop {
        if let Some(code) = signals.received() {
            terminate(child);
            return Err(Stop::Signal(code));
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => thread::sleep(STOP_POLL),
            Err(error) => return Err(failed("could not wait for a step", &error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(result: Result<(), Stop>) -> String {
        match result {
            Err(Stop::Failed(message)) => message,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn a_port_another_program_listens_on_stops_the_run_with_its_number() {
        let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        let text = message(check_ports(&[(port, "Contoso Expenses")]));
        assert!(
            text.starts_with(&format!(
                "port {port}, which Contoso Expenses needs, is already in use."
            )),
            "{text}"
        );
    }

    #[test]
    fn free_ports_pass_the_check() {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        check_ports(&[(port, "Contoso Expenses")]).unwrap();
    }

    #[test]
    fn only_the_process_that_holds_the_listener_counts_as_listening() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(listens(std::process::id(), port).unwrap());
        let mut other = Command::new("sleep").arg("30").spawn().unwrap();
        let result = listens(other.id(), port);
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(!result.unwrap(), "another process counted as the listener");
        drop(listener);
        assert!(!listens(std::process::id(), port).unwrap());
    }

    #[test]
    fn a_missing_package_is_named_without_a_download() {
        let output = "/home/dev/contoso-dotnet/app/ContosoExpenses.csproj : error NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): source\n\
            /home/dev/contoso-dotnet/app/ContosoExpenses.csproj : error NU1102: Unable to find package Microsoft.Bcl.Cryptography with version (= 10.0.16)\n\
            /home/dev/contoso-dotnet/app/ContosoExpenses.csproj : error NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): source\n";
        let text = restore_failure(
            output,
            Path::new("/home/dev/.nuget/packages"),
            Path::new("/s/restore.log"),
        );
        assert!(
            text.starts_with("the app needs the packages Microsoft.Identity.Web, Microsoft.Bcl.Cryptography, which aren't among the packages the image prepared in /home/dev/.nuget/packages."),
            "{text}"
        );
        assert!(text.contains("doesn't download packages"), "{text}");
        assert!(
            text.ends_with("\nNuGet reported:\n  NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): source\n  NU1102: Unable to find package Microsoft.Bcl.Cryptography with version (= 10.0.16)"),
            "{text}"
        );
    }

    #[test]
    fn no_bind_address_keeps_loopback_and_the_sample_s_own_address() {
        assert!(matches!(bind_address(None), Ok(None)));
        assert!(matches!(bind_address(Some("")), Ok(None)));
        assert_eq!(
            double_arguments(None),
            [
                "start",
                "--authority-origin",
                "https://localhost:7402",
                "--graph-origin",
                "https://localhost:7403"
            ]
        );
        assert_eq!(app_url(None), "http://localhost:5000");
    }

    #[test]
    fn a_bind_address_moves_azure_double_and_the_app_to_it() {
        let address = bind_address(Some("0.0.0.0")).ok().flatten();

        assert_eq!(address, Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED)));
        assert_eq!(&double_arguments(address)[5..], ["--bind", "0.0.0.0"]);
        assert_eq!(app_url(address), "http://0.0.0.0:5000");
        let v6 = bind_address(Some("::")).ok().flatten();
        assert_eq!(app_url(v6), "http://[::]:5000");
    }

    #[test]
    fn a_bind_value_that_isnt_an_address_stops_the_run_with_its_text() {
        assert_eq!(
            message(bind_address(Some("everywhere")).map(|_| ())),
            "CONTOSO_EXPENSES_BIND is \"everywhere\", which isn't an IP address (invalid IP address syntax). Name one, such as 0.0.0.0, or leave it unset to bind loopback only."
        );
    }

    #[test]
    fn certificate_settings_keep_quoted_values() {
        assert_eq!(
            exports(b"export SSL_CERT_DIR='/a b:/etc/ssl'\nexport NODE_EXTRA_CA_CERTS='/it'\\''s.pem'\n").unwrap(),
            [
                (OsString::from("SSL_CERT_DIR"), OsString::from("/a b:/etc/ssl")),
                (OsString::from("NODE_EXTRA_CA_CERTS"), OsString::from("/it's.pem")),
            ]
        );
        exports(b"SSL_CERT_DIR=/x\n").unwrap_err();
    }
}
