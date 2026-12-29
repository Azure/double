//! Runs a suite's client tests against Azure, to check that the answers the suite expects are the
//! ones Azure gives.
//!
//! A person runs this with their own Azure CLI sign-in. Each run creates a resource group with a
//! random name, passes the settings that the suite's [`Fixture`] needs to the test program, and
//! deletes the group when the program ends, whatever its result. An account's key or a temporary
//! application's secret stays in this process and the program's environment, and the program gets no
//! other credential.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use serde::{Deserialize, Serialize};

use super::{DOTNET_SDK, ENGINE, ROOT, Suite, copy_tree, dotnet, mount, pinned_image, stream};
use crate::version;

mod entra;
mod vault;

const CLI: &str = if cfg!(windows) { "az.cmd" } else { "az" };
/// The settings that keep the Azure CLI from sending telemetry or checking for a newer version.
const CLI_OPT_OUTS: [(&str, &str); 2] = [
    ("AZURE_CORE_COLLECT_TELEMETRY", "false"),
    ("AZURE_CORE_CHECK_VERSION", "false"),
];
const REGION: &str = "eastus";
/// How many seconds the test program may run, so a program that hangs doesn't keep the resource
/// group. It waits up to 5 minutes for a storage account or 10 minutes for a vault, and up to 2
/// minutes for each deadline.
const TIME_LIMIT: &str = "1800";

/// The tag that marks a resource group, application, service principal, or vault with the run that
/// created it. Azure reserves tag names that start with `azure`.
const TAG: &str = "acceptance-run";

/// The repository of the image that Node programs run in.
const NODE: &str = "/azurelinux/base/nodejs:";

/// The repository of the image that Python programs run in.
const PYTHON: &str = "/azurelinux/base/python:";

/// Installs a Python program's locked packages at the path from which the program later uses them.
const PYTHON_PACKAGES: &str = "python3 -m venv /acceptance/venv && /acceptance/venv/bin/python -m \
                               pip install --quiet --require-hashes -r \
                               /acceptance/requirements-lock.txt";

/// A suite's test programs that can also run against Azure, one after the other.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Client {
    /// Each program reports its own cases, and together they report every case the suite requires.
    pub(super) programs: &'static [Program],
    pub(super) fixture: Fixture,
}

/// How a test program is built and started. It runs in the image that the suite's Containerfile
/// pins for its language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Program {
    /// The assembly of a .NET project, and the project's folder in the suite.
    Dotnet {
        folder: &'static str,
        assembly: &'static str,
    },
    /// The script of a Node package.
    Node(&'static str),
    /// A Python script, which `requirements-lock.txt` next to it locks the packages of.
    Python(&'static str),
}

impl Program {
    /// The repository of the image it runs in.
    pub(super) fn repository(self) -> &'static str {
        match self {
            Self::Dotnet { .. } => DOTNET_SDK,
            Self::Node(_) => NODE,
            Self::Python(_) => PYTHON,
        }
    }

    /// Builds the program from `source` into `output`, and returns the image to run it in.
    fn build(
        self,
        source: &Path,
        output: &Path,
        containerfile: &str,
    ) -> Result<String, Box<dyn Error>> {
        let image = match self {
            Self::Dotnet { folder, .. } => {
                dotnet(
                    source,
                    &source.join(folder),
                    output,
                    "dotnet publish --no-restore -c Release -o /output",
                )?;
                pinned_image(containerfile, self.repository())
                    .ok_or("the Containerfile names no .NET SDK image")?
            }
            Self::Node(_) => {
                let image = pinned_image(containerfile, self.repository())
                    .ok_or("the Containerfile names no Node image")?;
                copy_tree(source, output)?;
                stream(
                    Command::new(ENGINE)
                        .args(["run", "--rm", "--workdir", "/acceptance", "--volume"])
                        .arg(mount(output, "/acceptance"))
                        .args(["--entrypoint", "npm", image, "ci"])
                        .args(["--ignore-scripts", "--no-audit", "--no-fund"]),
                )?;
                image
            }
            Self::Python(_) => {
                let image = pinned_image(containerfile, self.repository())
                    .ok_or("the Containerfile names no Python image")?;
                copy_tree(source, output)?;
                stream(
                    Command::new(ENGINE)
                        .args(["run", "--rm", "--volume"])
                        .arg(mount(output, "/acceptance"))
                        .args([image, "bash", "-euc", PYTHON_PACKAGES]),
                )?;
                image
            }
        };
        Ok(image.to_owned())
    }

    /// The program that starts it, and its file.
    fn command(self) -> (&'static str, &'static str) {
        match self {
            Self::Dotnet { assembly, .. } => ("dotnet", assembly),
            Self::Node(script) => ("node", script),
            Self::Python(script) => ("/acceptance/venv/bin/python", script),
        }
    }
}

/// What a test program needs in the run's resource group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fixture {
    /// A storage account that exists, with its Queue Storage address and key.
    QueueAccount,
    /// A storage account that exists, with its Blob Storage address and key.
    BlobAccount,
    /// A storage account that exists, with its Blob and Queue Storage addresses and key.
    BlobAndQueue,
    /// A key vault that may not exist everywhere yet, with an application that can use its secrets.
    Vault,
}

impl Fixture {
    /// The resource provider that creates it.
    fn provider(self) -> &'static str {
        match self {
            Self::QueueAccount | Self::BlobAccount | Self::BlobAndQueue => "Microsoft.Storage",
            Self::Vault => "Microsoft.KeyVault",
        }
    }
}

/// An environment variable of the test program.
type Setting = (&'static str, String);

/// The names of one run's resources.
struct Names {
    group: String,
    account: String,
    /// The value of [`TAG`]. It is random on its own, so something that only has this run's name
    /// doesn't match.
    run: String,
}

impl Names {
    /// Storage account and key vault names are unique across Azure. An account's name has 3 to 24
    /// lowercase letters and digits, and a vault's name can also be that.
    fn new(random: u64, run: u64) -> Self {
        Self {
            group: format!("azure-double-acceptance-{random:016x}"),
            account: format!("double{random:016x}"),
            run: format!("{run:016x}"),
        }
    }
}

/// The file a test program writes.
#[derive(Deserialize)]
struct Results {
    started: String,
    versions: BTreeMap<String, String>,
    cases: Vec<Case>,
}

impl Results {
    /// The results of a suite's programs as one, which started when the first program did.
    fn join(all: impl IntoIterator<Item = Self>) -> Option<Self> {
        all.into_iter().reduce(|mut joined, next| {
            joined.versions.extend(next.versions);
            joined.cases.extend(next.cases);
            joined
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Case {
    id: String,
    outcome: String,
    detail: String,
    tests: Vec<String>,
    responses: Vec<String>,
}

/// What a run leaves behind. It holds no subscription, tenant, account, vault, key, or secret.
#[derive(Serialize)]
struct Report<'a> {
    suite: &'a str,
    commit: &'a str,
    /// Whether tracked files differed from the commit.
    uncommitted_changes: bool,
    region: &'a str,
    started: &'a str,
    versions: &'a BTreeMap<String, String>,
    cases: &'a [Case],
}

/// Runs the suite's test program against new resources in `subscription`. Succeeds when every case
/// the suite requires passed or was skipped with a reason, and the resource group is deleted.
pub(super) fn run(
    root: &Path,
    work: &Path,
    suite: &Suite,
    client: &Client,
    account: &Account<'_>,
    report: &Path,
) -> Result<ExitCode, Box<dyn Error>> {
    let source = root.join(ROOT).join(suite.name);
    let required = required(&fs::read_to_string(source.join("suite.toml"))?)?;
    let (commit, uncommitted_changes) =
        version::head(root).ok_or("the report names the commit, so run this in a Git checkout")?;
    // Everything that can fail without Azure comes before the first resource.
    let copy = work.join("source");
    copy_tree(&source, &copy)?;
    let containerfile = fs::read_to_string(source.join("Client.Containerfile"))?;
    let mut programs = Vec::new();
    for (index, program) in client.programs.iter().enumerate() {
        let folder = work.join(format!("program-{index}"));
        let image = program.build(&copy, &folder.join("built"), &containerfile)?;
        programs.push((*program, folder, image));
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a run's names must differ from every other run's, and no test reads them"
    )]
    let [name, run] = [(); 2].map(|()| RandomState::new().hash_one(std::process::id()));
    let names = Names::new(name, run);
    let fixture = client.fixture;
    in_test_tenant(&mut azure_cli, &names, account, fixture, |settings| {
        let mut all = Vec::new();
        for (program, folder, image) in &programs {
            all.push(test(folder, image, *program, settings)?);
        }
        let results = Results::join(all).ok_or("the suite has no program for Azure")?;
        let text = serde_json::to_string_pretty(&Report {
            suite: suite.name,
            commit: &commit,
            uncommitted_changes,
            region: REGION,
            started: &results.started,
            versions: &results.versions,
            cases: &results.cases,
        })?;
        fs::write(report, text + "\n")?;
        let problems = problems(&required, &results.cases);
        let mut out = io::stdout().lock();
        for case in &results.cases {
            writeln!(out, "{} {}: {}", case.outcome, case.id, case.detail)?;
        }
        for problem in &problems {
            writeln!(out, "{problem}")?;
        }
        writeln!(out, "Report: {}", report.display())?;
        Ok(if problems.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        })
    })
}

/// Where a run against Azure creates its resources.
pub(super) struct Account<'a> {
    pub(super) subscription: &'a str,
    /// The tenant for tests that the person who started the run named.
    pub(super) test_tenant: &'a str,
}

/// Runs [`with_group`] only when the subscription is in the named test tenant, so a run can't
/// create anything in another tenant by mistake. Errors don't hold the subscription or a tenant ID.
fn in_test_tenant<T>(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    account: &Account<'_>,
    fixture: Fixture,
    work: impl FnOnce(&[Setting]) -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    let Account {
        subscription,
        test_tenant,
    } = *account;
    let tenant = az(&[
        "account",
        "show",
        "--query",
        "tenantId",
        "--output",
        "tsv",
        "--subscription",
        subscription,
    ])
    .map_err(|error| error.replace(subscription, "<subscription>"))?;
    if !tenant.eq_ignore_ascii_case(test_tenant) {
        return Err("the subscription isn't in the tenant that --test-tenant names".into());
    }
    with_group(az, names, subscription, fixture, work)
}

/// The cases a suite file requires.
fn required(suite: &str) -> Result<Vec<String>, Box<dyn Error>> {
    #[derive(Deserialize)]
    struct File {
        required: Vec<String>,
    }
    Ok(toml::from_str::<File>(suite)?.required)
}

/// Why the results don't confirm the suite: a required case that is missing, or neither passed
/// nor was skipped, and results in which no case passed.
fn problems(required: &[String], cases: &[Case]) -> Vec<String> {
    let mut problems = Vec::new();
    for id in required {
        match cases.iter().find(|case| case.id == *id) {
            None => problems.push(format!("The results have no case {id}.")),
            Some(case) if case.outcome != "passed" && case.outcome != "skipped" => {
                problems.push(format!("Azure didn't give the answer {id} expects."));
            }
            Some(_) => {}
        }
    }
    if !cases.iter().any(|case| case.outcome == "passed") {
        problems.push("No case passed.".to_owned());
    }
    problems
}

/// Runs the Azure CLI. Its arguments never hold an account's key, a secret, or a token.
///
/// `az rest` signs in to Microsoft Graph for the tenant of the CLI's default subscription, whatever
/// `--subscription` says, so it could create an application in the wrong tenant. It gets a token
/// for the subscription's own tenant instead.
fn azure_cli(args: &[&str]) -> Result<String, String> {
    with_token(args, cli_output)
}

/// Passes `args` to `cli`. An `az rest` command also gets a token on its standard input, because
/// other users of the machine can read arguments.
fn with_token(
    args: &[&str],
    mut cli: impl FnMut(&[&str], &str) -> Result<String, String>,
) -> Result<String, String> {
    if args.first() != Some(&"rest") {
        return cli(args, "");
    }
    let subscription = args
        .iter()
        .skip_while(|arg| **arg != "--subscription")
        .nth(1)
        .ok_or("az rest needs a subscription")?;
    let header = cli(
        &[
            "account",
            "get-access-token",
            "--resource-type",
            "ms-graph",
            "--query",
            "join('', ['Authorization=Bearer ', accessToken])",
            "--output",
            "tsv",
            "--subscription",
            subscription,
        ],
        "",
    )?;
    cli(&[args, &["--headers", "@-"]].concat(), &header)
}

/// Runs the Azure CLI with `input` on its standard input, and returns what it prints.
fn cli_output(args: &[&str], input: &str) -> Result<String, String> {
    let output = cli_command(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(input.as_bytes())?;
            }
            child.wait_with_output()
        })
        .map_err(|error| format!("could not run {CLI}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{CLI} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map(|text| text.trim().to_owned())
        .map_err(|error| format!("{CLI} printed text that isn't UTF-8: {error}"))
}

fn cli_command(args: &[&str]) -> Command {
    let mut command = Command::new(CLI);
    command.envs(CLI_OPT_OUTS).stdin(Stdio::piped()).args(args);
    command
}

/// Creates a resource group and what `fixture` needs in it, passes the test program's settings to
/// `work`, and deletes the group. Returns what `work` returned, or one error that holds what failed
/// and says when the group is still there. Errors don't hold `subscription`, or the IDs that a
/// vault's setup reads, because people paste them into issues.
///
/// The group must not exist before the run, and the run tags the group it creates, so the group it
/// deletes is one it created.
fn with_group<T>(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    subscription: &str,
    fixture: Fixture,
    work: impl FnOnce(&[Setting]) -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    let group = names.group.as_str();
    let mut az = |args: &[&str]| {
        az(&[args, &["--subscription", subscription]].concat())
            .map_err(|error| error.replace(subscription, "<subscription>"))
    };
    let provider = fixture.provider();
    // Without the registration, creating a resource fails with an error that says the subscription
    // doesn't exist. Registering changes the subscription for good, so that is left to its owner.
    let state = az(&[
        "provider",
        "show",
        "--namespace",
        provider,
        "--query",
        "registrationState",
        "--output",
        "tsv",
    ])?;
    if state != "Registered" {
        return Err(format!(
            "The subscription's {provider} registration state is {state:?}. Register it with: az \
             provider register --namespace {provider} --wait --subscription <subscription>"
        )
        .into());
    }
    match az(&["group", "exists", "--name", group])?.as_str() {
        "false" => {}
        "true" => return Err(format!("the resource group {group} already exists").into()),
        other => return Err(format!("az group exists printed {other:?}").into()),
    }
    writeln!(
        io::stderr(),
        "Creating the resource group {group}, which this run deletes when it ends. If you stop the \
         run, delete the group with: az group delete --name {group} --subscription <subscription>"
    )?;
    if fixture == Fixture::Vault {
        writeln!(
            io::stderr(),
            "The run also creates the application {group} in the subscription's Microsoft Entra \
             tenant, and the key vault {}. If you stop the run, delete the application's app \
             registration permanently, and purge the vault after you delete the group.",
            names.account
        )?;
    }
    let created = az(&[
        "group",
        "create",
        "--name",
        group,
        "--location",
        REGION,
        "--tags",
        &format!("{TAG}={}", names.run),
        "--output",
        "none",
    ]);
    let made = created.is_ok();
    let (mut objects, mut vault) = (entra::Made::default(), vault::Made::default());
    let result = created
        .map_err(Into::into)
        .and_then(|_| match fixture {
            Fixture::QueueAccount => {
                let (queue, key) = create_account(&mut az, names, "primaryEndpoints.queue")?;
                Ok(vec![("QUEUE_ENDPOINT", queue), ("QUEUE_AZURE_KEY", key)])
            }
            Fixture::BlobAccount => {
                let (blob, key) = create_account(&mut az, names, "primaryEndpoints.blob")?;
                Ok(vec![("BLOB_ENDPOINT", blob), ("BLOB_AZURE_KEY", key)])
            }
            Fixture::BlobAndQueue => {
                let both = "join(' ', [primaryEndpoints.blob, primaryEndpoints.queue])";
                let (addresses, key) = create_account(&mut az, names, both)?;
                let (blob, queue) = addresses
                    .split_once(' ')
                    .ok_or("The Azure CLI didn't return the account's two addresses.")?;
                Ok(vec![
                    ("BLOB_ENDPOINT", blob.to_owned()),
                    ("QUEUE_ENDPOINT", queue.to_owned()),
                    ("STORAGE_AZURE_KEY", key),
                ])
            }
            Fixture::Vault => vault::create(&mut az, names, &mut objects, &mut vault),
        })
        .and_then(|settings| work(&settings));
    let mut errors: Vec<_> = [
        remove(&mut az, names, made),
        objects.remove(&mut az, names),
        vault::remove(&mut az, names, vault),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect();
    match result {
        Ok(value) if errors.is_empty() => return Ok(value),
        Ok(_) => {}
        Err(error) => errors.insert(0, error.to_string()),
    }
    Err(objects.hide(&errors.join("\n")).into())
}

/// Creates a storage account, and returns the answer to `query` about it and its key.
fn create_account(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    query: &str,
) -> Result<(String, String), Box<dyn Error>> {
    let Names { group, account, .. } = names;
    let answer = az(&[
        "storage",
        "account",
        "create",
        "--name",
        account,
        "--resource-group",
        group,
        "--location",
        REGION,
        "--sku",
        "Standard_LRS",
        "--kind",
        "StorageV2",
        "--allow-shared-key-access",
        "true",
        "--query",
        query,
        "--output",
        "tsv",
    ])?;
    let key = az(&[
        "storage",
        "account",
        "keys",
        "list",
        "--account-name",
        account,
        "--resource-group",
        group,
        "--query",
        "[?keyName=='key1'].value | [0]",
        "--output",
        "tsv",
    ])?;
    Ok((answer, key))
}

/// Deletes the group and waits until it is gone. When creating it failed, Azure may still have
/// created it, so this deletes only a group with this run's tag, and leaves any other alone.
fn remove(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: bool,
) -> Result<(), String> {
    let group = names.group.as_str();
    let mut delete = || {
        if !made {
            match az(&["group", "exists", "--name", group])?.as_str() {
                "false" => return Ok(()),
                "true" => {}
                other => return Err(format!("az group exists printed {other:?}.")),
            }
            let query = format!("tags.\"{TAG}\"");
            let tag = az(&[
                "group", "show", "--name", group, "--query", &query, "--output", "tsv",
            ])?;
            if tag != names.run {
                return Err(
                    "The group doesn't have this run's tag, so the run left it alone.".into(),
                );
            }
        }
        az(&[
            "group", "delete", "--name", group, "--yes", "--output", "none",
        ])
        .map(drop)
    };
    delete().map_err(|error| {
        format!(
            "The resource group {group} may still exist. If this run created it, delete it \
             yourself. {error}"
        )
    })
}

/// Runs the test program in the image it was built in, and reads the results it writes.
fn test(
    folder: &Path,
    image: &str,
    program: Program,
    settings: &[Setting],
) -> Result<Results, Box<dyn Error>> {
    let output = folder.join("results");
    fs::create_dir_all(&output)?;
    stream(&mut test_command(
        &folder.join("built"),
        &output,
        image,
        program,
        settings,
    ))?;
    Ok(serde_json::from_str(&fs::read_to_string(
        output.join("results.json"),
    )?)?)
}

/// The settings go through the environment, because other users of the machine can read arguments.
/// `--init` lets the container exit when the program crashes, because a .NET program that is the
/// container's first process hangs instead.
fn test_command(
    built: &Path,
    output: &Path,
    image: &str,
    program: Program,
    settings: &[Setting],
) -> Command {
    let (start, name) = program.command();
    let mut file = OsString::from("/acceptance/");
    file.push(name);
    let mut command = Command::new(ENGINE);
    command
        .envs(settings.iter().map(|(name, value)| (name, value)))
        .args(["run", "--rm", "--init", "--timeout", TIME_LIMIT])
        .args(settings.iter().flat_map(|(name, _)| ["--env", *name]))
        .arg("--volume")
        .arg(mount(built, "/acceptance:ro"))
        .arg("--volume")
        .arg(mount(output, "/results"))
        .arg(image)
        .args([OsStr::new(start), &file])
        .args(["--results", "/results/results.json"]);
    command
}

#[cfg(test)]
mod tests;
