use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode};

use factory_exchanges::{RECORDING, Recording};
use serde_json::{Value, json};

use super::super::{ROOT, Suite};
#[cfg(unix)]
use super::results;
use super::{
    Account, Case, Client, Conclusion, Fixture, Names, Program, REGION, Results, Rules, Run, START,
    announce_and_create, cli_command, in_test_tenant, private, problems, recording, required,
    secrets, silent, test_command, with_fixture, with_token,
};
use crate::scratch::Scratch;

const GROUP: &str = "azure-double-acceptance-00000000000000ab";

/// Runs `with_fixture` for a queue account with an Azure CLI that `answer` stands in for, and returns
/// the result and each command that ran, without its options.
fn run(
    answer: impl Fn(&str) -> Result<&'static str, &'static str>,
    test: Result<&'static str, &'static str>,
) -> (Result<String, String>, Vec<String>) {
    let mut commands = Vec::new();
    let mut az = |args: &[&str]| {
        assert_eq!(args[args.len() - 2..], ["--subscription", "Test"]);
        let command: Vec<_> = args
            .iter()
            .take_while(|arg| !arg.starts_with("--"))
            .copied()
            .collect();
        let command = command.join(" ");
        if command.starts_with("group") {
            assert_eq!(args[2..4], ["--name", GROUP]);
        }
        if command == "group create" {
            let tag = "acceptance-run=00000000000000cd";
            assert!(args.windows(2).any(|pair| pair == ["--tags", tag]));
        }
        let answer = answer(&command);
        commands.push(command);
        answer.map(str::to_owned).map_err(str::to_owned)
    };
    let fixture = Fixture::QueueAccount;
    let result = with_fixture(
        &mut az,
        &Names::new(0xab, 0xcd, 0xef),
        "Test",
        fixture,
        |settings| {
            assert_eq!(
                settings,
                [
                    ("QUEUE_ENDPOINT", "https://account.example/".to_owned()),
                    ("QUEUE_AZURE_KEY", "key".to_owned()),
                ]
            );
            test.map(str::to_owned).map_err(Into::into)
        },
    )
    .map_err(|error| error.to_string());
    (result, commands)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a stand-in for the Azure CLI returns a result"
)]
fn working(command: &str) -> Result<&'static str, &'static str> {
    Ok(match command {
        "provider show" => "Registered",
        "group exists" => "false",
        "storage account create" => "https://account.example/",
        "storage account keys list" => "key",
        _ => "",
    })
}

/// Other users of the machine can read a command's arguments.
#[test]
fn a_request_gets_the_subscriptions_token_for_its_service_on_standard_input() {
    for (url, resource) in [
        (
            "https://graph.microsoft.com/v1.0/users",
            "--resource-type ms-graph",
        ),
        (
            "https://double.scm.azurewebsites.net/api/vfs/site/a",
            "--resource https://management.azure.com/",
        ),
    ] {
        let mut calls = Vec::new();
        let args = ["rest", "--url", url, "--subscription", "Test"];
        let answer = with_token(&args, |args, input| {
            calls.push((args.join(" "), input.to_owned()));
            let token = args.contains(&"get-access-token");
            Ok(if token {
                "Authorization=Bearer the-token"
            } else {
                "done"
            }
            .to_owned())
        });
        assert_eq!(answer.as_deref(), Ok("done"));
        let [(token, nothing), (request, header)] = calls.as_slice() else {
            panic!("two commands, not {calls:?}");
        };
        let start = format!("account get-access-token {resource} ");
        assert!(token.starts_with(&start), "{token}");
        assert!(token.ends_with("--subscription Test"), "{token}");
        assert_eq!(nothing, "");
        assert_eq!(request, &format!("{} --headers @-", args.join(" ")));
        assert_eq!(header, "Authorization=Bearer the-token");
    }
}

/// The Azure CLI uses only the last of two `--headers` options.
#[test]
fn a_requests_own_header_stays_next_to_its_token() {
    let mut last = String::new();
    let args = [
        "rest",
        "--url",
        "https://double.scm.azurewebsites.net/api/vfs/site/a",
        "--headers",
        "If-Match=*",
        "--subscription",
        "Test",
    ];
    let answer = with_token(&args, |args, _| {
        last = args.join(" ");
        Ok(String::new())
    });
    assert_eq!(answer, Ok(String::new()));
    assert!(last.contains(" --headers @- If-Match=* "), "{last}");
    assert_eq!(last.matches("--headers").count(), 1, "{last}");
}

#[test]
fn another_service_gets_no_token() {
    let args = [
        "rest",
        "--url",
        "https://example/",
        "--subscription",
        "Test",
    ];
    let answer = with_token(&args, |args, _| panic!("no command, not {args:?}"));
    assert_eq!(
        answer.expect_err("refused"),
        "az rest has no token for https://example/"
    );
}

#[test]
fn another_command_gets_no_token() {
    let mut calls = Vec::new();
    let answer = with_token(&["group", "exists"], |args, input| {
        calls.push((args.join(" "), input.to_owned()));
        Ok(String::new())
    });
    assert_eq!(answer, Ok(String::new()));
    assert_eq!(calls, [("group exists".to_owned(), String::new())]);
}

const EVERY_COMMAND: [&str; 6] = [
    "provider show",
    "group exists",
    "group create",
    "storage account create",
    "storage account keys list",
    "group delete",
];

#[test]
fn a_run_deletes_the_group_it_created() {
    let (result, commands) = run(working, Ok("results"));
    assert_eq!(result, Ok("results".to_owned()));
    assert_eq!(commands, EVERY_COMMAND);
}

/// The program must not get the Azure CLI's sign-in, which reaches everything its user can reach.
#[test]
fn a_test_program_gets_only_the_addresses_and_key_of_its_account() {
    let blob = "https://blob.example/";
    let queue = "https://queue.example/";
    for (fixture, expected) in [
        (
            Fixture::QueueAccount,
            vec![("QUEUE_ENDPOINT", queue), ("QUEUE_AZURE_KEY", "key")],
        ),
        (
            Fixture::BlobAccount,
            vec![("BLOB_ENDPOINT", blob), ("BLOB_AZURE_KEY", "key")],
        ),
        (
            Fixture::BlobAndQueue,
            vec![
                ("BLOB_ENDPOINT", blob),
                ("QUEUE_ENDPOINT", queue),
                ("STORAGE_AZURE_KEY", "key"),
            ],
        ),
    ] {
        let mut commands = Vec::new();
        let mut az = |args: &[&str]| {
            let command: Vec<_> = args
                .iter()
                .take_while(|arg| !arg.starts_with("--"))
                .copied()
                .collect();
            let command = command.join(" ");
            let answer = if command == "storage account create" {
                let query = args.iter().skip_while(|arg| **arg != "--query").nth(1);
                match query.copied() {
                    Some("primaryEndpoints.blob") => Ok(blob.to_owned()),
                    Some("primaryEndpoints.queue") => Ok(queue.to_owned()),
                    Some("join(' ', [primaryEndpoints.blob, primaryEndpoints.queue])") => {
                        Ok(format!("{blob} {queue}"))
                    }
                    other => panic!("{other:?}"),
                }
            } else {
                working(&command).map(str::to_owned).map_err(str::to_owned)
            };
            commands.push(command);
            answer
        };
        let names = Names::new(0xab, 0xcd, 0xef);
        let settings = with_fixture(&mut az, &names, "Test", fixture, |settings| {
            Ok(settings.to_vec())
        })
        .expect("a run");
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(name, value)| (name, value.to_owned()))
            .collect();
        assert_eq!(settings, expected);
        assert_eq!(commands, EVERY_COMMAND);
    }
}

/// A failure's detail can quote an address with the subscription's ID, and people share the report.
#[test]
fn a_case_loses_the_run_s_private_values() {
    let settings = [
        (
            "ACCEPTANCE_AZURE_SUBSCRIPTION",
            "the-subscription".to_owned(),
        ),
        ("ACCEPTANCE_AZURE_REGION", REGION.to_owned()),
    ];
    let mut case = Case {
        id: "case".into(),
        outcome: "failed".into(),
        detail: format!("/subscriptions/the-subscription/resourceGroups/{GROUP} in {REGION}"),
        tests: Vec::new(),
        responses: vec!["PUT double00000000000000abbasic".into()],
        exchanges: Vec::new(),
    };
    case.hide(&Names::new(0xab, 0xcd, 0xef), &settings);
    assert_eq!(
        case.detail,
        "/subscriptions/<ACCEPTANCE_AZURE_SUBSCRIPTION>/resourceGroups/<group> in westus3"
    );
    assert_eq!(case.responses, ["PUT <name>basic"]);

    // The subscription in percent-encoding has no text to replace.
    case.detail = "The scope is the%2Dsubscription.".into();
    case.hide(&Names::new(0xab, 0xcd, 0xef), &settings);
    assert_eq!(
        case.detail,
        "The text is left out, because it holds <ACCEPTANCE_AZURE_SUBSCRIPTION> encoded."
    );
}

#[test]
fn each_program_starts_with_its_own_runtime() {
    for (program, start) in [
        (
            Program::Dotnet {
                folder: ".",
                assembly: "Test.dll",
            },
            ["dotnet", "/acceptance/Test.dll"],
        ),
        (Program::Node("run.mjs"), ["node", "/acceptance/run.mjs"]),
        (
            Program::Python {
                folder: ".",
                script: "run_azure.py",
            },
            ["/acceptance/venv/bin/python", "/acceptance/run_azure.py"],
        ),
    ] {
        let command = test_command(Path::new("in"), "image", program, &[]);
        let args: Vec<_> = command
            .get_args()
            .skip_while(|arg| *arg != "image")
            .collect();
        assert_eq!(args[1..5], ["sh", "-c", START, "sh"]);
        assert_eq!(args[5..], start);
    }
}

/// A client's image comes from a Containerfile the service owns, so a token the engine would read
/// as an option, or that isn't a full pinned reference, never becomes a command. A pinned one
/// follows `--` in each command that runs it, after which the engine reads no option.
#[test]
fn a_client_image_that_is_not_a_pinned_reference_never_reaches_the_engine() {
    const DIGEST: &str = "@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd";
    let programs = [
        Program::Dotnet {
            folder: ".",
            assembly: "Test.dll",
        },
        Program::Node("run.mjs"),
        Program::Python {
            folder: ".",
            script: "run_azure.py",
        },
    ];
    for program in programs {
        let repository = program.repository();
        for from in [
            format!("-v/:/host{repository}1{DIGEST}"),
            format!("--privileged{repository}1{DIGEST}"),
            format!("mcr.microsoft.com{repository}1"),
        ] {
            let containerfile = format!("FROM {from}\n");
            assert!(program.image(&containerfile).is_err(), "{from}");
        }
        let image = format!("mcr.microsoft.com{repository}1{DIGEST}");
        let pinned = program
            .image(&format!("FROM {image}\n"))
            .unwrap_or_else(|error| panic!("{image}: {error}"));
        assert_eq!(pinned, image);
        let commands = [
            program.install(Path::new("out"), &image),
            Some(test_command(Path::new("in"), &image, program, &[])),
        ];
        for command in commands.iter().flatten() {
            let args: Vec<_> = command.get_args().collect();
            let at = args.iter().position(|arg| *arg == image.as_str());
            assert_eq!(
                at.map(|at| args[at - 1]),
                Some(OsStr::new("--")),
                "{args:?}"
            );
        }
    }
}

#[test]
fn a_suites_programs_share_one_report() {
    let results = |started: &str, client: &str, id: &str| -> Results {
        serde_json::from_value(serde_json::json!({
            "started": started,
            "versions": { client: "1.0.0" },
            "cases": [{"id": id, "outcome": "passed", "detail": "", "tests": [], "responses": []}],
        }))
        .expect("results")
    };
    let joined = Results::join([
        results("first", "dotnet-client", "dotnet-case"),
        results("second", "python-client", "python-case"),
    ])
    .expect("two programs");
    assert_eq!(joined.started, "first");
    assert_eq!(
        joined.versions.keys().collect::<Vec<_>>(),
        ["dotnet-client", "python-client"]
    );
    let required = ["dotnet-case", "python-case"].map(str::to_owned);
    assert_eq!(
        problems(&required, None, &joined.cases),
        Vec::<String>::new()
    );
    assert!(Results::join([]).is_none());
}

#[test]
fn published_results_have_no_private_values() {
    let results: Results = serde_json::from_value(serde_json::json!({
        "started": "first",
        "versions": {},
        "cases": [{
            "id": "case",
            "outcome": "failed",
            "detail": format!("{GROUP} the-key"),
            "tests": [],
            "responses": ["GET the-key"],
        }],
    }))
    .expect("results");
    let settings = [("KEY", "the-key".to_owned())];
    let published =
        Results::publish([results], &Names::new(0xab, 0xcd, 0xef), &settings).expect("results");
    assert_eq!(published.cases[0].detail, "<group> <KEY>");
    assert_eq!(published.cases[0].responses, ["GET <KEY>"]);
}

#[test]
fn a_failed_test_program_still_deletes_the_group() {
    let (result, commands) = run(working, Err("the program failed"));
    assert_eq!(result, Err("the program failed".to_owned()));
    assert_eq!(commands, EVERY_COMMAND);
}

#[test]
fn a_failed_account_still_deletes_the_group() {
    let (result, commands) = run(
        |command| match command {
            "storage account create" => Err("no account"),
            _ => working(command),
        },
        Ok("results"),
    );
    assert_eq!(result, Err("no account".to_owned()));
    assert_eq!(
        commands,
        [
            "provider show",
            "group exists",
            "group create",
            "storage account create",
            "group delete"
        ]
    );
}

/// Runs `in_test_tenant` for the test tenant `AB`, with a subscription in `tenant`, and returns the
/// error and each command that ran.
fn refusal(fixture: Fixture, tenant: Result<&str, &str>) -> (String, Vec<String>) {
    let mut commands = Vec::new();
    let mut az = |args: &[&str]| {
        commands.push(args.join(" "));
        match args[0] {
            "account" => tenant.map(str::to_owned).map_err(str::to_owned),
            _ => Err("stopped".to_owned()),
        }
    };
    let account = Account {
        subscription: "Test",
        test_tenant: "AB",
    };
    let names = Names::new(0xab, 0xcd, 0xef);
    let error = in_test_tenant(&mut az, &names, &account, fixture, |_| Ok(()))
        .expect_err("refused")
        .to_string();
    (error, commands)
}

const SHOW: &str = "account show --query tenantId --output tsv --subscription Test";

#[test]
fn another_tenant_creates_nothing() {
    for fixture in [
        Fixture::ServiceBus,
        Fixture::QueueAccount,
        Fixture::BlobAndQueue,
        Fixture::BlobAccount,
        Fixture::Vault,
        Fixture::Directory,
        Fixture::EventHubs,
    ] {
        for tenant in ["cd", ""] {
            let (error, commands) = refusal(fixture, Ok(tenant));
            assert_eq!(
                error,
                "the subscription isn't in the tenant that --test-tenant names"
            );
            assert_eq!(commands, [SHOW]);
        }
    }
}

#[test]
fn the_test_tenant_goes_on_to_create_in_any_letter_case() {
    let (_, commands) = refusal(Fixture::QueueAccount, Ok("ab"));
    assert!(commands.len() > 1, "{commands:?}");
}

#[test]
fn an_unreadable_tenant_creates_nothing_and_hides_the_subscription() {
    let (error, commands) = refusal(Fixture::Vault, Err("no subscription Test"));
    assert_eq!(error, "no subscription <subscription>");
    assert_eq!(commands, [SHOW]);
}

/// What a run has written so far, which its Azure CLI can read while the run goes on.
struct Written<'a>(&'a RefCell<Vec<u8>>);

impl Write for Written<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Returns what a run has written when it asks Azure to create something for the first time.
fn written_before_creating(fixture: Fixture) -> String {
    let written = RefCell::new(Vec::new());
    let mut before = None;
    let mut az = |args: &[&str]| {
        let command = args.join(" ");
        if args.contains(&"create") || command.contains("--method post") {
            before.get_or_insert_with(|| written.borrow().clone());
            return Err("stopped".to_owned());
        }
        Ok(match args[0] {
            "provider" => "Registered",
            "account" => "subscription-id tenant-id",
            "group" if args[1] == "exists" => "false",
            "rest" if command.contains("/organization") => "tenant.example",
            "rest" if command.contains("/servicePrincipals(") => "graph-id role-id",
            _ => "",
        }
        .to_owned())
    };
    let names = Names::new(0xab, 0xcd, 0xef);
    announce_and_create(
        &mut Written(&written),
        &mut az,
        &names,
        "Test",
        fixture,
        |_| Ok(()),
    )
    .expect_err("nothing was created");
    String::from_utf8(before.expect("a creation")).expect("text")
}

/// Someone who stops the run needs these to tell what it created from what others did.
#[test]
fn every_run_says_its_names_and_tag_before_it_creates_anything() {
    const TAGGED: &str = "tagged acceptance-run=00000000000000cd";
    const CHECK: &str = "only after you check that each has exactly this tag";
    const GUIDE: &str =
        "follow \"Clean up after an interrupted run\" in docs/run-suites-against-azure.md";
    let group = ["Creating the resource group", GROUP, TAGGED].as_slice();
    let vault = ["double00000000000000ab", "purge the vault", CHECK, GUIDE].as_slice();
    let principal = [
        "both tagged acceptance-run=00000000000000cd",
        "service principal permanently",
    ]
    .as_slice();
    let application = [
        "the application azure-double-acceptance-00000000000000ab in",
        "Entra tenant, tagged acceptance-run=00000000000000cd",
        "service principal permanently",
        CHECK,
        GUIDE,
    ]
    .as_slice();
    let directory = [
        GROUP,
        TAGGED,
        "service principals permanently",
        CHECK,
        GUIDE,
    ]
    .as_slice();
    for (fixture, expected) in [
        (Fixture::QueueAccount, [group].as_slice()),
        (Fixture::BlobAndQueue, &[group]),
        (Fixture::BlobAccount, &[group]),
        (Fixture::Vault, &[group, vault, principal]),
        (Fixture::MachineAndApp, &[group, vault]),
        (Fixture::EventHubs, &[group, application]),
        (Fixture::ServiceBus, &[group, application]),
        (Fixture::Directory, &[directory]),
    ] {
        let written = written_before_creating(fixture);
        for text in expected.concat() {
            assert!(written.contains(text), "{text:?} is not in {written:?}");
        }
    }
}

#[test]
fn a_subscription_without_storage_creates_nothing() {
    let (result, commands) = run(|_| Ok("NotRegistered"), Ok("results"));
    assert!(
        result
            .expect_err("refused")
            .contains("az provider register")
    );
    assert_eq!(commands, ["provider show"]);
}

#[test]
fn a_group_that_already_exists_is_left_alone() {
    let (result, commands) = run(
        |command| match command {
            "group exists" => Ok("true"),
            _ => working(command),
        },
        Ok("results"),
    );
    assert!(result.expect_err("refused").contains("already exists"));
    assert_eq!(commands, ["provider show", "group exists"]);
}

#[test]
fn an_unreadable_answer_creates_nothing() {
    let (result, commands) = run(
        |command| match command {
            "group exists" => Ok(""),
            _ => working(command),
        },
        Ok("results"),
    );
    result.expect_err("refused");
    assert_eq!(commands, ["provider show", "group exists"]);
}

/// The stand-in says the group doesn't exist, so a creation that failed leaves nothing to delete.
#[test]
fn a_group_that_was_not_created_is_not_deleted() {
    let (result, commands) = run(
        |command| match command {
            "group create" => Err("no group"),
            _ => working(command),
        },
        Ok("results"),
    );
    assert_eq!(result, Err("no group".to_owned()));
    assert_eq!(
        commands,
        [
            "provider show",
            "group exists",
            "group create",
            "group exists"
        ]
    );
}

/// Runs a creation that fails, after which the group's existence and tag have these answers.
fn run_failed_creation(
    exists: Result<&'static str, &'static str>,
    tag: Result<&'static str, &'static str>,
) -> (String, Vec<String>) {
    let asked = std::cell::Cell::new(false);
    let (result, commands) = run(
        |command| match command {
            "group create" => Err("the connection closed"),
            "group exists" if asked.replace(true) => exists,
            "group show" => tag,
            _ => working(command),
        },
        Ok("results"),
    );
    (result.expect_err("no group"), commands)
}

/// A creation can fail on this side after Azure created the group.
#[test]
fn a_group_with_the_run_s_tag_is_deleted_after_a_failed_creation() {
    let (error, commands) = run_failed_creation(Ok("true"), Ok("00000000000000cd"));
    assert_eq!(error, "the connection closed");
    assert_eq!(
        commands[3..],
        ["group exists", "group show", "group delete"]
    );
}

#[test]
fn a_group_the_run_can_not_show_it_created_is_left_alone() {
    for (exists, tag) in [
        (Ok(""), Ok("00000000000000cd")),
        (Err("no answer"), Ok("00000000000000cd")),
        (Ok("true"), Ok("")),
        (Ok("true"), Ok("00000000000000ce")),
        (Ok("true"), Err("no answer")),
    ] {
        let (error, commands) = run_failed_creation(exists, tag);
        assert!(
            error.contains("the connection closed") && error.contains(GROUP),
            "{error}"
        );
        assert!(
            commands.iter().all(|command| command != "group delete"),
            "{exists:?} {tag:?}"
        );
    }
}

#[test]
fn a_failed_deletion_names_the_group_whatever_else_failed() {
    let failing = |command: &str| match command {
        "group delete" => Err("not deleted"),
        _ => working(command),
    };
    let (result, _) = run(failing, Ok("results"));
    let error = result.expect_err("still there");
    assert!(
        error.contains(GROUP) && error.contains("not deleted"),
        "{error}"
    );

    let (result, _) = run(failing, Err("the report can't be written"));
    let error = result.expect_err("failed");
    assert!(
        error.contains("the report can't be written") && error.contains(GROUP),
        "{error}"
    );
}

#[test]
fn errors_do_not_name_the_subscription() {
    let (result, _) = run(
        |_| Err("az group exists --subscription Test failed"),
        Ok("results"),
    );
    assert_eq!(
        result,
        Err("az group exists --subscription <subscription> failed".to_owned())
    );
}

#[test]
fn the_azure_cli_sends_no_telemetry_and_checks_for_no_update() {
    let command = cli_command(&["group", "list"]);
    assert_eq!(
        command.get_envs().collect::<Vec<_>>(),
        [
            (
                OsStr::new("AZURE_CORE_CHECK_VERSION"),
                Some(OsStr::new("false"))
            ),
            (
                OsStr::new("AZURE_CORE_COLLECT_TELEMETRY"),
                Some(OsStr::new("false"))
            ),
        ]
    );
}

#[test]
fn account_names_fit_azure_storage() {
    let account = Names::new(u64::MAX, 0, 0).account;
    assert!((3..=24).contains(&account.len()), "{account}");
    assert!(
        account
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()),
        "{account}"
    );
}

fn rules() -> Rules {
    Rules::parse(
        r#"{"description": "", "redact": ["authorization"], "connection": [], "patterns": []}"#,
    )
    .expect("rules")
}

fn case(id: &str, outcome: &str) -> Case {
    Case {
        id: id.to_owned(),
        outcome: outcome.to_owned(),
        detail: "A detail.".to_owned(),
        tests: Vec::new(),
        responses: Vec::new(),
        exchanges: Vec::new(),
    }
}

/// A recording holds the exchanges of the cases that passed, by ID, and no other case.
#[test]
fn a_recording_holds_the_exchanges_of_passed_cases() {
    let exchange = |status: u16| json!({"request": {}, "response": {"status": status}});
    let with = |id: &str, outcome: &str, exchanges: Vec<Value>| Case {
        exchanges,
        ..case(id, outcome)
    };
    let results = Results {
        started: "now".to_owned(),
        versions: BTreeMap::from([("Client".to_owned(), "1.2.3".to_owned())]),
        run: Run::default(),
        cases: vec![
            with("second", "passed", vec![exchange(201), exchange(200)]),
            with("first", "passed", vec![exchange(404)]),
            case("silent", "passed"),
            with("refused", "failed", vec![exchange(500)]),
            case("skipped", "skipped"),
        ],
    };

    let text = recording("storage/blob", &results, &rules(), &[]).expect("a recording");

    assert!(text.ends_with("}\n"));
    assert_eq!(
        serde_json::from_str::<Value>(&text).expect("JSON"),
        json!({
            "suite": "storage/blob",
            "region": REGION,
            "versions": {"Client": "1.2.3"},
            "skipped": {"skipped": "A detail."},
            "cases": {
                "first": [exchange(404)],
                "silent": [],
                "second": [exchange(201), exchange(200)],
            },
        })
    );
}

/// The program's exchanges become comparable with the suite's rules. A key in an exchange fails
/// the run.
#[test]
fn exchanges_become_comparable_and_hold_no_key() {
    let rules = rules();
    let read = || -> Results {
        serde_json::from_value(json!({
            "started": "now",
            "versions": {},
            "replacements": {"{account}": "name"},
            "cases": [{
                "id": "first", "outcome": "passed", "detail": "", "tests": [], "responses": [],
                "exchanges": [{
                    "request": {"method": "GET", "target": "/name", "length": 0, "body": "",
                        "headers": {"Authorization": "SharedKey name:signature"}},
                    "response": {"status": 200, "headers": {}, "length": 4, "body": "name"},
                }],
            }],
        }))
        .expect("results")
    };

    let mut results = read();
    results
        .comparable(Some(&rules), vec!["account-key".to_owned()])
        .expect("no secret");
    let exchange = &results.cases[0].exchanges[0];
    assert_eq!(exchange["request"]["target"], "/{account}");
    assert_eq!(
        exchange["request"]["headers"]["authorization"],
        "{redacted}"
    );
    assert_eq!(exchange["response"]["body"], "{account}");

    let mut results = read();
    assert_eq!(
        results.comparable(Some(&rules), vec!["signature".to_owned()]),
        Err("In an exchange of the case first, the request header authorization holds a secret of the run.".to_owned())
    );

    // A suite that isn't compared has no rules and keeps no exchange.
    let mut results = read();
    results.comparable(None, Vec::new()).expect("no rules");
    assert_eq!(results.cases[0].exchanges, Vec::<Value>::new());
}

/// Only a setting that holds a key or a secret is one.
#[test]
fn the_settings_with_a_key_or_a_secret_are_secrets() {
    let settings = [
        ("BLOB_ENDPOINT", "https://account.example/".to_owned()),
        ("BLOB_AZURE_KEY", "key".to_owned()),
        ("KEY_VAULT_AZURE_SECRET", "secret".to_owned()),
    ];
    assert_eq!(secrets(&settings), ["key", "secret"]);
}

/// The folder is a repository without a commit, which a run needs before it builds an image or starts
/// the Azure CLI. So the error about the rules shows that neither started, also when the scratch
/// folder is inside another checkout.
#[test]
fn a_suite_without_rules_fails_before_a_build_or_an_azure_command() {
    let scratch = Scratch::new("xtask", "suite-without-rules");
    let root = scratch.path("root");
    let source = root.join(ROOT).join("example");
    let work = scratch.path("work");
    for directory in [&source, &work] {
        fs::create_dir_all(directory).expect("a directory");
    }
    let git = Command::new("git")
        .args(["init", "--quiet", "--template="])
        .arg(&root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_CONFIG_GLOBAL", scratch.path("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("git starts");
    assert!(git.success(), "a repository without a commit");
    fs::write(source.join("suite.toml"), "required = [\"reads\"]\n").expect("a suite file");
    fs::write(source.join("Client.Containerfile"), "").expect("a Containerfile");
    fs::write(source.join("run.py"), "").expect("a program");
    let suite = Suite {
        name: "example",
        product: "Product.Containerfile",
        clients: &[],
        input: None,
        azure: None,
    };
    let run = |not_compared| {
        let client = Client {
            programs: &[Program::Python {
                folder: ".",
                script: "run.py",
            }],
            fixture: Fixture::QueueAccount,
            skips: None,
            not_compared,
        };
        super::run(
            &root,
            &work,
            &suite,
            &client,
            &Account {
                subscription: "Test",
                test_tenant: "00000000-0000-0000-0000-000000000000",
            },
            &work.join("report.json"),
        )
        .expect_err("a run that stops")
        .to_string()
    };

    let error = run(None);
    assert!(
        error.starts_with("The suite example needs exchange-rules.json: "),
        "{error}"
    );
    let left = fs::read_dir(&work).expect("the work folder").count();
    assert_eq!(left, 0, "a run without rules prepares nothing");

    // A suite that isn't compared needs no rules, so it gets as far as the commit.
    let error = run(Some("A reason."));
    assert!(error.contains("run this in a Git checkout"), "{error}");

    // With rules, so does a suite that is compared.
    let rules = r#"{"description": "", "redact": [], "connection": [], "patterns": []}"#;
    fs::write(source.join("exchange-rules.json"), rules).expect("rules");
    let error = run(None);
    assert!(error.contains("run this in a Git checkout"), "{error}");
    scratch.remove().expect("the scratch folder is removed");
}

/// A case that passed without an exchange fails the run, also beside a case that has one. A case
/// that failed or was skipped needs none.
#[test]
fn every_passed_case_records_an_exchange() {
    let results = |cases: Vec<Case>| Results {
        started: "now".to_owned(),
        versions: BTreeMap::new(),
        run: Run::default(),
        cases,
    };
    let recorded = Case {
        exchanges: vec![json!({"response": {"status": 200}})],
        ..case("second", "passed")
    };

    let mixed = results(vec![
        case("first", "passed"),
        recorded.clone(),
        case("third", "failed"),
        case("fourth", "skipped"),
        case("fifth", "passed"),
    ]);
    assert_eq!(mixed.unrecorded(), ["first", "fifth"]);

    // The problem names the program's file and the cases. A program that records every case has
    // no problem, and neither has a suite that isn't compared.
    let python = Program::Python {
        folder: ".",
        script: "run_azure.py",
    };
    let client = |not_compared| Client {
        programs: &[],
        fixture: Fixture::QueueAccount,
        skips: None,
        not_compared,
    };
    let all = [
        (python, mixed),
        (Program::Node("run.mjs"), results(vec![recorded])),
    ];
    assert_eq!(
        silent(&client(None), &all),
        [
            "run_azure.py recorded no exchange for first, fifth, so the acceptance check can't \
             compare that with Azure Double. Make it write the `exchanges` of each case."
        ]
    );
    assert_eq!(silent(&client(None), &all[1..]), Vec::<String>::new());
    assert_eq!(
        silent(&client(Some("A reason.")), &all),
        Vec::<String>::new()
    );
}

/// A run in which one passed case recorded an exchange and another didn't fails, and leaves the
/// recording of an earlier run as it was. With an exchange for both, it replaces the recording.
#[test]
fn a_run_with_a_silent_case_fails_and_keeps_the_recording() {
    let scratch = Scratch::new("xtask", "silent-case");
    let source = scratch.path("suite");
    fs::create_dir_all(&source).expect("the suite's folder");
    let file = source.join(RECORDING);
    fs::write(&file, "an earlier recording").expect("a recording");
    let report = scratch.path("report.json");
    let client = Client {
        programs: &[],
        fixture: Fixture::QueueAccount,
        skips: None,
        not_compared: None,
    };
    let rules = rules();
    let conclusion = Conclusion {
        suite: "example",
        source: &source,
        client: &client,
        // The silent case isn't required, so only its missing exchange can fail the run.
        required: &["recorded".to_owned()],
        rules: Some(&rules),
        commit: "a commit",
        uncommitted_changes: false,
        report: &report,
    };
    let run = |exchanges: Vec<Value>| {
        let recorded = Case {
            exchanges: vec![json!({"request": {}, "response": {"status": 200}})],
            ..case("recorded", "passed")
        };
        let other = Case {
            exchanges,
            ..case("other", "passed")
        };
        let results = Results {
            started: "now".to_owned(),
            versions: BTreeMap::new(),
            run: Run::default(),
            cases: vec![recorded, other],
        };
        let account = Account {
            subscription: "the-subscription",
            test_tenant: "the-tenant",
        };
        let program = Program::Node("run.mjs");
        let names = Names::new(0xab, 0xcd, 0xef);
        conclusion
            .write(vec![(program, results)], &names, &account, &[])
            .expect("a conclusion")
    };
    let read = || fs::read_to_string(&file).expect("the recording");

    assert_eq!(run(Vec::new()), ExitCode::FAILURE);
    assert_eq!(read(), "an earlier recording");
    assert!(report.exists(), "a run that fails still leaves its report");

    let exchange = json!({"request": {}, "response": {"status": 201}});
    assert_eq!(run(vec![exchange]), ExitCode::SUCCESS);
    let recording = Recording::parse(&read()).expect("a recording");
    let cases: Vec<_> = recording.cases.keys().map(String::as_str).collect();
    assert_eq!(cases, ["other", "recorded"]);
    scratch.remove().expect("the scratch folder is removed");
}

/// Nothing that names the run, its subscription, or its tenant gets into a recording, wherever a
/// program or Azure puts it: a run whose exchange, version, or skipped case holds one, in any
/// encoding, writes no recording.
#[test]
fn a_recording_with_a_private_value_is_refused() {
    let names = Names::new(0xab, 0xcd, 0xef);
    let account = Account {
        subscription: "the-subscription",
        test_tenant: "the-tenant",
    };
    let settings = [
        ("BLOB_AZURE_KEY", "the-key".to_owned()),
        ("OTHER_SETTING", "the-client".to_owned()),
        ("ACCEPTANCE_AZURE_REGION", REGION.to_owned()),
    ];
    let private = private(&names, &account, &settings);
    let refused = |change: &dyn Fn(&mut Results)| {
        let exchange = json!({"request": {}, "response": {"status": 200, "body": REGION}});
        let mut results = Results {
            started: "now".to_owned(),
            versions: BTreeMap::new(),
            run: Run::default(),
            cases: vec![
                Case {
                    exchanges: vec![exchange],
                    ..case("first", "passed")
                },
                case("second", "skipped"),
            ],
        };
        change(&mut results);
        recording("sample", &results, &rules(), &private).err()
    };
    assert!(refused(&|_| ()).is_none());
    for value in [
        &names.group,
        &names.account,
        &names.run,
        &names.password,
        "the-subscription",
        "THE-TENANT",
        "the-key",
        "the%2Dclient",
    ] {
        let changes: [&dyn Fn(&mut Results); 3] = [
            &|results| results.cases[0].exchanges[0]["response"]["body"] = json!(value),
            &|results| results.cases[1].detail = format!("Because of {value}."),
            &|results| {
                results.versions = BTreeMap::from([("Client".to_owned(), value.to_owned())]);
            },
        ];
        for change in changes {
            let error = refused(change).expect("an error").to_string();
            assert!(error.contains("can't be public"), "{error}");
            assert!(!error.contains(value), "{error}");
        }
    }
}

/// A case without exchanges in the program's file has none, as a case that sends no request does.
#[test]
fn a_case_reads_without_exchanges() {
    let read: Case = serde_json::from_value(json!({
        "id": "first", "outcome": "passed", "detail": "", "tests": [], "responses": ["GET 200"],
    }))
    .expect("a case");

    assert_eq!(read.exchanges, Vec::<Value>::new());
    assert_eq!(
        serde_json::to_value(&read).expect("JSON")["exchanges"],
        Value::Null
    );
}

#[test]
fn only_passed_and_skipped_cases_confirm_a_suite() {
    const NONE: [&str; 0] = [];
    let needed = required("required = [\"one\", \"two\"]").expect("a suite file");
    let found = |outcomes: &[(&str, &str)]| {
        let cases: Vec<_> = outcomes
            .iter()
            .map(|(id, outcome)| case(id, outcome))
            .collect();
        problems(&needed, None, &cases)
    };
    assert_eq!(found(&[("one", "passed"), ("two", "passed")]), NONE);
    assert_eq!(found(&[("one", "passed"), ("two", "skipped")]), NONE);
    assert_eq!(
        found(&[("one", "passed"), ("two", "failed")]),
        ["Azure didn't give the answer two expects."]
    );
    assert_eq!(
        found(&[("one", "passed")]),
        ["The results have no case two."]
    );
    assert_eq!(
        found(&[("one", "skipped"), ("two", "skipped")]),
        ["No case passed."]
    );
}

#[test]
fn the_test_program_gets_its_settings_outside_its_arguments_and_a_time_limit() {
    let settings = [("KEY", "secret".to_owned())];
    let command = test_command(
        Path::new("in"),
        "sdk",
        Program::Dotnet {
            folder: ".",
            assembly: "Test.dll",
        },
        &settings,
    );
    assert!(
        command
            .get_args()
            .all(|arg| !arg.to_string_lossy().contains("secret"))
    );
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(args[..5], ["run", "--rm", "--init", "--timeout", "3600"]);
    assert!(args.windows(2).any(|pair| pair == ["--env", "KEY"]));
    assert!(
        command
            .get_envs()
            .any(|entry| entry == (OsStr::new("KEY"), Some(OsStr::new("secret"))))
    );
}

#[test]
fn a_skipped_case_needs_a_reason() {
    let mut skipped = case("two", "skipped");
    skipped.detail.clear();
    assert_eq!(
        problems(&[], None, &[case("one", "passed"), skipped]),
        ["two was skipped without a reason."]
    );
}

/// A run against Azure skips `entity-recreate-old-links`, because Azure's rule for old links is
/// unresolved, and still runs `queue-recreate`. The driver's own table names the same cases,
/// and its `--check-skips` checks that its dispatch follows the table.
#[test]
fn the_service_bus_driver_skips_only_the_listed_cases_on_azure() {
    let client = super::super::SUITES
        .iter()
        .find(|suite| suite.name == "service-bus")
        .and_then(|suite| suite.azure.as_ref());
    let skips = client.and_then(|client| client.skips).expect("the list");
    let cases = |odd: &str| -> Vec<_> {
        let ids = skips.iter().copied().chain(["queue-recreate"]);
        ids.chain(["lock-expiry"])
            .map(|id| {
                case(
                    id,
                    if skips.contains(&id) == (id != odd) {
                        "skipped"
                    } else {
                        "passed"
                    },
                )
            })
            .collect()
    };
    let found = |odd: &str| problems(&[], Some(skips), &cases(odd));
    assert_eq!(found(""), Vec::<String>::new());
    assert_eq!(
        found("queue-recreate"),
        ["queue-recreate was skipped, unlike the suite's list."]
    );
    assert_eq!(
        found("entity-recreate-old-links"),
        ["entity-recreate-old-links wasn't skipped, unlike the suite's list."]
    );

    let driver = include_str!("../../../../tests/acceptance/service-bus/Program.cs");
    let (_, table) = driver
        .split_once("var skippedOnAzure =")
        .expect("the table");
    let (table, _) = table.split_once("\n};").expect("the end of the table");
    let named: Vec<_> = table
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("[\"")?.split_once("\"]"))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(named, skips);
}

/// A program's exchanges can hold a key until the run checks them, so neither the program nor the
/// engine writes them to a file: the only folder the container gets is read-only, and the engine
/// keeps no log.
#[test]
fn no_file_holds_an_exchange_before_its_check() {
    let program = Program::Node("run.mjs");
    let command = test_command(Path::new("in"), "image", program, &[]);
    let args: Vec<_> = command
        .get_args()
        .map(|arg| arg.to_str().expect("UTF-8"))
        .collect();
    let after = |option: &str| -> Vec<_> {
        args.windows(2)
            .filter(|pair| pair[0] == option)
            .map(|pair| pair[1])
            .collect()
    };
    assert_eq!(after("--log-driver"), ["none"]);
    let volumes = after("--volume");
    assert_eq!(volumes.len(), 1, "{volumes:?}");
    assert!(volumes[0].ends_with(":/acceptance:ro"), "{volumes:?}");
    assert!(!args.contains(&"--mount"), "{args:?}");
}

/// What a program prints doesn't get into the results, which go to the file that the start script
/// names. A program that writes them to standard output itself would mix the two.
#[cfg(unix)]
#[test]
fn the_results_do_not_mix_with_what_the_program_prints() {
    const PROGRAM: &str = r#"
        echo "PASS first"
        test "$1" = argument && test "$2" = --results || exit 4
        echo '{"started": "now", "versions": {}, "cases": []}' > "$3"
        echo "1 passed"
    "#;
    let mut command = Command::new("sh");
    command.args([
        "-c", START, "sh", "sh", "-c", PROGRAM, "program", "argument",
    ]);
    let started = results(&mut command).map(|results| results.started);
    assert_eq!(
        started.map_err(|error| error.to_string()),
        Ok("now".to_owned())
    );
}

/// The run reads the results from standard output. A program that stops early, or prints
/// something else, fails the run with an error that doesn't quote what it printed.
#[cfg(unix)]
#[test]
fn results_come_from_standard_output_and_errors_do_not_quote_them() {
    let run = |script: &str| {
        results(Command::new("sh").args(["-c", script]))
            .map(|results| results.started)
            .map_err(|error| error.to_string())
    };
    assert_eq!(
        run(r#"echo '{"started": "now", "versions": {}, "cases": []}'"#),
        Ok("now".to_owned())
    );
    assert_eq!(
        run(r#"printf '{"started": "synthetic-key'; exit 3"#),
        Err("The test program failed with exit status: 3.".to_owned())
    );
    assert_eq!(
        run(r#"printf '{"started": "now", "versions": "synthetic-key"}'"#),
        Err("The test program's results can't be read, from line 1 column 46.".to_owned())
    );
}
