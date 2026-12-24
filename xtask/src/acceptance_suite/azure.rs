//! Runs a suite's client tests against Azure, to check that the answers the suite expects are the
//! ones Azure gives.
//!
//! A person runs this with their own Azure CLI sign-in. Each run creates a resource group with a
//! random name and a storage account in it, passes the account's address and key to the test
//! program, and deletes the group when the program ends, whatever its result. The key stays in
//! this process and the program's environment.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use serde::{Deserialize, Serialize};

use super::{ENGINE, ROOT, Suite, copy_tree, dotnet, mount, sdk_image, stream};
use crate::version;

const CLI: &str = if cfg!(windows) { "az.cmd" } else { "az" };
/// The settings that keep the Azure CLI from sending telemetry or checking for a newer version.
const CLI_OPT_OUTS: [(&str, &str); 2] = [
    ("AZURE_CORE_COLLECT_TELEMETRY", "false"),
    ("AZURE_CORE_CHECK_VERSION", "false"),
];
const REGION: &str = "eastus";
/// How many seconds the test program may run, so a program that hangs doesn't keep the resource
/// group. It waits up to 5 minutes for the account, and up to 2 minutes for each deadline.
const TIME_LIMIT: &str = "1800";

/// The tag that marks a resource group with the run that created it. Azure reserves tag names that
/// start with `azure`.
const TAG: &str = "acceptance-run";

/// The resources one run creates.
struct Names {
    group: String,
    account: String,
    /// The value of the group's [`TAG`]. It is random on its own, so a group that only has this
    /// run's name doesn't match.
    run: String,
}

impl Names {
    /// Storage account names are unique across Azure, and have 3 to 24 lowercase letters and
    /// digits.
    fn new(random: u64, run: u64) -> Self {
        Self {
            group: format!("azure-double-acceptance-{random:016x}"),
            account: format!("double{random:016x}"),
            run: format!("{run:016x}"),
        }
    }
}

/// What the test program needs to reach the account.
struct Account {
    endpoint: String,
    key: String,
}

/// The file the test program writes.
#[derive(Deserialize)]
struct Results {
    started: String,
    versions: BTreeMap<String, String>,
    cases: Vec<Case>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Case {
    id: String,
    outcome: String,
    detail: String,
    tests: Vec<String>,
    responses: Vec<String>,
}

/// What a run leaves behind. It holds no subscription, account or key.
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

/// Runs the suite's test program, whose assembly is `program`, against a new account in
/// `subscription`. Succeeds when every case the suite requires passed or was skipped with a
/// reason, and the resource group is deleted.
pub(super) fn run(
    root: &Path,
    work: &Path,
    suite: &Suite,
    program: &str,
    subscription: &str,
    report: &Path,
) -> Result<ExitCode, Box<dyn Error>> {
    let source = root.join(ROOT).join(suite.name);
    let required = required(&fs::read_to_string(source.join("suite.toml"))?)?;
    let (commit, uncommitted_changes) =
        version::head(root).ok_or("the report names the commit, so run this in a Git checkout")?;
    // Everything that can fail without Azure comes before the first resource.
    let copy = work.join("source");
    copy_tree(&source, &copy)?;
    let built = work.join("program");
    dotnet(
        &copy,
        &copy,
        &built,
        "dotnet publish --no-restore -c Release -o /output",
    )?;
    let containerfile = fs::read_to_string(source.join("Client.Containerfile"))?;
    let sdk = sdk_image(&containerfile).ok_or("the Containerfile names no .NET SDK image")?;

    #[expect(
        clippy::disallowed_methods,
        reason = "a run's names must differ from every other run's, and no test reads them"
    )]
    let [name, run] = [(); 2].map(|()| RandomState::new().hash_one(std::process::id()));
    let names = Names::new(name, run);
    with_account(&mut azure_cli, &names, subscription, |account| {
        let results = test(work, &built, sdk, program, account)?;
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

/// Runs the Azure CLI. Its arguments never hold the account's key.
fn azure_cli(args: &[&str]) -> Result<String, String> {
    let output = cli_command(args)
        .output()
        .map_err(|error| format!("could not start {CLI}: {error}"))?;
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
    command.envs(CLI_OPT_OUTS).stdin(Stdio::null()).args(args);
    command
}

/// Creates a resource group and an account in it, passes the account to `work`, and deletes the
/// group. Returns what `work` returned, or one error that holds what failed and says when the group
/// is still there. Errors don't hold `subscription`, because people paste them into issues.
///
/// The group must not exist before the run, and the run tags the group it creates, so the group it
/// deletes is one it created.
fn with_account<T>(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    subscription: &str,
    work: impl FnOnce(&Account) -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    let group = names.group.as_str();
    let mut az = |args: &[&str]| {
        az(&[args, &["--subscription", subscription]].concat())
            .map_err(|error| error.replace(subscription, "<subscription>"))
    };
    // Without the registration, creating the account fails with an error that says the subscription
    // doesn't exist. Registering changes the subscription for good, so that is left to its owner.
    let state = az(&[
        "provider",
        "show",
        "--namespace",
        "Microsoft.Storage",
        "--query",
        "registrationState",
        "--output",
        "tsv",
    ])?;
    if state != "Registered" {
        return Err(format!(
            "The subscription's Microsoft.Storage registration state is {state:?}. Register it \
             with: az provider register --namespace Microsoft.Storage --wait --subscription \
             <subscription>"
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
    let result = created
        .map_err(Into::into)
        .and_then(|_| create_account(&mut az, names))
        .and_then(|account| work(&account));
    let removed = remove(&mut az, names, made);
    match (result, removed) {
        (result, Ok(())) => result,
        (Ok(_), Err(left)) => Err(left.into()),
        (Err(error), Err(left)) => Err(format!("{error}\n{left}").into()),
    }
}

fn create_account(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
) -> Result<Account, Box<dyn Error>> {
    let Names { group, account, .. } = names;
    let endpoint = az(&[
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
        "primaryEndpoints.queue",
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
    Ok(Account { endpoint, key })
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

/// Runs the test program in the SDK image it was built in, and reads the results it writes.
fn test(
    work: &Path,
    built: &Path,
    sdk: &str,
    program: &str,
    account: &Account,
) -> Result<Results, Box<dyn Error>> {
    let output = work.join("results");
    fs::create_dir_all(&output)?;
    stream(&mut test_command(built, &output, sdk, program, account))?;
    Ok(serde_json::from_str(&fs::read_to_string(
        output.join("results.json"),
    )?)?)
}

/// The key goes through the environment, because other users of the machine can read arguments.
/// `--init` lets the container exit when the program crashes, because a .NET program that is the
/// container's first process hangs instead.
fn test_command(
    built: &Path,
    output: &Path,
    sdk: &str,
    program: &str,
    account: &Account,
) -> Command {
    let mut assembly = OsString::from("/acceptance/");
    assembly.push(program);
    let mut command = Command::new(ENGINE);
    command
        .env("QUEUE_ENDPOINT", &account.endpoint)
        .env("QUEUE_AZURE_KEY", &account.key)
        .args(["run", "--rm", "--init", "--timeout", TIME_LIMIT])
        .args(["--env", "QUEUE_ENDPOINT", "--env", "QUEUE_AZURE_KEY"])
        .arg("--volume")
        .arg(mount(built, "/acceptance:ro"))
        .arg("--volume")
        .arg(mount(output, "/results"))
        .arg(sdk)
        .args([OsStr::new("dotnet"), &assembly])
        .args(["--results", "/results/results.json"]);
    command
}

#[cfg(test)]
mod tests;
