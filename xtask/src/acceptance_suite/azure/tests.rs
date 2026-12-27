use std::cell::RefCell;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::Path;

use super::{
    Account, Case, Fixture, Names, Program, REGION, Results, announce_and_create, cli_command,
    in_test_tenant, problems, required, test_command, with_fixture, with_token,
};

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
fn a_graph_request_gets_the_subscriptions_token_on_standard_input() {
    let mut calls = Vec::new();
    let args = ["rest", "--url", "https://example", "--subscription", "Test"];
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
    assert!(token.starts_with("account get-access-token --resource-type ms-graph"));
    assert!(token.ends_with("--subscription Test"), "{token}");
    assert_eq!(nothing, "");
    assert_eq!(request, &format!("{} --headers @-", args.join(" ")));
    assert_eq!(header, "Authorization=Bearer the-token");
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
    };
    case.hide(&Names::new(0xab, 0xcd, 0xef), &settings);
    assert_eq!(
        case.detail,
        "/subscriptions/<ACCEPTANCE_AZURE_SUBSCRIPTION>/resourceGroups/<group> in eastus"
    );
    assert_eq!(case.responses, ["PUT <name>basic"]);
}

#[test]
fn a_service_bus_program_gets_only_the_connection_string_of_its_namespace() {
    let connection = "Endpoint=sb://bus.example/;SharedAccessKeyName=name;SharedAccessKey=key";
    let mut commands = Vec::new();
    let mut az = |args: &[&str]| {
        let command = args.join(" ");
        let answer = match command.as_str() {
            show if show.starts_with("provider show --namespace Microsoft.ServiceBus ") => {
                "Registered"
            }
            exists if exists.starts_with("group exists ") => "false",
            list if list.starts_with("servicebus namespace authorization-rule keys list ") => {
                connection
            }
            _ => "",
        };
        commands.push(command);
        Ok(answer.to_owned())
    };
    let names = Names::new(0xab, 0xcd, 0xef);
    let settings = with_fixture(&mut az, &names, "Test", Fixture::ServiceBus, |settings| {
        Ok(settings.to_vec())
    })
    .expect("a run");
    assert_eq!(
        settings,
        [("SERVICE_BUS_AZURE_CONNECTION", connection.to_owned())]
    );
    let [_, _, _, create, list, delete] = commands.as_slice() else {
        panic!("six commands, not {commands:?}");
    };
    assert_eq!(
        create,
        &format!(
            "servicebus namespace create --name double00000000000000ab --resource-group {GROUP} \
             --location eastus --sku Standard --output none --subscription Test"
        )
    );
    assert!(list.contains(" --namespace-name double00000000000000ab "));
    assert!(delete.starts_with(&format!("group delete --name {GROUP} ")));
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
        let command = test_command(Path::new("in"), Path::new("out"), "image", program, &[]);
        let args: Vec<_> = command
            .get_args()
            .skip_while(|arg| *arg != "image")
            .collect();
        assert_eq!(args[1..3], start);
        assert_eq!(args[3..], ["--results", "/results/results.json"]);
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
        (Fixture::Machine, &[group, vault]),
        (Fixture::EventHubs, &[group, application]),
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

fn case(id: &str, outcome: &str) -> Case {
    Case {
        id: id.to_owned(),
        outcome: outcome.to_owned(),
        detail: "A detail.".to_owned(),
        tests: Vec::new(),
        responses: Vec::new(),
    }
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
        Path::new("out"),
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
    assert_eq!(
        args[..7],
        ["run", "--rm", "--init", "--timeout", "1800", "--env", "KEY"]
    );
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
