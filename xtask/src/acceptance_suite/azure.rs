//! Runs a suite's client tests against Azure, to check that the answers the suite expects are the
//! ones Azure gives.
//!
//! A person runs this with their own Azure CLI sign-in. Each run creates what the suite's
//! [`Fixture`] names, with a random name, passes its settings to the test program, and deletes
//! everything it created when the program ends, whatever its result. An account's key or a temporary
//! application's secret stays in this process and the program's environment, and the program gets no
//! other credential.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::iter;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};

use factory_exchanges::{RECORDING, RULES, Recording, Rules, Run, Search};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::dotnet::pinned_reference;
use super::{DOTNET_SDK, ENGINE, ROOT, Suite, copy_tree, dotnet, mount, pinned_image, stream};
use crate::version;

mod app;
mod directory;
mod entra;
mod group_application;
mod machine;
mod vault;

const CLI: &str = if cfg!(windows) { "az.cmd" } else { "az" };
/// The settings that keep the Azure CLI from sending telemetry or checking for a newer version.
const CLI_OPT_OUTS: [(&str, &str); 2] = [
    ("AZURE_CORE_COLLECT_TELEMETRY", "false"),
    ("AZURE_CORE_CHECK_VERSION", "false"),
];
/// Where a run creates its resource group. A subscription can have no quota for App Service in one
/// region and have it in another.
const REGION: &str = "westus3";
/// How many seconds the test program may run, so a program that hangs doesn't keep the resource
/// group. It waits up to 5 minutes for a storage account or a Service Bus namespace or 10 minutes
/// for a vault, a directory, or a role, up to 5.5 minutes for a signature that expired, and up to
/// 2 minutes for each other deadline. The `service-bus` suite's cases together can take more than
/// 30 minutes.
const TIME_LIMIT: &str = "3600";

/// Starts the test program that its arguments name, with a file of its own for the results. The
/// results go to the container's standard output, and what the program prints goes to standard
/// error, so the two don't mix.
const START: &str = r#"exec 3>&1 >&2; exec "$@" --results /dev/fd/3"#;

/// The tag that marks everything a run creates with that run. Azure reserves tag names that start
/// with `azure`.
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
    /// The cases the programs skip on Azure, for a suite that checks that they skip no other case.
    pub(super) skips: Option<&'static [&'static str]>,
    /// Why the suite's requests and answers aren't compared with Azure's. `None` for a suite whose
    /// programs record them, which needs rules and a recording.
    pub(super) not_compared: Option<&'static str>,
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
    /// A Python script in the suite's folder `folder`, which `requirements-lock.txt` there locks the
    /// packages of.
    Python {
        folder: &'static str,
        script: &'static str,
    },
}

impl Program {
    /// The file a person knows the program by: the assembly or the script.
    fn file(self) -> &'static str {
        match self {
            Self::Dotnet { assembly, .. } => assembly,
            Self::Node(script) | Self::Python { script, .. } => script,
        }
    }

    /// The repository of the image it runs in.
    pub(super) fn repository(self) -> &'static str {
        match self {
            Self::Dotnet { .. } => DOTNET_SDK,
            Self::Node(_) => NODE,
            Self::Python { .. } => PYTHON,
        }
    }

    /// The image of the program's repository that `containerfile` pins. A Containerfile the
    /// service owns names it, so it's refused unless it's a [`pinned_reference`], and each
    /// command that runs it names it after `--`, after which the engine reads no option.
    fn image(self, containerfile: &str) -> Result<String, Box<dyn Error>> {
        let image = pinned_image(containerfile, self.repository()).ok_or_else(|| {
            let runtime = match self {
                Self::Dotnet { .. } => ".NET SDK",
                Self::Node(_) => "Node",
                Self::Python { .. } => "Python",
            };
            format!("the Containerfile names no {runtime} image")
        })?;
        if !pinned_reference(&image) {
            return Err(format!(
                "the image `{image}` needs to be a whole reference, \
                 `registry/name:tag@sha256:<64 lowercase hex digits>`, so that one commit always \
                 runs in one image and the engine never reads it as an option"
            )
            .into());
        }
        Ok(image)
    }

    /// Builds the program from `staged` into `output`, and returns the image to run it in.
    fn build(
        self,
        staged: &Staged,
        output: &Path,
        containerfile: &str,
    ) -> Result<String, Box<dyn Error>> {
        let source = &staged.source();
        let image = match self {
            Self::Dotnet { folder, .. } => {
                dotnet(
                    source,
                    &staged.tree,
                    &staged.project(folder),
                    output,
                    "dotnet publish --no-restore -c Release -o /output",
                )?;
                self.image(containerfile)?
            }
            Self::Node(_) | Self::Python { .. } => {
                let image = self.image(containerfile)?;
                match self {
                    Self::Python { folder, .. } => copy_tree(&source.join(folder), output)?,
                    _ => copy_tree(source, output)?,
                }
                if let Some(mut install) = self.install(output, &image) {
                    stream(&mut install)?;
                }
                image
            }
        };
        Ok(image)
    }

    /// The `engine` command that installs the packages of a Node or Python program built into
    /// `output`, in `image`.
    fn install(self, output: &Path, image: &str) -> Option<Command> {
        let mut command = Command::new(ENGINE);
        match self {
            Self::Dotnet { .. } => return None,
            Self::Node(_) => command
                .args(["run", "--rm", "--workdir", "/acceptance", "--volume"])
                .arg(mount(output, "/acceptance"))
                .args(["--entrypoint", "npm", "--", image, "ci"])
                .args(["--ignore-scripts", "--no-audit", "--no-fund"]),
            Self::Python { .. } => command
                .args(["run", "--rm", "--volume"])
                .arg(mount(output, "/acceptance"))
                .args(["--", image, "bash", "-euc", PYTHON_PACKAGES]),
        };
        Some(command)
    }

    /// The program that starts it, and its file.
    fn command(self) -> (&'static str, &'static str) {
        match self {
            Self::Dotnet { assembly, .. } => ("dotnet", assembly),
            Self::Node(script) => ("node", script),
            Self::Python { script, .. } => ("/acceptance/venv/bin/python", script),
        }
    }
}

/// What a test program needs in the subscription or its tenant.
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
    /// Users, groups, and applications that may not exist everywhere yet. They are in the
    /// subscription's Microsoft Entra tenant, and need no resource group.
    Directory,
    /// A virtual machine and an App Service app with managed identities, on both of which the
    /// programs run, and a key vault that one of the machine's identities can use.
    MachineAndApp,
    /// An application that can create Service Bus namespaces in the resource group.
    ServiceBus,
    /// An application that can create Event Hubs namespaces in the resource group.
    EventHubs,
}

impl Fixture {
    /// The resource providers that create it in the run's resource group.
    fn providers(self) -> &'static [&'static str] {
        match self {
            Self::QueueAccount | Self::BlobAccount | Self::BlobAndQueue => &["Microsoft.Storage"],
            Self::Vault => &["Microsoft.KeyVault"],
            Self::Directory => &[],
            Self::MachineAndApp => &[
                "Microsoft.Compute",
                "Microsoft.KeyVault",
                "Microsoft.ManagedIdentity",
                "Microsoft.Network",
                "Microsoft.Web",
            ],
            Self::ServiceBus => &["Microsoft.ServiceBus"],
            Self::EventHubs => &["Microsoft.EventHub"],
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
    /// The password of the run's users, which can't sign in, or of its virtual machine, which
    /// nothing outside it can connect to.
    password: String,
}

impl Names {
    /// The names of storage accounts, key vaults, App Service apps, and Service Bus and Event Hubs
    /// namespaces are unique across Azure. An account's name has 3 to 24 lowercase letters and
    /// digits. A vault's or an app's name can also be that, and so can a namespace's name when it
    /// starts with a letter and has at least 6 characters.
    fn new(random: u64, run: u64, password: u64) -> Self {
        Self {
            group: format!("azure-double-acceptance-{random:016x}"),
            account: format!("double{random:016x}"),
            run: format!("{run:016x}"),
            // Microsoft Entra ID and Azure Virtual Machines want three kinds of characters.
            password: format!("Aa-{password:016x}"),
        }
    }
}

/// The file a test program writes.
#[derive(Deserialize)]
struct Results {
    started: String,
    versions: BTreeMap<String, String>,
    /// The values of the program's run that its exchanges hold.
    #[serde(flatten)]
    run: Run,
    cases: Vec<Case>,
}

impl Results {
    /// Makes each exchange comparable with the suite's rules, or drops the exchanges of a suite
    /// without rules, which isn't compared. `secrets` are values that no exchange may hold.
    fn comparable(&mut self, rules: Option<&Rules>, secrets: Vec<String>) -> Result<(), String> {
        self.run.secrets = secrets;
        for case in &mut self.cases {
            case.exchanges = match rules {
                Some(rules) => rules
                    .case(&case.exchanges, &self.run)
                    .map_err(|error| format!("In an exchange of the case {}, {error}.", case.id))?,
                None => Vec::new(),
            };
        }
        Ok(())
    }

    /// The cases that passed and hold no exchange, which nothing compares with Azure Double's.
    fn unrecorded(&self) -> Vec<&str> {
        self.cases
            .iter()
            .filter(|case| case.outcome == "passed" && case.exchanges.is_empty())
            .map(|case| case.id.as_str())
            .collect()
    }

    /// The results of a suite's programs as one, which started when the first program did.
    fn join(all: impl IntoIterator<Item = Self>) -> Option<Self> {
        all.into_iter().reduce(|mut joined, next| {
            joined.versions.extend(next.versions);
            joined.cases.extend(next.cases);
            joined
        })
    }

    /// The joined results without the run's private values, as the report and the output show them.
    fn publish(
        all: impl IntoIterator<Item = Self>,
        names: &Names,
        settings: &[Setting],
    ) -> Option<Self> {
        let mut results = Self::join(all)?;
        for case in &mut results.cases {
            case.hide(names, settings);
        }
        Some(results)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Case {
    id: String,
    outcome: String,
    detail: String,
    tests: Vec<String>,
    responses: Vec<String>,
    /// Each request of the case and the response to it.
    /// [`Results::comparable`] replaces the secrets and the values that change from run to run.
    #[serde(default, skip_serializing)]
    exchanges: Vec<Value>,
}

impl Case {
    /// Replaces the names of what the run created and the settings of its programs, which hold the
    /// subscription, the tenant, and secrets. A failure's detail can quote an address that has them.
    fn hide(&mut self, names: &Names, settings: &[Setting]) {
        let search = Search::new();
        let names = [("group", &names.group), ("name", &names.account)];
        let settings = settings.iter().map(|(name, value)| (*name, value));
        for (name, value) in names.into_iter().chain(settings) {
            if value == REGION {
                continue;
            }
            for text in iter::once(&mut self.detail).chain(&mut self.responses) {
                *text = text.replace(value.as_str(), &format!("<{name}>"));
                // A client can quote a value in another encoding, which has no text to replace.
                if search.holds(text, value) {
                    *text = format!("The text is left out, because it holds <{name}> encoded.");
                }
            }
        }
    }
}

/// The text of the suite's recording, which the acceptance check compares Azure Double's
/// exchanges with: the exchanges of each case that passed against Azure, and the reason of each
/// case the run skipped. Fails when `rules` don't allow a part of it or it holds one of the
/// `private` values, so nothing writes such a recording.
fn recording(
    suite: &str,
    results: &Results,
    rules: &Rules,
    private: &[String],
) -> Result<String, Box<dyn Error>> {
    let with = |outcome: &'static str| {
        results
            .cases
            .iter()
            .filter(move |case| case.outcome == outcome)
    };
    let cases: BTreeMap<_, _> = with("passed")
        .map(|case| (case.id.clone(), case.exchanges.clone()))
        .collect();
    let recording = Recording {
        suite: suite.to_owned(),
        region: REGION.to_owned(),
        versions: results.versions.clone(),
        skipped: with("skipped")
            .map(|case| (case.id.clone(), case.detail.clone()))
            .collect(),
        cases,
    };
    recording.check(rules, private)?;
    Ok(serde_json::to_string_pretty(&recording)? + "\n")
}

/// What a run leaves in `target`. It holds no subscription, tenant, account, vault, namespace, key,
/// or secret.
#[derive(Serialize)]
struct Report<'a> {
    suite: &'a str,
    commit: &'a str,
    /// Whether tracked files differed from the commit.
    uncommitted_changes: bool,
    /// Where the run's resource group was, if it had one.
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<&'a str>,
    started: &'a str,
    versions: &'a BTreeMap<String, String>,
    cases: &'a [Case],
}

/// The copy of a suite that its programs are built from.
pub(super) struct Staged {
    /// A copy of the suite's top folder in `tests/acceptance`, such as `storage` for
    /// `storage/blob`, because a project can compile a file that its suite shares with another.
    pub(super) tree: PathBuf,
    /// The suite's folder in the copy, which is empty for the top folder. It has `/` on every host.
    suite: String,
}

impl Staged {
    /// The suite's folder.
    pub(super) fn source(&self) -> PathBuf {
        self.tree.join(&self.suite)
    }

    /// The path in the copy of the suite's folder `folder`, for a Linux container. It has `/` on
    /// every host, because a container reads `\` as an escape.
    pub(super) fn project(&self, folder: &str) -> String {
        if self.suite.is_empty() {
            folder.to_owned()
        } else {
            format!("{}/{folder}", self.suite)
        }
    }
}

/// Copies what the suite's programs are built from to `work`.
pub(super) fn staged(root: &Path, suite: &Suite, work: &Path) -> Result<Staged, Box<dyn Error>> {
    let (top, inner) = suite.name.split_once('/').unwrap_or((suite.name, ""));
    let tree = work.join("source");
    copy_tracked(root, &format!("{ROOT}/{top}"), &tree)?;
    Ok(Staged {
        tree,
        suite: inner.to_owned(),
    })
}

/// Runs the suite's test program against new resources in `subscription`. Succeeds when every case
/// the suite requires passed or was skipped with a reason, only the cases that `client.skips` names
/// were skipped, and everything it created is deleted.
pub(super) fn run(
    root: &Path,
    work: &Path,
    suite: &Suite,
    client: &Client,
    account: &Account<'_>,
    report: &Path,
) -> Result<ExitCode, Box<dyn Error>> {
    let source = root.join(ROOT).join(suite.name);
    // Everything that can fail without Azure comes before the first resource.
    let required = required(&fs::read_to_string(source.join("suite.toml"))?)?;
    let rules = if client.not_compared.is_none() {
        let rules = fs::read_to_string(source.join(RULES))
            .map_err(|error| format!("The suite {} needs {RULES}: {error}.", suite.name))?;
        Some(Rules::parse(&rules)?)
    } else {
        None
    };
    let (commit, uncommitted_changes) =
        version::head(root).ok_or("the report names the commit, so run this in a Git checkout")?;
    let staged = staged(root, suite, work)?;
    let containerfile = fs::read_to_string(source.join("Client.Containerfile"))?;
    let mut programs = Vec::new();
    for (index, program) in client.programs.iter().enumerate() {
        let folder = work.join(format!("program-{index}"));
        let image = program.build(&staged, &folder.join("built"), &containerfile)?;
        programs.push((*program, folder, image));
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a run's names must differ from every other run's, and no test reads them"
    )]
    let [name, run, password] = [(); 3].map(|()| RandomState::new().hash_one(std::process::id()));
    let names = Names::new(name, run, password);
    let fixture = client.fixture;
    in_test_tenant(&mut azure_cli, &names, account, fixture, |settings| {
        let mut all = Vec::new();
        for (program, folder, image) in &programs {
            let mut runs = if fixture == Fixture::MachineAndApp {
                let mut cli = azure_cli;
                let mut az = in_subscription(&mut cli, account.subscription);
                let mut both = Vec::new();
                for test in [machine::test, app::test] {
                    both.push(test(
                        &mut az,
                        &names,
                        &staged.source(),
                        folder,
                        image,
                        *program,
                        settings,
                    )?);
                }
                both
            } else {
                vec![test(folder, image, *program, settings)?]
            };
            for results in &mut runs {
                results.comparable(rules.as_ref(), secrets(settings))?;
            }
            all.extend(runs.into_iter().map(|results| (*program, results)));
        }
        Conclusion {
            suite: suite.name,
            source: &source,
            client,
            required: &required,
            rules: rules.as_ref(),
            commit: &commit,
            uncommitted_changes,
            report,
        }
        .write(all, &names, account, settings)
    })
}

/// What a run needs, besides its programs' results, to say whether they confirm the suite.
struct Conclusion<'a> {
    suite: &'a str,
    /// The suite's folder, which holds its recording.
    source: &'a Path,
    client: &'a Client,
    /// The cases the suite requires.
    required: &'a [String],
    /// The suite's rules, or none for a suite that isn't compared.
    rules: Option<&'a Rules>,
    commit: &'a str,
    uncommitted_changes: bool,
    /// The file the report goes to.
    report: &'a Path,
}

impl Conclusion<'_> {
    /// Writes the report of `all` results, and the suite's recording if they confirm the suite.
    /// Otherwise the run fails and leaves the recording as it was.
    fn write(
        &self,
        all: Vec<(Program, Results)>,
        names: &Names,
        account: &Account<'_>,
        settings: &[Setting],
    ) -> Result<ExitCode, Box<dyn Error>> {
        let mut problems = silent(self.client, &all);
        let results = all.into_iter().map(|(_, results)| results);
        let results = Results::publish(results, names, settings)
            .ok_or("the suite has no program for Azure")?;
        let text = serde_json::to_string_pretty(&Report {
            suite: self.suite,
            commit: self.commit,
            uncommitted_changes: self.uncommitted_changes,
            region: (!self.client.fixture.providers().is_empty()).then_some(REGION),
            started: &results.started,
            versions: &results.versions,
            cases: &results.cases,
        })?;
        fs::write(self.report, text + "\n")?;
        problems.extend(self::problems(
            self.required,
            self.client.skips,
            &results.cases,
        ));
        let mut out = io::stdout().lock();
        for case in &results.cases {
            writeln!(out, "{} {}: {}", case.outcome, case.id, case.detail)?;
        }
        for problem in &problems {
            writeln!(out, "{problem}")?;
        }
        writeln!(out, "Report: {}", self.report.display())?;
        if !problems.is_empty() {
            return Ok(ExitCode::FAILURE);
        }
        if let Some(rules) = self.rules {
            let private = private(names, account, settings);
            let text = recording(self.suite, &results, rules, &private)?;
            let file = self.source.join(RECORDING);
            fs::write(&file, text)?;
            writeln!(out, "Recording: {}", file.display())?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// Copies the files that Git tracks in `folder`, a path from the repository's `root`. A run can send
/// the copy to Azure, so a developer's own files stay out of it. A link can lead to such a file, so
/// a link in place of a tracked file, or of a folder above it, is an error.
fn copy_tracked(root: &Path, folder: &str, target: &Path) -> Result<(), Box<dyn Error>> {
    let files = version::tracked(root, folder).ok_or("Git can't list the suite's files")?;
    for file in &files {
        let mut path = PathBuf::new();
        for part in Path::new(file) {
            path.push(part);
            if root.join(&path).is_symlink() {
                return Err(format!(
                    "{} is a link, and a run copies only regular files that Git tracks",
                    path.display()
                )
                .into());
            }
        }
        let copy = target.join(path.strip_prefix(folder)?);
        fs::create_dir_all(copy.parent().ok_or("a tracked file has no folder")?)?;
        fs::copy(root.join(&path), copy)
            .map_err(|error| format!("could not copy the tracked file {file}: {error}"))?;
    }
    Ok(())
}

/// Where a run against Azure creates its resources.
pub(super) struct Account<'a> {
    pub(super) subscription: &'a str,
    /// The tenant for tests that the person who started the run named.
    pub(super) test_tenant: &'a str,
}

/// Runs [`with_fixture`] only when the subscription is in the named test tenant, so a run can't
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
    with_fixture(az, names, subscription, fixture, work)
}

/// The values of the settings that hold a key or a secret, none of which an exchange may hold.
fn secrets(settings: &[Setting]) -> Vec<String> {
    settings
        .iter()
        .filter(|(name, _)| name.ends_with("_KEY") || name.ends_with("_SECRET"))
        .map(|(_, value)| value.clone())
        .collect()
}

/// What no recording may hold: each setting of the programs, and the names and IDs of what the run
/// used. The region is public.
fn private(names: &Names, account: &Account<'_>, settings: &[Setting]) -> Vec<String> {
    let Names {
        group,
        account: name,
        run,
        password,
    } = names;
    let settings = settings.iter().map(|(_, value)| value.as_str());
    [
        group,
        name,
        run,
        password,
        account.subscription,
        account.test_tenant,
    ]
    .into_iter()
    .chain(settings)
    .filter(|value| *value != REGION)
    .map(str::to_owned)
    .collect()
}

/// The cases a suite file requires.
fn required(suite: &str) -> Result<Vec<String>, Box<dyn Error>> {
    #[derive(Deserialize)]
    struct File {
        required: Vec<String>,
    }
    Ok(toml::from_str::<File>(suite)?.required)
}

/// The problem of each program that passed a case without recording an exchange, which leaves the
/// case out of the comparison. Nothing for a suite that isn't compared.
fn silent(client: &Client, all: &[(Program, Results)]) -> Vec<String> {
    if client.not_compared.is_some() {
        return Vec::new();
    }
    all.iter()
        .map(|(program, results)| (program, results.unrecorded()))
        .filter(|(_, cases)| !cases.is_empty())
        .map(|(program, cases)| {
            format!(
                "{} recorded no exchange for {}, so the acceptance check can't compare that with \
                 Azure Double. Make it write the `exchanges` of each case.",
                program.file(),
                cases.join(", ")
            )
        })
        .collect()
}

/// Why the results don't confirm the suite: a required case that is missing, or neither passed
/// nor was skipped, a case that was skipped without a reason, skipped cases other than `skips`, and
/// results in which no case passed.
fn problems(required: &[String], skips: Option<&[&str]>, cases: &[Case]) -> Vec<String> {
    let mut problems = Vec::new();
    for case in cases {
        let skipped = case.outcome == "skipped";
        if skipped && case.detail.is_empty() {
            problems.push(format!("{} was skipped without a reason.", case.id));
        }
        if skips.is_some_and(|skips| skips.contains(&case.id.as_str()) != skipped) {
            let was = if skipped { "was" } else { "wasn't" };
            problems.push(format!(
                "{} {was} skipped, unlike the suite's list.",
                case.id
            ));
        }
    }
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

/// Runs the Azure CLI. Its arguments never hold an account's key, an application's secret, or a
/// token. They do hold the password of the run's users, which can't sign in, or of its virtual
/// machine, which nothing outside it can connect to.
///
/// `az rest` signs in to the tenant of the CLI's default subscription, whatever `--subscription`
/// says, so it could create an application in the wrong tenant. It gets a token for the
/// subscription's own tenant instead.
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
    let value = |option| args.iter().skip_while(|arg| **arg != option).nth(1);
    let subscription = value("--subscription").ok_or("az rest needs a subscription")?;
    let url = value("--url").ok_or("az rest needs a URL")?;
    // A token goes only to the service it is for.
    let resource = if url.starts_with(entra::GRAPH) {
        ["--resource-type", "ms-graph"]
    } else if app::is_site(url) {
        ["--resource", "https://management.azure.com/"]
    } else {
        return Err(format!("az rest has no token for {url}"));
    };
    let header = cli(
        &[
            "account",
            "get-access-token",
            resource[0],
            resource[1],
            "--query",
            "join('', ['Authorization=Bearer ', accessToken])",
            "--output",
            "tsv",
            "--subscription",
            subscription,
        ],
        "",
    )?;
    let mut args = args.to_vec();
    // The CLI uses only the last of two `--headers` options.
    match args.iter().position(|arg| *arg == "--headers") {
        Some(headers) => args.insert(headers + 1, "@-"),
        None => args.extend(["--headers", "@-"]),
    }
    cli(&args, &header)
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

/// Runs `az` with every command in `subscription`, and keeps that value out of errors.
fn in_subscription(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    subscription: &str,
) -> impl FnMut(&[&str]) -> Result<String, String> {
    move |args| {
        az(&[args, &["--subscription", subscription]].concat())
            .map_err(|error| error.replace(subscription, "<subscription>"))
    }
}

/// What a run created, or may have created.
#[derive(Default)]
struct Made {
    /// Whether the run asked for the resource group, and whether Azure said that it created it.
    group: Option<bool>,
    vault: vault::Made,
    objects: entra::Made,
}

/// Creates what `fixture` names, passes the test program's settings to `work`, and deletes
/// everything it created. Returns what `work` returned, or one error that holds what failed and
/// says what is still there. Errors don't hold `subscription`, or the IDs and the domain that the
/// setup reads, because people paste them into issues.
///
/// The resource group must not exist before the run, and the run tags everything it creates, so it
/// deletes only what it created.
fn with_fixture<T>(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    subscription: &str,
    fixture: Fixture,
    work: impl FnOnce(&[Setting]) -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    announce_and_create(&mut io::stderr(), az, names, subscription, fixture, work)
}

/// Does what [`with_fixture`] does, and writes to `out` what the run is about to create.
fn announce_and_create<T>(
    out: &mut impl Write,
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    subscription: &str,
    fixture: Fixture,
    work: impl FnOnce(&[Setting]) -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    let mut az = in_subscription(az, subscription);
    if !fixture.providers().is_empty() {
        check_group(&mut az, &names.group, fixture.providers())?;
    }
    announce(out, names, fixture)?;
    let mut made = Made::default();
    let result = create(&mut az, names, fixture, &mut made).and_then(|settings| work(&settings));
    let mut errors: Vec<_> = [
        remove(&mut az, names, made.group),
        made.objects.remove(&mut az, names),
        vault::remove(&mut az, names, made.vault),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect();
    match result {
        Ok(value) if errors.is_empty() => return Ok(value),
        Ok(_) => {}
        Err(error) => errors.insert(0, error.to_string()),
    }
    Err(made.objects.hide(&errors.join("\n")).into())
}

/// Checks that the run can create its resource group, and resources of `providers` in it.
fn check_group(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    group: &str,
    providers: &[&str],
) -> Result<(), Box<dyn Error>> {
    // Without the registration, creating a resource fails with an error that says the subscription
    // doesn't exist. Registering changes the subscription for good, so that is left to its owner.
    for provider in providers {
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
                "The subscription's {provider} registration state is {state:?}. Register it with: \
                 az provider register --namespace {provider} --wait --subscription <subscription>"
            )
            .into());
        }
    }
    match az(&["group", "exists", "--name", group])?.as_str() {
        "false" => Ok(()),
        "true" => Err(format!("the resource group {group} already exists").into()),
        other => Err(format!("az group exists printed {other:?}").into()),
    }
}

/// Where someone who stopped a run reads how to delete what it left.
const CLEANUP: &str = "\"Clean up after an interrupted run\" in docs/run-suites-against-azure.md";

/// What a run says before it creates a key vault and its application. It holds the run's tag, for
/// the same reason as [`directory_announcement`].
fn vault_announcement(names: &Names) -> String {
    let (Names { group, account, .. }, tag) = (names, entra::tag(names));
    format!(
        "The run also creates the application {group} in the subscription's Microsoft Entra \
         tenant, and the key vault {account}, both tagged {tag}. If you stop the run, follow \
         {CLEANUP}. Delete the application's app registration and service principal permanently, \
         and purge the vault, only after you check that each has exactly this tag."
    )
}

/// What a run says before it creates objects in the tenant. It holds the run's tag, which shows
/// whoever cleans up after a stopped run that an object is this run's.
fn directory_announcement(names: &Names) -> String {
    let (group, tag) = (&names.group, entra::tag(names));
    format!(
        "Creating users, groups, and applications whose names start with {group}, and tagged \
         {tag}, in the subscription's Microsoft Entra tenant, which this run deletes when it \
         ends. Until then, one application can read the tenant's whole directory. If you stop the \
         run, follow {CLEANUP}. Delete them and the applications' service principals \
         permanently, only after you check that each has exactly this tag."
    )
}

/// Says what the run creates, and how to delete it if the run is stopped.
fn announce(out: &mut impl Write, names: &Names, fixture: Fixture) -> io::Result<()> {
    let (Names { group, account, .. }, tag) = (names, entra::tag(names));
    if fixture == Fixture::Directory {
        return writeln!(out, "{}", directory_announcement(names));
    }
    writeln!(
        out,
        "Creating the resource group {group}, tagged {tag}, which this run deletes when it ends. If \
         you stop the run, check that the group has this tag, and then delete it with: az group \
         delete --name {group} --subscription <subscription>"
    )?;
    if fixture == Fixture::Vault {
        writeln!(out, "{}", vault_announcement(names))?;
    }
    if matches!(fixture, Fixture::EventHubs | Fixture::ServiceBus) {
        writeln!(
            out,
            "The run also creates the application {group} in the subscription's Microsoft Entra \
             tenant, tagged {tag}. If you stop the run, follow {CLEANUP}. Delete the application's \
             app registration and service principal permanently, only after you check that each \
             has exactly this tag."
        )?;
    }
    if fixture == Fixture::MachineAndApp {
        writeln!(
            out,
            "The group will hold a virtual machine, an App Service app, and the key vault \
             {account}. If you stop the run, follow {CLEANUP}. Delete the group, and then purge \
             the vault, only after you check that each has exactly this tag."
        )?;
    }
    Ok(())
}

/// Creates what `fixture` names, and returns the test program's settings. `made` holds what the run
/// must delete, also when this fails.
fn create(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    fixture: Fixture,
    made: &mut Made,
) -> Result<Vec<Setting>, Box<dyn Error>> {
    if !fixture.providers().is_empty() {
        made.group = Some(false);
        az(&[
            "group",
            "create",
            "--name",
            &names.group,
            "--location",
            REGION,
            "--tags",
            &entra::tag(names),
            "--output",
            "none",
        ])?;
        made.group = Some(true);
    }
    match fixture {
        Fixture::QueueAccount => {
            let (queue, key) = create_account(az, names, "primaryEndpoints.queue")?;
            Ok(vec![("QUEUE_ENDPOINT", queue), ("QUEUE_AZURE_KEY", key)])
        }
        Fixture::BlobAccount => {
            let (blob, key) = create_account(az, names, "primaryEndpoints.blob")?;
            Ok(vec![("BLOB_ENDPOINT", blob), ("BLOB_AZURE_KEY", key)])
        }
        Fixture::BlobAndQueue => {
            let both = "join(' ', [primaryEndpoints.blob, primaryEndpoints.queue])";
            let (addresses, key) = create_account(az, names, both)?;
            let (blob, queue) = addresses
                .split_once(' ')
                .ok_or("The Azure CLI didn't return the account's two addresses.")?;
            Ok(vec![
                ("BLOB_ENDPOINT", blob.to_owned()),
                ("QUEUE_ENDPOINT", queue.to_owned()),
                ("STORAGE_AZURE_KEY", key),
            ])
        }
        Fixture::Vault => vault::create(az, names, &mut made.objects, &mut made.vault),
        Fixture::Directory => directory::prepare(az, names, &mut made.objects),
        Fixture::MachineAndApp => {
            let mut settings = machine::create(az, names, &mut made.objects, &mut made.vault)?;
            settings.extend(app::create(az, names, &mut made.objects)?);
            Ok(settings)
        }
        Fixture::ServiceBus => {
            let role = "Azure Service Bus Data Owner";
            group_application::create(az, names, &mut made.objects, role)
        }
        Fixture::EventHubs => {
            let role = "Azure Event Hubs Data Owner";
            group_application::create(az, names, &mut made.objects, role)
        }
    }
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

/// Deletes the group, if the run asked for one, and waits until it is gone. When creating it failed,
/// Azure may still have created it, so this deletes only a group with this run's tag, and leaves any
/// other alone.
fn remove(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: Option<bool>,
) -> Result<(), String> {
    let Some(made) = made else { return Ok(()) };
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
    results(&mut test_command(
        &folder.join("built"),
        image,
        program,
        settings,
    ))
}

/// Runs `command`, and reads the results it writes to standard output. The exchanges in them can
/// hold a key until [`Results::comparable`] checks them, so they stay in memory, and an error
/// doesn't quote them.
fn results(command: &mut Command) -> Result<Results, Box<dyn Error>> {
    let program = command.get_program().display().to_string();
    let output = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .and_then(Child::wait_with_output)
        .map_err(|error| format!("could not run {program}: {error}"))?;
    if !output.status.success() {
        return Err(format!("The test program failed with {}.", output.status).into());
    }
    serde_json::from_slice(&output.stdout).map_err(|error| {
        format!(
            "The test program's results can't be read, from line {} column {}.",
            error.line(),
            error.column()
        )
        .into()
    })
}

/// The settings go through the environment, because other users of the machine can read arguments.
/// `--init` lets the container exit when the program crashes, because a .NET program that is the
/// container's first process hangs instead. The program writes its results to the container's
/// standard output through [`START`], and the engine keeps no log of them, so no file holds an
/// exchange that isn't checked yet.
fn test_command(built: &Path, image: &str, program: Program, settings: &[Setting]) -> Command {
    let (start, name) = program.command();
    let mut file = OsString::from("/acceptance/");
    file.push(name);
    let mut command = Command::new(ENGINE);
    command
        .envs(settings.iter().map(|(name, value)| (name, value)))
        .args(["run", "--rm", "--init", "--timeout", TIME_LIMIT])
        .args(["--log-driver", "none"])
        .args(settings.iter().flat_map(|(name, _)| ["--env", *name]))
        .arg("--volume")
        .arg(mount(built, "/acceptance:ro"))
        .args(["--", image])
        .args(["sh", "-c", START, "sh", start])
        .arg(file);
    command
}

#[cfg(all(test, unix, feature = "engine"))]
mod engine_tests;
#[cfg(test)]
mod tests;
