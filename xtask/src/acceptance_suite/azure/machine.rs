//! A virtual machine with managed identities, and the test programs that run on it.
//!
//! Only a program inside Azure can reach the endpoint that gives out a managed identity's tokens, so
//! each program is built and run on the machine. The machine has no public IP address. The task sends
//! it commands through Azure Resource Manager.

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use super::entra::{self, GRAPH, retry, tag};
use super::vault::{self, create_vault};
use super::{Names, PYTHON_PACKAGES, Program, REGION, Results, Setting, TIME_LIMIT};

/// What the script prints before the results.
const RESULTS: &str = "Results: ";

/// The line that ends each file in the script.
const END: &str = "END_OF_ACCEPTANCE_FILE";

/// Azure returns only the last 4 KB that a script prints, so the script prints the results, or the
/// end of its log when a command fails.
const START: &str = r#"set -eu
log=$(mktemp)
work=$(mktemp -d)
exec 3>&1 >"$log" 2>&1
trap 'tail -c 2500 "$log" >&3' EXIT
cloud-init status --wait || true
if ! command -v podman; then
  apt-get -o DPkg::Lock::Timeout=300 update
  apt-get -o DPkg::Lock::Timeout=300 install --yes podman
fi
mkdir "$work/source" "$work/results"
"#;

/// The part of a script that prints the results. Without them, the script prints the end of its log.
pub(super) const PRINT: &str = r#"if ! [ -e "$work/results/results.json" ]; then
  echo "The program wrote no results."
  exit 1
fi
trap - EXIT
printf 'Results: ' >&3
cat "$work/results/results.json" >&3
echo >&3
"#;

/// Creates the machine, its identities, and a vault that only its system-assigned identity can use.
/// Returns the settings with which a program checks the identities. `private` and `made` hold what
/// the run must keep out of errors and delete, also when this fails.
pub(super) fn create(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    private: &mut entra::Made,
    made: &mut vault::Made,
) -> Result<Vec<Setting>, Box<dyn Error>> {
    private.keep_private(&names.password, "<password>");
    let (_, tenant) = entra::subscription_and_tenant(az, private)?;
    let (user_object, user_client) = create_identity(az, names)?;
    keep_id_private(private, &user_object)?;
    keep_id_private(private, &user_client)?;
    create_network(az, names)?;
    let system_object = create_machine(az, names)?;
    let system_client = client_of(az, private, &system_object)?;
    let endpoint = create_vault(az, names, &system_object, made)?;
    Ok(vec![
        ("MANAGED_IDENTITY_AZURE_TENANT", tenant),
        ("MANAGED_IDENTITY_AZURE_VAULT", endpoint),
        ("MANAGED_IDENTITY_AZURE_SYSTEM_OBJECT", system_object),
        ("MANAGED_IDENTITY_AZURE_SYSTEM_CLIENT", system_client),
        ("MANAGED_IDENTITY_AZURE_USER_OBJECT", user_object),
        ("MANAGED_IDENTITY_AZURE_USER_CLIENT", user_client),
    ])
}

/// Keeps an identity's ID out of errors. Do this before the next command, whose error can hold it.
fn keep_id_private(private: &mut entra::Made, id: &str) -> Result<(), &'static str> {
    if id.is_empty() {
        return Err("The Azure CLI didn't return an identity's ID.");
    }
    private.keep_private(id, "<identity>");
    Ok(())
}

/// Returns the client ID of a system-assigned identity, whose service principal is `object`, and
/// keeps both IDs out of errors.
pub(super) fn client_of(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    private: &mut entra::Made,
    object: &str,
) -> Result<String, Box<dyn Error>> {
    keep_id_private(private, object)?;
    let url = format!("{GRAPH}/servicePrincipals/{object}?$select=appId");
    // Microsoft Graph can take a while to show a new service principal.
    let client = retry(
        az,
        &[
            "rest", "--method", "get", "--url", &url, "--query", "appId", "--output", "tsv",
        ],
    )?;
    keep_id_private(private, &client)?;
    Ok(client)
}

/// Creates a user-assigned identity, and returns its service principal's ID and its client ID.
fn create_identity(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
) -> Result<(String, String), Box<dyn Error>> {
    let answer = az(&[
        "identity",
        "create",
        "--name",
        &names.account,
        "--resource-group",
        &names.group,
        "--location",
        REGION,
        "--tags",
        &tag(names),
        "--query",
        "join(' ', [principalId, clientId])",
        "--output",
        "tsv",
    ])?;
    let (object, client) = answer
        .split_once(' ')
        .ok_or("The Azure CLI didn't return the identity's two IDs.")?;
    Ok((object.to_owned(), client.to_owned()))
}

/// Creates a network from which the machine can reach the internet, to download packages and images.
fn create_network(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
) -> Result<(), String> {
    let Names { group, account, .. } = names;
    az(&[
        "network",
        "vnet",
        "create",
        "--name",
        account,
        "--resource-group",
        group,
        "--location",
        REGION,
        "--address-prefixes",
        "10.0.0.0/16",
        "--output",
        "none",
    ])?;
    az(&[
        "network",
        "vnet",
        "subnet",
        "create",
        "--name",
        account,
        "--resource-group",
        group,
        "--vnet-name",
        account,
        "--address-prefixes",
        "10.0.0.0/24",
        "--default-outbound-access",
        "true",
        "--output",
        "none",
    ])
    .map(drop)
}

/// Creates the machine with both identities, and returns the ID of the service principal of its
/// system-assigned identity.
fn create_machine(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
) -> Result<String, String> {
    let Names {
        group,
        account,
        password,
        ..
    } = names;
    az(&[
        "vm",
        "create",
        "--name",
        account,
        "--resource-group",
        group,
        "--location",
        REGION,
        "--image",
        "Ubuntu2404",
        "--size",
        "Standard_D2s_v4",
        "--authentication-type",
        "password",
        "--admin-username",
        "runner",
        "--admin-password",
        password,
        "--vnet-name",
        account,
        "--subnet",
        account,
        "--public-ip-address",
        "",
        "--nsg",
        "",
        "--assign-identity",
        "[system]",
        account,
        "--output",
        "none",
    ])?;
    az(&[
        "vm",
        "identity",
        "show",
        "--name",
        account,
        "--resource-group",
        group,
        "--query",
        "principalId",
        "--output",
        "tsv",
    ])
}

/// Builds and runs the test program on the machine, and returns the results it writes. `source` is
/// the suite's folder, and `image` is the one the program is built and run in.
pub(super) fn test(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    source: &Path,
    folder: &Path,
    image: &str,
    program: Program,
    settings: &[Setting],
) -> Result<Results, Box<dyn Error>> {
    let file = folder.join("machine.sh");
    fs::write(&file, script(source, image, program, settings)?)?;
    let path = file.display().to_string();
    let answer = az(&[
        "vm",
        "run-command",
        "invoke",
        "--name",
        &names.account,
        "--resource-group",
        &names.group,
        "--command-id",
        "RunShellScript",
        "--scripts",
        &format!("@{path}"),
        "--query",
        "value[0].message",
        "--output",
        "json",
    ])
    // The path can hold the user's name.
    .map_err(|error| error.replace(&path, "machine.sh"))?;
    results(&serde_json::from_str::<String>(&answer)?)
}

/// The results in what a script printed.
pub(super) fn results(printed: &str) -> Result<Results, Box<dyn Error>> {
    let results = printed
        .lines()
        .find_map(|line| line.strip_prefix(RESULTS))
        .ok_or_else(|| format!("the test program failed in Azure: {printed}"))?;
    Ok(serde_json::from_str(results)?)
}

/// The script that builds and runs the program on the machine, with the program's files in it.
fn script(
    source: &Path,
    image: &str,
    program: Program,
    settings: &[Setting],
) -> Result<String, Box<dyn Error>> {
    let mut script = START.to_owned();
    script.push_str(&files(source, program)?);
    write!(
        script,
        "podman run --rm --init --network host --timeout {TIME_LIMIT} \
         --env DOTNET_CLI_TELEMETRY_OPTOUT=1 --volume \
         \"$work/source:/source:ro\" --volume \"$work/results:/results\""
    )?;
    for (name, value) in settings {
        write!(script, " --env {}", quote(&format!("{name}={value}")))?;
    }
    let command = quote(&command(program)?);
    writeln!(script, " -- {} bash -euc {command}", quote(image))?;
    script.push_str(PRINT);
    Ok(script)
}

/// The command that builds the program from `/source` and runs it.
pub(super) fn command(program: Program) -> Result<String, &'static str> {
    let build = match program {
        Program::Dotnet { .. } => {
            "cp -r /source /build && cd /build && dotnet restore --locked-mode && dotnet publish \
             --no-restore -c Release -o /acceptance"
                .to_owned()
        }
        Program::Python { .. } => format!("cp -r /source /acceptance && {PYTHON_PACKAGES}"),
        Program::Node(_) => return Err("no Node program runs in Azure"),
    };
    let (start, file) = program.command();
    Ok(format!(
        "{build} && {start} /acceptance/{file} --results /results/results.json"
    ))
}

/// The part of a script that writes the program's files to `$work/source`.
pub(super) fn files(source: &Path, program: Program) -> Result<String, Box<dyn Error>> {
    let (Program::Dotnet { folder, .. } | Program::Python { folder, .. }) = program else {
        return Err("no Node program runs in Azure".into());
    };
    let mut script = String::new();
    let mut files = fs::read_dir(source.join(folder))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    // The build on this machine adds folders next to the program's files.
    files.retain(|file| file.is_file());
    files.sort();
    for file in files {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("a file of the test program has a name that isn't UTF-8")?;
        let mut text = fs::read_to_string(&file)?;
        if text.lines().any(|line| line == END) {
            return Err(format!("{name} has the line that ends a file in the script").into());
        }
        if !text.ends_with('\n') {
            text.push('\n');
        }
        write!(
            script,
            "cat >\"$work\"/source/{} <<'{END}'\n{text}{END}\n",
            quote(name)
        )?;
    }
    Ok(script)
}

/// Quotes a word for a shell.
pub(super) fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests;
