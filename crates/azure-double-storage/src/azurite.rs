use std::ffi::OsString;
use std::io::{self, Write as _};
use std::process::{Command, ExitCode};

use azure_double_provider::{CommandGroup, usage_error};

const IMAGE: &str = "mcr.microsoft.com/azure-storage/azurite@sha256:c26024d62bf4a5b88a40968afd217234c00e1fc9a4790dc6105d1ca7979f6eec";
const GROUP_HELP: &str = "azure-double azure-storage --help";
const START_HELP: &str = "azure-double azure-storage start --help";

pub(super) const GROUP: CommandGroup = CommandGroup {
    name: "azure-storage",
    summary: "Run the official Azure Storage emulator.",
    run,
};

fn run(args: &[OsString]) -> io::Result<ExitCode> {
    match args.split_first() {
        None => help(),
        Some((command, [])) if command == "--help" => help(),
        Some((command, rest)) if command == "start" => start(rest),
        Some((command, _)) => usage_error("Unknown command or option", command, GROUP_HELP),
    }
}

fn help() -> io::Result<ExitCode> {
    writeln!(
        io::stdout().lock(),
        "Usage: azure-double azure-storage <command>\n\nCommands:\n  start  Run Azurite in the foreground with Podman.\n\nRun '{START_HELP}' for options."
    )?;
    Ok(ExitCode::SUCCESS)
}

fn start(args: &[OsString]) -> io::Result<ExitCode> {
    if matches!(args, [flag] if flag == "--help") {
        writeln!(
            io::stdout().lock(),
            "Usage: azure-double azure-storage start [options]\n\n\
             Run the locally installed Azurite image with telemetry disabled.\n\
             Install the image first with: podman pull {IMAGE}\n\n\
             Options:\n\
             \x20 --blob-port <port>       Publish Blob Storage on this loopback port (10000).\n\
             \x20 --queue-port <port>      Publish Queue Storage on this loopback port (10001).\n\
             \x20 --table-port <port>      Publish Table Storage on this loopback port (10002).\n\
             \x20 --skip-api-version-check  Skip Azurite's request API version validation."
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut ports = [10000, 10001, 10002];
    let mut skip_version = false;
    let mut args = args.iter();
    while let Some(option) = args.next() {
        let (index, invalid) = match option.to_str() {
            Some("--blob-port") => (0, "Invalid port for --blob-port"),
            Some("--queue-port") => (1, "Invalid port for --queue-port"),
            Some("--table-port") => (2, "Invalid port for --table-port"),
            Some("--skip-api-version-check") => {
                skip_version = true;
                continue;
            }
            _ => return usage_error("Unknown option", option, START_HELP),
        };
        let Some(value) = args.next() else {
            return usage_error("Missing port for", option, START_HELP);
        };
        let Some(port) = value
            .to_str()
            .and_then(|text| text.parse::<std::num::NonZeroU16>().ok())
        else {
            return usage_error(invalid, value, START_HELP);
        };
        ports[index] = port.get();
    }
    launch(container(ports, skip_version))
}

fn container(ports: [u16; 3], skip_version: bool) -> Command {
    let mut command = Command::new("podman");
    command.args(["run", "--rm", "--pull=never", "--http-proxy=false"]);
    for (host, container) in ports.into_iter().zip([10000, 10001, 10002]) {
        command.args(["--publish", &format!("127.0.0.1:{host}:{container}")]);
    }
    // See the Azurite v3.38.0 README's Docker, in-memory storage, and telemetry options.
    command.args([
        IMAGE,
        "azurite",
        "--blobHost",
        "0.0.0.0",
        "--queueHost",
        "0.0.0.0",
        "--tableHost",
        "0.0.0.0",
        "--inMemoryPersistence",
        "--silent",
        "--disableTelemetry",
    ]);
    if skip_version {
        command.arg("--skipApiVersionCheck");
    }
    command
}

fn launch(mut command: Command) -> io::Result<ExitCode> {
    #[cfg(unix)]
    let error = {
        use std::os::unix::process::CommandExt as _;

        // Podman receives stop signals at the same process ID as the command on Unix.
        command.exec()
    };
    #[cfg(not(unix))]
    let error = match command.status() {
        Ok(status) => {
            return Ok(status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .map_or(ExitCode::FAILURE, ExitCode::from));
        }
        Err(error) => error,
    };
    let mut stderr = io::stderr().lock();
    if error.kind() == io::ErrorKind::NotFound {
        writeln!(stderr, "Install Podman and put it on PATH to run Azurite.")?;
    } else {
        writeln!(stderr, "Couldn't start Podman to run Azurite: {error}.")?;
    }
    Ok(ExitCode::FAILURE)
}
