//! Runs a released client in a private profile bound to an explicit seed and local cloud.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write as _};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use azure_double_provider::usage_error;
use azure_double_tls::{
    InstallationRoot, PublishedCertificate, RootCertificate, is_local_dns_name,
};
use serde_json::{Value, json};

use super::certificate::{NO_STATE_DIRECTORY, now, state_directory};
use super::cloud;
use super::management::{DEFAULT_PORTAL, printable};
use super::start::TlsOrigin;
use crate::environment::Environment;

const HELP_COMMAND: &str = "azure-double client --help";
const BINDING: &str = "scenario.json";
const HELP: &str = "\
Usage: azure-double client run azure-cli --accept-local-authority [options] -- <az arguments>

Reads tenant.json in the scenario directory, registers the running instance in a private Azure
CLI profile, clears its sign-in cache, signs in as its one test application, then runs the Azure
CLI arguments. Login is repeated on every invocation. Standard input is closed; the final
command's exit code is kept.
No real Azure profile or certificate store is changed.

Options:
  --directory <directory>  Scenario directory made by init. Default: .double
  --portal <url>           Running instance's loopback HTTP portal. Default: http://127.0.0.1:7400/
  --certificate <file>     Public installation root exported by another instance, in PEM or DER.
                           Without it, load this installation's existing root; never create one.
  --accept-local-authority Acknowledge disabling instance discovery AND authority validation.
                           Certificate verification stays enabled. Cloud endpoints must be local
                           HTTPS origins. These settings affect only the child processes.
  --help                   Show this help.
";

struct Options {
    directory: PathBuf,
    portal: String,
    certificate: Option<PathBuf>,
    arguments: Vec<OsString>,
}

pub(super) fn run(
    mut args: impl Iterator<Item = OsString>,
    environment: &Environment,
) -> io::Result<ExitCode> {
    let first = args.next();
    if first.as_deref() == Some(OsStr::new("--help")) && args.next().is_none() {
        io::stdout().lock().write_all(HELP.as_bytes())?;
        return Ok(ExitCode::SUCCESS);
    }
    if first.as_deref() != Some(OsStr::new("run"))
        || args.next().as_deref() != Some(OsStr::new("azure-cli"))
    {
        return usage_error(
            "Expected 'run azure-cli'",
            first.as_deref().unwrap_or_default(),
            HELP_COMMAND,
        );
    }
    let mut directory = None;
    let mut portal = None;
    let mut certificate = None;
    let mut accepted = false;
    let mut arguments = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--" {
            arguments.extend(args);
            break;
        }
        if arg == "--help" {
            if let Some(extra) = args.next() {
                return usage_error("Unexpected argument", &extra, HELP_COMMAND);
            }
            io::stdout().lock().write_all(HELP.as_bytes())?;
            return Ok(ExitCode::SUCCESS);
        }
        if arg == "--accept-local-authority" && !accepted {
            accepted = true;
            continue;
        }
        let target = match arg.to_str() {
            Some("--directory") if directory.is_none() => &mut directory,
            Some("--portal") if portal.is_none() => &mut portal,
            Some("--certificate") if certificate.is_none() => &mut certificate,
            _ => return usage_error("Unknown or repeated option", &arg, HELP_COMMAND),
        };
        let Some(value) = args
            .next()
            .filter(|value| !value.is_empty() && !value.to_string_lossy().starts_with('-'))
        else {
            return usage_error("Missing option value", &arg, HELP_COMMAND);
        };
        *target = Some(value);
    }
    if !accepted || arguments.is_empty() {
        return usage_error(
            "Required --accept-local-authority and '-- <az arguments>'",
            OsStr::new(""),
            HELP_COMMAND,
        );
    }
    let Some(portal) = portal.map_or_else(
        || Some(DEFAULT_PORTAL.to_owned()),
        |value| value.into_string().ok(),
    ) else {
        return usage_error("Portal must be text", OsStr::new("--portal"), HELP_COMMAND);
    };
    let options = Options {
        directory: directory.map_or_else(|| PathBuf::from(".double"), PathBuf::from),
        portal,
        certificate: certificate.map(PathBuf::from),
        arguments,
    };
    match execute(&options, environment) {
        Ok(code) => Ok(code),
        Err(error) => {
            writeln!(io::stderr().lock(), "{}", printable(&error))?;
            Ok(ExitCode::FAILURE)
        }
    }
}

fn execute(options: &Options, environment: &Environment) -> Result<ExitCode, String> {
    let directory = fs::canonicalize(&options.directory)
        .map_err(|_error| "The scenario directory can't be read; initialize it with 'azure-double init --directory <directory>'.".to_owned())?;
    let document = super::directory::read(directory.join("tenant.json").as_os_str())
        .map_err(|problem| format!("tenant.json: {}", problem.message))?;
    let tenant = azure_double_directory::check(&document, azure_double_arm::is_role).map_err(
        |_problem| {
            "Invalid tenant.json; run 'azure-double directory check' for details.".to_owned()
        },
    )?;
    let apps = document
        .get("applications")
        .and_then(Value::as_array)
        .filter(|apps| apps.len() == 1)
        .ok_or("tenant.json must contain exactly one application.")?;
    let app = apps[0]
        .get("appId")
        .and_then(Value::as_str)
        .ok_or("The application needs appId.")?;
    let passwords = apps[0]
        .get("passwordCredentials")
        .and_then(Value::as_array)
        .filter(|passwords| passwords.len() == 1)
        .ok_or("The application must contain exactly one password credential.")?;
    let password = passwords[0]
        .get("secretText")
        .and_then(Value::as_str)
        .filter(|password| !password.is_empty() && !password.chars().any(char::is_control))
        .ok_or("The password credential needs nonempty secretText without control characters.")?;
    let registration = local_registration(&options.portal)?;
    let root = certificate(options.certificate.as_deref(), environment)?;
    let profile = directory.join("azure-cli");
    let binding = serde_json::to_vec(
        &json!({"tenant": tenant.id(), "application": app, "cloud": registration.to_json()}),
    )
    .expect("a JSON value serializes");
    let published = prepare_profile(&profile, &binding, &root)?;
    let child = |program: &OsStr| {
        let mut command = cloud::client_command(program);
        command
            .env("AZURE_CONFIG_DIR", &profile)
            .env("AZURE_EXTENSION_DIR", profile.join("extensions"))
            .env("XDG_STATE_HOME", &profile)
            .envs(azure_cli_environment(Some(
                published.file().as_os_str().to_owned(),
            )))
            .env("NO_PROXY", "*")
            .env_remove("AZURE_CLI_DISABLE_CONNECTION_VERIFICATION");
        command
    };
    writeln!(io::stderr().lock(), "Using the scenario's private Azure CLI profile. Instance discovery and authority validation are disabled; TLS certificate verification stays enabled.")
        .map_err(|error| error.to_string())?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    checked(
        child(executable.as_os_str()).args([
            "cloud",
            "register",
            "--client",
            "azure-cli",
            "--portal",
            &options.portal,
            "--output",
            "json",
        ]),
        None,
    )?;
    checked(
        child(OsStr::new(cloud::AZURE_CLI)).args(["account", "clear"]),
        None,
    )?;
    checked(
        child(OsStr::new(cloud::AZURE_CLI)).args([
            "login",
            "--service-principal",
            "--username",
            app,
            &format!("--password={password}"),
            "--tenant",
            tenant.id(),
            "--output",
            "none",
        ]),
        Some(password),
    )?;
    let status = child(OsStr::new(cloud::AZURE_CLI))
        .args(&options.arguments)
        .status()
        .map_err(|error| format!("Could not run the Azure CLI: {error}"))?;
    Ok(ExitCode::from(
        status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(1),
    ))
}

/// The environment the Azure CLI needs to sign in at a local authority: instance discovery off,
/// which also turns off authority validation (Azure/double#389), and, given a certificate bundle,
/// `REQUESTS_CA_BUNDLE` naming it, so the Azure CLI trusts only that bundle. `client run` sets it
/// for its children, and `cloud settings` prints it.
pub(super) fn azure_cli_environment<T: From<&'static str>>(
    bundle: Option<T>,
) -> Vec<(&'static str, T)> {
    let mut environment = vec![("AZURE_CORE_INSTANCE_DISCOVERY", T::from("false"))];
    environment.extend(bundle.map(|bundle| ("REQUESTS_CA_BUNDLE", bundle)));
    environment
}

fn local_registration(portal: &str) -> Result<cloud::Registration, String> {
    let registration = cloud::running_registration(portal)?;
    for endpoint in [
        &registration.authority,
        &registration.resource_manager,
        &registration.graph,
    ] {
        let local = TlsOrigin::parse(endpoint).is_some_and(|origin| {
            is_local_dns_name(&origin.host)
                || origin
                    .host
                    .parse::<Ipv4Addr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if !local {
            return Err("The running cloud must use local HTTPS origins for authority, Resource Manager, and Graph.".to_owned());
        }
    }
    Ok(registration)
}

fn certificate(file: Option<&Path>, environment: &Environment) -> Result<RootCertificate, String> {
    let contents = if let Some(path) = file {
        fs::read(path).map_err(|_error| "The public root certificate can't be read.")?
    } else {
        let state = state_directory(environment).ok_or(NO_STATE_DIRECTORY)?;
        let root = InstallationRoot::load(&state)
            .map_err(|error| format!("Can't load the running installation's root: {error}."))?
            .ok_or("No existing installation root. Start Azure Double with HTTPS origins, or pass --certificate with its exported public root.")?;
        root.certificate_der().as_ref().to_vec()
    };
    RootCertificate::from_file_contents(&contents, now())
        .map_err(|error| format!("Invalid public root certificate: {error}"))
}

fn prepare_profile(
    profile: &Path,
    binding: &[u8],
    root: &RootCertificate,
) -> Result<PublishedCertificate, String> {
    let fresh = match fs::symlink_metadata(profile) {
        Ok(_) => {
            no_links(profile)?;
            if fs::read(profile.join(BINDING)).ok().as_deref() != Some(binding) {
                return Err("The scenario's azure-cli profile is unrecognized or bound to another tenant, application, or cloud. Use a new scenario directory.".to_owned());
            }
            false
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        Err(error) => return Err(error.to_string()),
    };
    let published = root
        .publish_certificate(profile)
        .map_err(|error| error.to_string())?;
    if fresh {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(profile.join(BINDING))
            .and_then(|mut file| file.write_all(binding))
            .map_err(|error| error.to_string())?;
    }
    Ok(published)
}

fn checked(command: &mut Command, password: Option<&str>) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|error| format!("Could not start the client: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let mut error = String::from_utf8_lossy(&output.stderr).into_owned();
    if let Some(password) = password {
        error = error.replace(password, "<redacted>");
    }
    Err(format!(
        "Client setup failed ({}): {}",
        output.status,
        error.trim_end()
    ))
}

fn no_links(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    let linked = {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let linked = metadata.file_type().is_symlink();
    if linked {
        return Err(
            "The scenario's Azure CLI profile must not contain symbolic links or reparse points."
                .to_owned(),
        );
    }
    if metadata.is_dir() {
        for entry in fs::read_dir(path).map_err(|error| error.to_string())? {
            no_links(&entry.map_err(|error| error.to_string())?.path())?;
        }
    }
    Ok(())
}
