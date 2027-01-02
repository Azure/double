use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use factory_exchanges::{RECORDING, RULES, Recording, Rules};
use yaml_rust2::YamlLoader;

use crate::scratch::Scratch;

use super::azure::{Client, Fixture, Program, staged};
use super::dotnet::dotnet_run;
use super::{
    DOTNET_SDK, GRAPH_UNRECORDED, IDENTITY_UNRECORDED, ROOT, SUITES, Suite, TOOLS, Target,
    copy_tree, exit_status, has_addresses, parse, pin, pinned_image, prepare, suite_directory,
    tools_tag,
};
use crate::workspace_root;

fn found(directory: &Path, names: &mut BTreeSet<String>) {
    for entry in fs::read_dir(directory).expect("a readable directory") {
        let entry = entry.expect("a directory entry");
        if entry.file_type().expect("a file type").is_dir() {
            found(&entry.path(), names);
        } else if entry.file_name() == "suite.toml" {
            let name = directory
                .strip_prefix(workspace_root().join(ROOT))
                .expect("under the suites' directory");
            names.insert(name.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn listed() -> BTreeSet<String> {
    SUITES.iter().map(|suite| suite.name.to_owned()).collect()
}

fn suite_file(name: &str) -> String {
    fs::read_to_string(workspace_root().join(ROOT).join(name).join("suite.toml"))
        .expect("a suite file")
}

#[test]
fn every_suite_file_has_a_suite_here() {
    let mut names = BTreeSet::new();
    found(&workspace_root().join(ROOT), &mut names);
    assert_eq!(names, listed());
}

/// The suites CI doesn't run yet, each with what it waits for. The change that adds that removes
/// the entry here and adds the suite's CI job.
const NOT_IN_CI: &[(&str, &str)] = &[(
    "managed-identity",
    "the token endpoints of https://github.com/Azure/double/pull/633",
)];

#[test]
fn continuous_integration_runs_every_suite_that_is_not_waiting() {
    let text = fs::read_to_string(workspace_root().join(".github/workflows/ci-acceptance.yml"))
        .expect("the acceptance workflow");
    let workflow = YamlLoader::load_from_str(&text).expect("valid YAML");
    let run: BTreeSet<String> =
        workflow[0]["jobs"]["acceptance-suites"]["strategy"]["matrix"]["entry"]
            .as_vec()
            .expect("the job's matrix")
            .iter()
            .map(|entry| entry["suite"].as_str().expect("a suite name").to_owned())
            .collect();
    let mut expected = listed();
    for (suite, waits_for) in NOT_IN_CI {
        assert!(
            expected.remove(*suite),
            "{suite} is no suite; it waited for {waits_for}"
        );
    }
    assert_eq!(run, expected);
}

/// One job builds the tools image and the suite jobs load it, so they don't all download its
/// packages at once.
#[test]
fn continuous_integration_builds_the_tools_image_once_for_every_suite() {
    let text = fs::read_to_string(workspace_root().join(".github/workflows/ci-acceptance.yml"))
        .expect("the acceptance workflow");
    let workflow = YamlLoader::load_from_str(&text).expect("valid YAML");
    let jobs = &workflow[0]["jobs"];
    let scripts = |job: &str| -> String {
        jobs[job]["steps"]
            .as_vec()
            .expect("the job's steps")
            .iter()
            .filter_map(|step| step["run"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let artifact = |job: &str, action: &str| {
        jobs[job]["steps"]
            .as_vec()
            .expect("the job's steps")
            .iter()
            .find(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|uses| uses.starts_with(action))
            })
            .and_then(|step| step["with"]["name"].as_str())
            .map(str::to_owned)
    };
    assert_eq!(
        jobs["acceptance-suites"]["needs"].as_str(),
        Some("acceptance-tools")
    );
    let uploaded = artifact("acceptance-tools", "actions/upload-artifact@");
    assert!(uploaded.is_some());
    assert_eq!(
        artifact("acceptance-suites", "actions/download-artifact@"),
        uploaded
    );
    let image = format!("{TOOLS}:ci");
    assert!(scripts("acceptance-tools").contains(&format!("--tag {image} ")));
    let suites = scripts("acceptance-suites");
    assert!(
        suites.contains(&format!("--tools-image {image}")),
        "{suites}"
    );
    assert!(!suites.contains("podman build"), "{suites}");
}

/// The suites that run against Azure and aren't compared with Azure's exchanges. A maintainer
/// decides whether a suite can be here. Each gives its reason in `not_compared`.
const NOT_COMPARED: &[&str] = &[
    "event-hubs",
    "graph",
    "graph/python",
    "managed-identity",
    "service-bus",
];

/// Each suite that runs against Azure and isn't compared with Azure's exchanges, with its reason.
fn exceptions(suites: &[Suite]) -> Vec<(&'static str, &'static str)> {
    suites
        .iter()
        .filter_map(|suite| Some((suite.name, suite.azure.as_ref()?.not_compared?)))
        .collect()
}

/// Only the listed suites leave the comparison out, each with a reason. None of them has rules, a
/// recording, or a client that sets `exchanges`, so a suite that gets them leaves the list.
#[test]
fn only_the_listed_suites_are_not_compared() {
    let mut found = Vec::new();
    for (suite, reason) in exceptions(SUITES) {
        found.push(suite);
        assert!(reason.ends_with('.'), "{suite} needs a reason");
        let folder = workspace_root().join(ROOT).join(suite);
        for file in [RULES, RECORDING] {
            assert!(!folder.join(file).exists(), "{suite} has {file}");
        }
        let table: toml::Table = toml::from_str(&suite_file(suite)).expect("valid TOML");
        for client in table["client"].as_array().expect("clients") {
            assert!(client.get("exchanges").is_none(), "{suite}");
        }
    }
    found.sort_unstable();
    assert_eq!(found, NOT_COMPARED);
}

/// The suites that the acceptance check must compare with Azure's exchanges: each that runs against
/// Azure and gives no reason in `not_compared`.
fn compared(suites: &[Suite]) -> Vec<&'static str> {
    suites
        .iter()
        .filter(|suite| {
            suite
                .azure
                .as_ref()
                .is_some_and(|azure| azure.not_compared.is_none())
        })
        .map(|suite| suite.name)
        .collect()
}

/// Every other suite that runs against Azure has rules and a recording with exchanges of every
/// case in it, and each of its clients sets `exchanges`, so the acceptance check compares every
/// client with Azure.
#[test]
fn a_suite_that_runs_against_azure_compares_every_client_with_azures_exchanges() {
    for suite in compared(SUITES) {
        let read = |file: &str| {
            fs::read_to_string(workspace_root().join(ROOT).join(suite).join(file))
                .unwrap_or_else(|error| panic!("{suite} needs {file}: {error}"))
        };
        Rules::parse(&read(RULES)).expect("rules");
        let recording = Recording::parse(&read(RECORDING)).expect("a recording");
        assert_eq!(recording.suite, suite);
        assert!(
            !recording.cases.is_empty() && recording.cases.values().all(|case| !case.is_empty()),
            "{suite} has a recording without an exchange, or a case without one"
        );
        let table: toml::Table = toml::from_str(&suite_file(suite)).expect("valid TOML");
        for client in table["client"].as_array().expect("clients") {
            assert_eq!(
                client.get("exchanges").and_then(toml::Value::as_bool),
                Some(true),
                "the client {} of {suite} sets no `exchanges = true`",
                client["name"]
            );
        }
    }
}

/// Runs against Azure are opt-in, so a new suite without one needs no recording, reason, or entry
/// in a list here. The same suite is compared once it runs against Azure.
#[test]
fn a_new_suite_needs_nothing_about_azure() {
    let new = |azure| Suite {
        name: "new",
        product: "new/Product.Containerfile",
        clients: &[],
        input: None,
        azure,
    };
    let without = [new(None)];
    assert_eq!(compared(&without), [""; 0]);
    assert_eq!(exceptions(&without), [("", ""); 0]);
    let with = [new(Some(Client {
        programs: &[Program::Node("run.mjs")],
        fixture: Fixture::BlobAccount,
        skips: None,
        not_compared: None,
    }))];
    assert_eq!(compared(&with), ["new"]);
    assert_eq!(exceptions(&with), [("", ""); 0]);
}

/// An image ID names a build on one machine, so a suite file that holds one runs nowhere else.
#[test]
fn suite_files_name_the_images_this_task_builds() {
    for suite in SUITES {
        let table: toml::Table = toml::from_str(&suite_file(suite.name)).expect("valid TOML");
        assert_eq!(table["tools"].as_str(), Some(TOOLS), "{}", suite.name);
        let named: BTreeSet<&str> = table["client"]
            .as_array()
            .expect("clients")
            .iter()
            .map(|client| client["image"].as_str().expect("an image"))
            .collect();
        let built: BTreeSet<&str> = suite.clients.iter().map(|client| client.image).collect();
        assert_eq!(named, built, "{}", suite.name);
    }
}

#[test]
fn containerfiles_exist() {
    for suite in SUITES {
        let root = workspace_root().join(ROOT);
        assert!(root.join(suite.product).is_file(), "{}", suite.product);
        for client in suite.clients {
            let path = root.join(suite.name).join(client.containerfile);
            assert!(path.is_file(), "{}", path.display());
        }
    }
}

/// A program on a virtual machine or in an App Service app writes its results to a file there and
/// prints them, and an error can quote them, so no such suite may record exchanges.
#[test]
fn no_suite_on_a_virtual_machine_records_exchanges() {
    let mut machines = 0;
    for suite in SUITES {
        let on_a_machine = |client: &Client| client.fixture == Fixture::MachineAndApp;
        if suite.azure.as_ref().is_some_and(on_a_machine) {
            machines += 1;
            let rules = workspace_root().join(ROOT).join(suite.name).join(RULES);
            assert!(!rules.exists(), "{}", suite.name);
        }
    }
    assert_ne!(machines, 0);
}

/// A recording in the repository is public, so each follows its rules, and the rules allow nothing
/// that the recording doesn't hold.
#[test]
fn recordings_hold_only_what_their_rules_allow() {
    let mut recordings = 0;
    for suite in SUITES {
        let folder = workspace_root().join(ROOT).join(suite.name);
        let Ok(text) = fs::read_to_string(folder.join(RECORDING)) else {
            continue;
        };
        recordings += 1;
        let rules = fs::read_to_string(folder.join(RULES)).expect("the suite's rules");
        let recording = Recording::parse(&text).expect("a recording");
        let checked = recording.check(&Rules::parse(&rules).expect("rules"), &[]);
        assert_eq!(checked, Ok(()), "{}", suite.name);

        let rules: serde_json::Value = serde_json::from_str(&rules).expect("JSON");
        for header in rules["headers"].as_array().expect("the listed headers") {
            // The recording has the header's name in the same JSON form.
            assert!(text.contains(&format!("{header}: ")), "{header}");
        }
        for (value, _) in rules["fixed"].as_object().into_iter().flatten() {
            assert!(text.contains(value), "{value}");
        }
    }
    assert_ne!(recordings, 0);
}

/// The check gets the images the run built, so a name that another build takes can't change them.
#[test]
fn the_check_gets_no_image_by_a_name_another_build_can_take() {
    for suite in SUITES {
        let mut images = vec![(TOOLS, "built-tools")];
        images.extend(
            suite
                .clients
                .iter()
                .map(|client| (client.image, "built-client")),
        );
        let pinned = pin(&suite_file(suite.name), &images).expect("every name");
        let table: toml::Table = toml::from_str(&pinned).expect("valid TOML");
        assert_eq!(table["tools"].as_str(), Some("built-tools"));
        for client in table["client"].as_array().expect("clients") {
            assert_eq!(client["image"].as_str(), Some("built-client"));
        }
    }
    pin("tools = \"other\"", &[(TOOLS, "built-tools")]).expect_err("no such name");
}

#[test]
fn only_a_suite_with_addresses_needs_an_approved_tools_image() {
    assert!(has_addresses(&suite_file("managed-identity")).expect("valid TOML"));
    assert!(!has_addresses(&suite_file("graph")).expect("valid TOML"));
}

/// The check runs the tools image with `NET_ADMIN` only when the reference in the suite file is
/// the approved one, so both must be the digest of the image this run built.
#[test]
fn a_suite_with_addresses_runs_the_tools_image_it_approves() {
    for suite in SUITES {
        let images: Vec<_> = suite
            .clients
            .iter()
            .map(|client| (client.image, "built-client".to_owned()))
            .collect();
        let text = suite_file(suite.name);
        let prepared = prepare(&text, "built-tools", &images, |image| {
            assert_eq!(image, "built-tools");
            Ok("sha256:digest".to_owned())
        })
        .expect("a suite file that names every image");
        let table: toml::Table = toml::from_str(&prepared.suite).expect("valid TOML");
        let tools = table["tools"].as_str();
        if has_addresses(&text).expect("valid TOML") {
            assert_eq!(prepared.approval, Some(format!("{TOOLS}@sha256:digest")));
            assert_eq!(tools, prepared.approval.as_deref());
        } else {
            assert_eq!(prepared.approval, None);
            assert_eq!(tools, Some("built-tools"));
        }
    }
}

#[test]
fn no_suite_writes_inside_another_suite_directory() {
    let directories: Vec<_> = SUITES
        .iter()
        .map(|suite| suite_directory(Path::new("root"), suite))
        .collect();
    for (index, directory) in directories.iter().enumerate() {
        for (other, outer) in directories.iter().enumerate() {
            assert!(
                index == other || !directory.starts_with(outer),
                "{directories:?}"
            );
        }
    }
}

#[test]
fn each_checkout_tags_its_own_tools_image() {
    let tag = tools_tag(Path::new("one"));
    assert!(tag.starts_with(&format!("{TOOLS}:")), "{tag}");
    assert_ne!(tag, tools_tag(Path::new("two")));
}

const IDENTITY: Client = Client {
    programs: &[
        Program::Dotnet {
            folder: "dotnet",
            assembly: "ManagedIdentityAcceptance.dll",
        },
        Program::Python {
            folder: "python",
            script: "run_azure.py",
        },
    ],
    fixture: Fixture::MachineAndApp,
    skips: None,
    not_compared: Some(IDENTITY_UNRECORDED),
};

#[test]
fn arguments() {
    const QUEUE: Client = Client {
        programs: &[Program::Dotnet {
            folder: ".",
            assembly: "QueueAcceptance.dll",
        }],
        fixture: Fixture::QueueAccount,
        skips: None,
        not_compared: None,
    };
    const BLOB: Client = Client {
        programs: &[Program::Dotnet {
            folder: ".",
            assembly: "BlobAcceptance.dll",
        }],
        fixture: Fixture::BlobAccount,
        skips: None,
        not_compared: None,
    };
    const JAVASCRIPT: Client = Client {
        programs: &[Program::Node("run.mjs")],
        fixture: Fixture::BlobAndQueue,
        skips: None,
        not_compared: None,
    };
    const DIRECTORY: Client = Client {
        programs: &[Program::Dotnet {
            folder: ".",
            assembly: "Graph.Acceptance.dll",
        }],
        fixture: Fixture::Directory,
        skips: None,
        not_compared: Some(GRAPH_UNRECORDED),
    };
    const VAULT: Client = Client {
        programs: &[
            Program::Dotnet {
                folder: "dotnet",
                assembly: "KeyVaultAcceptance.dll",
            },
            Program::Python {
                folder: ".",
                script: "run_azure.py",
            },
        ],
        fixture: Fixture::Vault,
        skips: None,
        not_compared: None,
    };
    const PYTHON: Client = Client {
        programs: &[Program::Python {
            folder: ".",
            script: "run_azure.py",
        }],
        fixture: Fixture::Directory,
        skips: None,
        not_compared: Some(GRAPH_UNRECORDED),
    };
    let parse = |args: &[&str]| parse(args.iter().map(OsString::from));
    let options = parse(&["graph/python", "--executable", "bin"]).expect("valid");
    assert_eq!(options.suite.name, "graph/python");
    assert_eq!(options.target, Target::Executable("bin".into()));
    assert_eq!(options.tools_image, None);
    assert_eq!(parse(&["storage"]).expect("valid").target, Target::Build);
    let options = parse(&["storage", "--tools-image", "tools"]).expect("valid");
    assert_eq!(options.target, Target::Build);
    assert_eq!(options.tools_image.as_deref(), Some("tools"));
    for args in [
        ["--tools-image", "tools", "--executable", "bin"],
        ["--executable", "bin", "--tools-image", "tools"],
    ] {
        let options = parse(&[&["storage"], &args[..]].concat()).expect("valid");
        assert_eq!(options.target, Target::Executable("bin".into()));
        assert_eq!(options.tools_image.as_deref(), Some("tools"));
    }
    for (suite, client) in [
        ("graph", &DIRECTORY),
        ("graph/python", &PYTHON),
        ("key-vault", &VAULT),
        ("managed-identity", &IDENTITY),
        ("storage", &QUEUE),
        ("storage/blob", &BLOB),
        ("storage/javascript", &JAVASCRIPT),
    ] {
        assert_eq!(
            parse(&[suite, "--azure", "Test", "--test-tenant", "tenant"])
                .expect("valid")
                .target,
            Target::Azure {
                subscription: "Test".to_owned(),
                test_tenant: "tenant".to_owned(),
                client,
            }
        );
    }
}

#[test]
fn invalid_arguments() {
    let parse = |args: &[&str]| parse(args.iter().map(OsString::from));
    for invalid in [
        &[][..],
        &["unknown"],
        &["graph", "--executable"],
        &["graph", "--other", "value"],
        &["graph", "--executable", "a", "--executable", "b"],
        &["storage", "--tools-image"],
        &["storage", "--tools-image", ""],
        &["storage", "--tools-image", "--executable", "a"],
        &["storage", "--tools-image", "a", "--tools-image", "b"],
        &[
            "storage",
            "--azure",
            "Test",
            "--test-tenant",
            "tenant",
            "--tools-image",
            "a",
        ],
        &[
            "storage",
            "--tools-image",
            "a",
            "--azure",
            "Test",
            "--test-tenant",
            "tenant",
        ],
        &["storage", "--azure"],
        &["storage", "--azure", "", "--test-tenant", "tenant"],
        &[
            "storage",
            "--azure",
            "--executable",
            "--test-tenant",
            "tenant",
        ],
        &["storage", "--azure", "Test", "--executable", "a"],
        &["storage", "--azure", "Test", "--test-tenant"],
        &["storage", "--azure", "Test", "--test-tenant", ""],
        &[
            "storage",
            "--azure",
            "Test",
            "--test-tenant",
            "tenant",
            "extra",
        ],
    ] {
        let error = parse(invalid).err().expect("refused");
        assert!(
            error.contains("Suites: arm, graph, graph/python"),
            "{error}"
        );
    }
}

#[test]
fn every_suite_that_runs_against_azure_requires_a_test_tenant() {
    for suite in SUITES.iter().filter(|suite| suite.azure.is_some()) {
        let args = [suite.name, "--azure", "Test"].map(OsString::from);
        let error = parse(args).err().expect("refused");
        assert!(error.contains("--test-tenant <tenant-id>"), "{error}");
    }
}

/// The projects in `directory` and its folders, without what a local build leaves there.
fn projects(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("a readable directory") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            projects(&path, found);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "csproj")
        {
            found.push(path);
        }
    }
}

#[test]
fn a_program_for_azure_is_built_with_every_file_its_project_includes() {
    let mut shared = 0;
    for suite in SUITES.iter().filter(|suite| suite.azure.is_some()) {
        let work = Scratch::new("xtask", "staged-suite");
        let staged = staged(workspace_root(), suite, &work.path("work")).expect("a staged suite");
        let source = staged.source();
        assert!(source.join("suite.toml").is_file(), "{}", suite.name);
        let mut found = Vec::new();
        projects(&source, &mut found);
        for project in found {
            let text = fs::read_to_string(&project).expect("a project");
            for include in text.split("Include=\"../").skip(1) {
                let name = include.split('"').next().expect("a path");
                let folder = project.parent().and_then(Path::parent).expect("a folder");
                assert!(folder.join(name).is_file(), "{} needs {name}", suite.name);
                assert!(
                    folder.starts_with(&staged.tree),
                    "{} needs {name}",
                    suite.name
                );
                shared += 1;
            }
        }
    }
    assert!(shared > 0, "a project shares a file with another");
}

/// The script runs in a Linux container, so its paths have `/` also when the host is Windows.
#[test]
fn a_program_for_azure_is_built_in_its_projects_folder() {
    let scratch = Scratch::new("xtask", "suite-project");
    for (name, folder) in [
        ("storage", "."),
        ("storage/blob", "blob/."),
        ("key-vault", "dotnet"),
    ] {
        let suite = SUITES.iter().find(|suite| suite.name == name).expect(name);
        let client = suite.azure.as_ref().expect(name);
        let project = client.programs.iter().find_map(|program| match program {
            Program::Dotnet { folder, .. } => Some(*folder),
            _ => None,
        });
        let work = scratch.path(name);
        let staged = staged(workspace_root(), suite, &work).expect("a copy");
        assert_eq!(staged.project(project.expect(name)), folder);
    }
    scratch.remove().expect("the scratch folder is removed");
}

#[test]
fn the_harness_builds_in_the_sdk_image_of_its_containerfile() {
    for suite in ["graph", "key-vault"] {
        let path = workspace_root()
            .join(ROOT)
            .join(suite)
            .join("Client.Containerfile");
        let text = fs::read_to_string(path).expect("the Containerfile");
        let image = pinned_image(&text, DOTNET_SDK).expect("an SDK image");
        assert!(image.contains("@sha256:"), "{image}");
    }
    assert_eq!(pinned_image("FROM scratch", DOTNET_SDK), None);
}

/// The SDK image comes from a Containerfile the service owns, so a token the engine would read
/// as an option, or that isn't a full pinned reference, never becomes a command. A pinned one
/// follows `--`, after which the engine reads no option.
#[test]
fn an_sdk_image_that_is_not_a_pinned_reference_never_reaches_the_engine() {
    const DIGEST: &str = "@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd";
    let pinned = format!("mcr.microsoft.com/dotnet/sdk:10.0.405{DIGEST}");
    let run = |sdk: &str| dotnet_run("podman", sdk, Path::new("tree"), ".", None, None, "true");
    for sdk in [
        "--privileged".to_owned(),
        "-v/:/host".to_owned(),
        format!("-v/:/host/dotnet/sdk:10.0.405{DIGEST}"),
        format!("--privileged/dotnet/sdk:10.0.405{DIGEST}"),
        format!("mcr.microsoft.com/dotnet/sdk:10.0.405 {DIGEST}"),
        format!("mcr.microsoft.com/dotnet/sdk:10.0.405\t{DIGEST}"),
        format!("dotnet/sdk:10.0.405{DIGEST}"),
        format!("mcr.microsoft.com/dotnet/SDK:10.0.405{DIGEST}"),
        format!("mcr.microsoft.com//sdk:10.0.405{DIGEST}"),
        format!("mcr.microsoft.com/dotnet..x/sdk:10.0.405{DIGEST}"),
        format!("mcr.microsoft.com/dotnet/sdk:-10{DIGEST}"),
        format!("mcr.microsoft.com/dotnet/sdk{DIGEST}"),
        format!("mcr.microsoft.com/dotnet/sdk:{DIGEST}"),
        "mcr.microsoft.com/dotnet/sdk:10.0.405".to_owned(),
        format!("{pinned}0"),
        format!(
            "mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:{}",
            DIGEST["@sha256:".len()..].to_uppercase()
        ),
    ] {
        assert!(run(&sdk).is_err(), "{sdk}");
    }
    for sdk in [pinned, format!("localhost:5000/dotnet/sdk:10.0{DIGEST}")] {
        let command = run(&sdk).unwrap_or_else(|error| panic!("{sdk}: {error}"));
        let args: Vec<_> = command.get_args().collect();
        let at = args
            .iter()
            .position(|arg| *arg == "--")
            .expect("an end of options");
        assert_eq!(args[at + 1], sdk.as_str());
        assert!(!args[..at].contains(&std::ffi::OsStr::new(&sdk)), "{sdk}");
    }
}

#[test]
fn a_program_for_azure_runs_in_an_image_its_containerfile_pins() {
    let mut programs = 0;
    for suite in SUITES {
        let Some(client) = &suite.azure else { continue };
        let path = workspace_root()
            .join(ROOT)
            .join(suite.name)
            .join("Client.Containerfile");
        let text = fs::read_to_string(path).expect("the Containerfile");
        for program in client.programs {
            let image = pinned_image(&text, program.repository()).expect(suite.name);
            assert!(image.contains("@sha256:"), "{}: {image}", suite.name);
            programs += 1;
        }
    }
    assert!(programs > 0, "no suite runs against Azure");
}

#[test]
fn only_an_accepting_check_succeeds() {
    assert_eq!(exit_status(Some(0)), 0);
    assert_eq!(exit_status(Some(1)), 1);
    assert_eq!(exit_status(Some(2)), 2);
    assert_eq!(exit_status(Some(-1)), 1);
    assert_eq!(exit_status(None), 1);
}

#[test]
fn the_copy_leaves_out_local_build_output() {
    let scratch = Scratch::new("xtask", "suite-copy");
    let source = scratch.path("source");
    for directory in ["dotnet/bin", "dotnet/obj", "python/__pycache__"] {
        fs::create_dir_all(source.join(directory)).expect("a directory");
        fs::write(source.join(directory).join("built"), "").expect("a file");
    }
    fs::write(source.join("dotnet/Program.cs"), "").expect("a file");
    let target = scratch.path("target");
    copy_tree(&source, &target).expect("copied");
    assert!(target.join("dotnet/Program.cs").is_file());
    for built in ["dotnet/bin", "dotnet/obj", "python/__pycache__"] {
        assert!(!target.join(built).exists(), "{built}");
    }
    scratch.remove().expect("the scratch folder is removed");
}
