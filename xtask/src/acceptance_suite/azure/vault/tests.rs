use super::super::entra::{ATTEMPTS, SEARCHES};
use super::super::{Fixture, Names, Setting, with_fixture};

const GROUP: &str = "azure-double-acceptance-00000000000000ab";
const VAULT: &str = "double00000000000000ab";
const TAG: &str = "acceptance-run=00000000000000cd";
/// The tag of another run, whose objects have the same name.
const OTHER: &str = "acceptance-run=00000000000000ce";
/// An object whose creation failed on this side.
const FOUND_ID: &str = "00000000-0000-0000-0000-000000000003";
/// An object of someone else.
const OTHER_ID: &str = "00000000-0000-0000-0000-000000000004";

/// The text by which a test recognizes a command, without the subscription.
fn text(args: &[&str]) -> String {
    let (subscription, args) = args
        .split_last_chunk::<2>()
        .map_or((&[][..], args), |found| (found.1.as_slice(), found.0));
    assert_eq!(subscription, ["--subscription", "Test"]);
    args.join(" ")
}

/// What a subscription in which everything works answers.
fn working(command: &str) -> String {
    let answers = [
        ("provider show", "Registered"),
        ("group exists", "false"),
        ("account show", "subscription-id tenant-id"),
        (
            "rest --method post --url https://graph.microsoft.com/v1.0/applications",
            "00000000-0000-0000-0000-000000000002 client-id the-secret",
        ),
        (
            "rest --method post --url https://graph.microsoft.com/v1.0/servicePrincipals",
            "00000000-0000-0000-0000-000000000001",
        ),
        (
            "keyvault create",
            "/subscriptions/subscription-id/vault https://vault.example/",
        ),
    ];
    answers
        .iter()
        .find(|(start, _)| command.starts_with(start))
        .map_or_else(String::new, |(_, answer)| (*answer).to_owned())
}

/// Runs a program for a vault with an Azure CLI that `answer` stands in for. Returns the result and
/// each command.
fn run(
    answer: impl Fn(&str) -> Result<String, String>,
    test: Result<(), &str>,
) -> (Result<Vec<Setting>, String>, Vec<String>) {
    let mut commands = Vec::new();
    let mut az = |args: &[&str]| {
        let command = text(args);
        let answer = answer(&command);
        commands.push(command);
        answer
    };
    let names = Names::new(0xab, 0xcd, 0xef);
    let result = with_fixture(&mut az, &names, "Test", Fixture::Vault, |settings| {
        test.map(|()| settings.to_vec()).map_err(Into::into)
    });
    (result.map_err(|error| error.to_string()), commands)
}

/// The deletions, in order.
fn deletions(commands: &[String]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|command| {
            command
                .strip_prefix("rest --method delete --url https://graph.microsoft.com/v1.0/")
                .or_else(|| command.starts_with("group delete").then_some("group"))
                .or_else(|| command.starts_with("keyvault purge").then_some("vault"))
        })
        .collect()
}

const EVERY_DELETION: [&str; 6] = [
    "group",
    "servicePrincipals/00000000-0000-0000-0000-000000000001",
    "directory/deletedItems/00000000-0000-0000-0000-000000000001",
    "applications/00000000-0000-0000-0000-000000000002",
    "directory/deletedItems/00000000-0000-0000-0000-000000000002",
    "vault",
];

#[test]
fn a_program_gets_the_vault_and_a_temporary_application() {
    let (result, commands) = run(|command| Ok(working(command)), Ok(()));
    let expected = [
        ("KEY_VAULT_ENDPOINT", "https://vault.example/"),
        ("KEY_VAULT_AZURE_TENANT", "tenant-id"),
        ("KEY_VAULT_AZURE_CLIENT", "client-id"),
        ("KEY_VAULT_AZURE_SECRET", "the-secret"),
    ];
    assert_eq!(
        result.expect("a run"),
        expected.map(|(name, value)| (name, value.to_owned()))
    );
    assert!(
        commands
            .iter()
            .all(|command| !command.contains("the-secret")),
        "{commands:?}"
    );
    assert_eq!(deletions(&commands), EVERY_DELETION);
}

/// The application must not reach anything but the run's own vault.
#[test]
fn the_application_gets_one_role_on_the_vault() {
    let (_, commands) = run(|command| Ok(working(command)), Ok(()));
    let roles: Vec<_> = commands
        .iter()
        .filter(|command| command.starts_with("role assignment"))
        .collect();
    assert_eq!(
        roles,
        [
            "role assignment create --role Key Vault Secrets Officer --assignee-object-id \
          00000000-0000-0000-0000-000000000001 --assignee-principal-type ServicePrincipal --scope \
          /subscriptions/subscription-id/vault --output none"
        ]
    );
}

#[test]
fn a_failed_program_leaves_nothing() {
    let (result, commands) = run(|command| Ok(working(command)), Err("the program failed"));
    assert_eq!(result, Err("the program failed".to_owned()));
    assert_eq!(deletions(&commands), EVERY_DELETION);
}

#[test]
fn a_subscription_without_key_vault_creates_nothing() {
    let (result, commands) = run(|_| Ok("NotRegistered".to_owned()), Ok(()));
    let error = result.expect_err("refused");
    assert!(error.contains("--namespace Microsoft.KeyVault"), "{error}");
    assert_eq!(commands.len(), 1);
}

#[test]
fn a_group_that_was_not_created_leaves_no_application() {
    let (_, commands) = run(
        |command| {
            if command.starts_with("group create") {
                return Err("no group".to_owned());
            }
            Ok(working(command))
        },
        Ok(()),
    );
    assert!(
        commands
            .iter()
            .all(|command| !command.starts_with("rest") && !command.starts_with("keyvault")),
        "{commands:?}"
    );
}

/// A creation can fail on this side after Azure created the object.
#[test]
fn objects_whose_creation_failed_are_found_by_name() {
    let (result, commands) = run(
        |command| {
            if command.starts_with("rest --method post") {
                return Err("the connection closed".to_owned());
            }
            if command.starts_with("rest --method get") {
                assert!(
                    command.contains(&format!("?$filter=startswith(displayName,'{GROUP}')")),
                    "{command}"
                );
                assert!(command.contains("to_string(tags)"), "{command}");
                let application = command.contains("/applications?");
                let found = format!("{FOUND_ID} [\"another-tag\",\"{TAG}\"]");
                return Ok(if application { found } else { String::new() });
            }
            Ok(working(command))
        },
        Ok(()),
    );
    assert_eq!(result, Err("the connection closed".to_owned()));
    assert_eq!(
        deletions(&commands),
        [
            "group",
            &format!("applications/{FOUND_ID}"),
            &format!("directory/deletedItems/{FOUND_ID}")
        ]
    );
    assert!(
        commands
            .iter()
            .all(|command| !command.starts_with("keyvault")),
        "{commands:?}"
    );
}

/// Only the tag shows that the run created an object, because a name doesn't.
#[test]
fn objects_without_the_run_s_tag_are_left_alone() {
    let other = format!("{OTHER_ID} [\"{OTHER}\"]");
    for (found, deleted) in [
        (format!("{OTHER_ID} []"), None),
        (other.clone(), None),
        (format!("{other}\n{FOUND_ID} [\"{TAG}\"]"), Some(FOUND_ID)),
    ] {
        let (result, commands) = run(
            |command| {
                if command.starts_with("rest --method post") {
                    return Err("the connection closed".to_owned());
                }
                if command.starts_with("rest --method get") {
                    return Ok(found.clone());
                }
                Ok(working(command))
            },
            Ok(()),
        );
        let error = result.expect_err("something is left");
        for kind in ["service principal", "application"] {
            let left = format!("The {kind} {GROUP} may still exist");
            assert!(error.contains(&left), "{error}");
        }
        let expected: Vec<_> = ["servicePrincipals", "applications"]
            .iter()
            .flat_map(|kind| {
                deleted.iter().flat_map(move |id| {
                    [
                        format!("{kind}/{id}"),
                        format!("directory/deletedItems/{id}"),
                    ]
                })
            })
            .collect();
        assert_eq!(deletions(&commands)[1..], expected);
    }
}

#[test]
fn a_vault_without_the_run_s_tag_is_left_alone() {
    for deleted in ["acceptance-run=", OTHER] {
        let (result, commands) = run(
            |command| {
                if command.starts_with("keyvault create") {
                    return Err("no vault".to_owned());
                }
                if command.starts_with("keyvault list-deleted") {
                    return Ok(deleted.to_owned());
                }
                Ok(working(command))
            },
            Ok(()),
        );
        let error = result.expect_err("something is left");
        assert!(
            error.contains(&format!("The deleted key vault {VAULT} may still exist")),
            "{error}"
        );
        assert_eq!(deletions(&commands), EVERY_DELETION[..5]);
    }
}

#[test]
fn everything_a_run_creates_has_its_tag() {
    let (_, commands) = run(|command| Ok(working(command)), Ok(()));
    let created = ["group create", "rest --method post", "keyvault create"];
    let created: Vec<_> = commands
        .iter()
        .filter(|command| created.iter().any(|start| command.starts_with(start)))
        .collect();
    assert_eq!(created.len(), 4);
    assert!(
        created.iter().all(|command| command.contains(TAG)),
        "{created:?}"
    );
}

/// Azure can take a while to list an object that it just created.
#[test]
fn a_search_that_finds_nothing_is_repeated() {
    let searches = std::cell::Cell::new(0);
    let (_, commands) = run(
        |command| {
            if command.starts_with("keyvault create") {
                return Err("no vault".to_owned());
            }
            if command.starts_with("keyvault list-deleted") {
                searches.set(searches.get() + 1);
                let listed = searches.get() == SEARCHES;
                return Ok(if listed { TAG } else { "" }.to_owned());
            }
            Ok(working(command))
        },
        Ok(()),
    );
    assert_eq!(searches.get(), SEARCHES);
    assert_eq!(deletions(&commands), EVERY_DELETION);
}

/// People paste errors into issues.
#[test]
fn an_error_holds_neither_the_subscription_nor_the_tenant() {
    let (result, _) = run(
        |command| {
            if command.starts_with("role assignment") {
                return Err(format!("az {command} failed in tenant-id"));
            }
            Ok(working(command))
        },
        Ok(()),
    );
    let error = result.expect_err("no role");
    assert!(
        error.contains("--scope /subscriptions/<subscription>/vault")
            && error.contains("failed in <tenant>")
            && !error.contains("subscription-id")
            && !error.contains("tenant-id"),
        "{error}"
    );
}

#[test]
fn a_vault_whose_creation_failed_is_purged_if_azure_has_it() {
    for (deleted, purged) in [("", false), (TAG, true)] {
        let (result, commands) = run(
            |command| {
                if command.starts_with("keyvault create") {
                    return Err("no vault".to_owned());
                }
                if command.starts_with("keyvault list-deleted") {
                    return Ok(deleted.to_owned());
                }
                Ok(working(command))
            },
            Ok(()),
        );
        assert_eq!(result, Err("no vault".to_owned()));
        assert_eq!(deletions(&commands).contains(&"vault"), purged);
    }
}

/// Microsoft Entra ID can take a while to know an object that it just created.
#[test]
fn a_request_for_a_new_object_is_repeated() {
    let failures = std::cell::Cell::new(2);
    let (result, _) = run(
        |command| {
            if command.starts_with("role assignment") && failures.get() > 0 {
                failures.set(failures.get() - 1);
                return Err("PrincipalNotFound".to_owned());
            }
            Ok(working(command))
        },
        Ok(()),
    );
    result.expect("a run");
    assert_eq!(failures.get(), 0);
}

#[test]
fn a_service_principal_that_stays_does_not_keep_the_application() {
    let (result, commands) = run(
        |command| {
            if command.contains("/servicePrincipals/00000000-0000-0000-0000-000000000001") {
                return Err("not deleted".to_owned());
            }
            Ok(working(command))
        },
        Ok(()),
    );
    let error = result.expect_err("still there");
    assert!(
        error.contains(&format!("The service principal {GROUP} may still exist"))
            && !error.contains("The application"),
        "{error}"
    );
    assert!(deletions(&commands).ends_with(&EVERY_DELETION[3..]));
}

#[test]
fn a_failed_deletion_names_what_is_left_and_deletes_the_rest() {
    let (result, commands) = run(
        |command| {
            if command.starts_with("rest --method delete") {
                return Err("not deleted".to_owned());
            }
            Ok(working(command))
        },
        Ok(()),
    );
    let error = result.expect_err("still there");
    assert!(
        error.contains(&format!("The application {GROUP} may still exist"))
            && error.contains("not deleted")
            && !error.contains("key vault"),
        "{error}"
    );
    let deletions = deletions(&commands);
    assert_eq!(deletions.len(), 2 * ATTEMPTS + 2);
    assert_eq!(deletions.last(), Some(&"vault"));

    let (result, _) = run(
        |command| {
            if command.starts_with("keyvault purge") {
                return Err("not purged".to_owned());
            }
            Ok(working(command))
        },
        Err("the program failed"),
    );
    let error = result.expect_err("still there");
    assert!(
        error.contains("the program failed")
            && error.contains(&format!("The deleted key vault {VAULT} may still exist"))
            && !error.contains("The application"),
        "{error}"
    );
}
