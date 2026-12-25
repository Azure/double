use std::ffi::OsStr;
use std::path::Path;

use super::{
    Account, Case, Fixture, Names, Program, Results, cli_command, directory_announcement,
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
    assert_eq!(problems(&required, &joined.cases), Vec::<String>::new());
    assert!(Results::join([]).is_none());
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
        Fixture::QueueAccount,
        Fixture::BlobAndQueue,
        Fixture::BlobAccount,
        Fixture::Vault,
        Fixture::Directory,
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

#[test]
fn a_graph_run_says_its_name_and_tag_before_it_creates_anything() {
    let announcement = directory_announcement(&Names::new(0xab, 0xcd, 0xef));
    assert!(announcement.contains(GROUP), "{announcement}");
    assert!(
        announcement.contains("tagged acceptance-run=00000000000000cd,"),
        "{announcement}"
    );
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
        detail: String::new(),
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
        problems(&needed, &cases)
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
