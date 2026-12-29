use std::cell::Cell;

use serde_json::Value;

use super::super::{Fixture, Names, Setting, with_fixture};
use super::{GROUPS, USERS};

const RUN: &str = "azure-double-acceptance-00000000000000ab";
const TAG: &str = "acceptance-run=00000000000000cd";
const POST: &str = "rest --method post --url https://graph.microsoft.com/v1.0/";
const GET: &str = "rest --method get --url https://graph.microsoft.com/v1.0/";
const DELETE: &str = "rest --method delete --url https://graph.microsoft.com/v1.0/";

/// The ID of an object. The number of a created object is that of the command that creates it.
fn id(number: usize) -> String {
    format!("00000000-0000-0000-0000-{number:012}")
}

/// The collection of the object that a command creates.
fn created(command: &str) -> Option<&str> {
    let kind = command.strip_prefix(POST)?.split(' ').next()?;
    (!kind.contains('/')).then_some(kind)
}

/// What a tenant in which everything works answers to command `number`.
fn working(command: &str, number: usize) -> String {
    if let Some(kind) = created(command) {
        let id = id(number);
        return match kind {
            "applications" => format!("{id} client-{number} secret-{number}"),
            _ => id,
        };
    }
    let answers = [
        ("account show", "subscription-id tenant-id"),
        (&format!("{GET}organization"), "tenant.example"),
        (&format!("{GET}servicePrincipals("), "graph-id role-id"),
    ];
    answers
        .iter()
        .find(|(start, _)| command.starts_with(start))
        .map_or_else(String::new, |(_, answer)| (*answer).to_owned())
}

/// Runs a program for a directory with an Azure CLI that `answer` stands in for. Returns the result
/// and each command.
fn run(
    answer: impl Fn(&str) -> Option<Result<String, String>>,
    test: Result<(), &str>,
) -> (Result<Vec<Setting>, String>, Vec<String>) {
    let mut commands = Vec::new();
    let mut az = |args: &[&str]| {
        let command = args.join(" ");
        let command = command
            .strip_suffix(" --subscription Test")
            .expect("the subscription");
        let answer = answer(command).unwrap_or_else(|| Ok(working(command, commands.len())));
        commands.push(command.to_owned());
        answer
    };
    let names = Names::new(0xab, 0xcd, 0xef);
    let result = with_fixture(&mut az, &names, "Test", Fixture::Directory, |settings| {
        test.map(|()| settings.to_vec()).map_err(Into::into)
    });
    (result.map_err(|error| error.to_string()), commands)
}

/// The deletions, in order.
fn deletions(commands: &[String]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|command| command.strip_prefix(DELETE))
        .collect()
}

/// Checks that each created object is deleted, and then its deleted object.
fn check_deleted(commands: &[String]) {
    let mut expected: Vec<_> = commands
        .iter()
        .enumerate()
        .filter_map(|(number, command)| created(command).map(|kind| (kind, number)))
        .flat_map(|(kind, number)| {
            let id = id(number);
            [
                format!("{kind}/{id}"),
                format!("directory/deletedItems/{id}"),
            ]
        })
        .collect();
    let mut deleted = deletions(commands);
    expected.sort_unstable();
    deleted.sort_unstable();
    assert_eq!(deleted, expected);
}

#[test]
fn a_program_gets_the_directory_and_two_applications() {
    let (result, commands) = run(|_| None, Ok(()));
    let settings = result.expect("a run");
    let [("GRAPH_AZURE_DIRECTORY", directory)] = &*settings else {
        panic!("one setting");
    };
    let directory: Value = serde_json::from_str(directory).expect("JSON");
    assert_eq!(directory["tenant"], "tenant-id");
    assert_eq!(directory["users"].as_array().map(Vec::len), Some(USERS));
    let groups = directory["groups"].as_array().expect("groups");
    assert_eq!(groups.len(), GROUPS);
    assert_eq!(groups[3]["name"], groups[5]["name"]);
    assert_eq!(groups[6]["name"], format!("{RUN}'s Group"));
    assert_eq!(groups[6]["alias"], format!("{RUN}-6"));
    for (application, name) in [("reader", "Reader"), ("other", "Other")] {
        let application = &directory[application];
        assert_eq!(application["name"], format!("{RUN} {name}"));
        let secret = application["secret"].as_str().expect("a secret");
        assert!(
            commands.iter().all(|command| !command.contains(secret)),
            "{commands:?}"
        );
    }
    check_deleted(&commands);
}

/// The suite needs no Azure resource, so a run must not ask for a resource group.
#[test]
fn a_run_creates_nothing_in_the_subscription() {
    let (_, commands) = run(|_| None, Ok(()));
    assert!(
        commands
            .iter()
            .all(|command| command.starts_with("rest ") || command.starts_with("account show")),
        "{commands:?}"
    );
}

/// The other application must have no permission, and the reader must not be able to change anything.
#[test]
fn only_the_reader_gets_one_permission() {
    let (result, commands) = run(|_| None, Ok(()));
    let directory: Value =
        serde_json::from_str(&result.expect("a run")[0].1).expect("the directory");
    let reader = directory["reader"]["id"].as_str().expect("an ID");
    let permissions: Vec<_> = commands
        .iter()
        .filter(|command| command.contains("appRoleAssignments"))
        .collect();
    assert_eq!(
        permissions,
        [&format!(
            "{POST}servicePrincipals/{reader}/appRoleAssignments --body \
             {{\"principalId\":\"{reader}\",\"resourceId\":\"graph-id\",\"appRoleId\":\"role-id\"}} \
             --query id --output tsv"
        )]
    );
    let role = commands
        .iter()
        .find(|command| command.contains("appRoles"))
        .expect("the role's ID");
    assert!(role.contains("[?value=='Directory.Read.All']"), "{role}");
}

#[test]
fn everything_a_run_creates_has_its_tag_and_no_user_can_sign_in() {
    let (_, commands) = run(|_| None, Ok(()));
    let created: Vec<_> = commands
        .iter()
        .filter(|command| created(command).is_some())
        .collect();
    assert_eq!(created.len(), USERS + GROUPS + 4);
    for command in created {
        assert!(command.contains(TAG), "{command}");
        assert_eq!(
            command.contains("/users "),
            command.contains(r#""accountEnabled":false"#),
            "{command}"
        );
        // Cleanup looks for an object whose ID it doesn't know by this name and this property.
        for (kind, property) in [("/users ", "jobTitle"), ("/groups ", "description")] {
            assert!(
                !command.contains(kind)
                    || command.contains(&format!(r#""displayName":"{RUN}"#))
                        && command.contains(&format!(r#""{property}":"{TAG}""#)),
                "{command}"
            );
        }
    }
}

/// The cases expect these memberships, and the test program waits for them.
#[test]
fn the_groups_have_the_members_and_types_that_the_cases_expect() {
    let (result, commands) = run(|_| None, Ok(()));
    let directory: Value =
        serde_json::from_str(&result.expect("a run")[0].1).expect("the directory");
    let id = |object: &Value| object.as_str().expect("an ID").to_owned();
    let user = |index: usize| id(&directory["users"][index]);
    let group = |index: usize| id(&directory["groups"][index]["id"]);
    let expected: Vec<_> = [
        (0, user(0)),
        (1, group(0)),
        (2, group(1)),
        (3, user(1)),
        (4, group(3)),
        (5, user(1)),
    ]
    .iter()
    .map(|(index, member)| {
        format!(
            "{POST}groups/{}/members/$ref --body {{\"@odata.id\":\
             \"https://graph.microsoft.com/v1.0/directoryObjects/{member}\"}} --query '' \
             --output tsv",
            group(*index)
        )
    })
    .collect();
    let members: Vec<_> = commands
        .iter()
        .filter(|command| command.contains("/members/$ref"))
        .collect();
    assert_eq!(members, expected.iter().collect::<Vec<_>>());
    let groups = commands
        .iter()
        .filter(|command| created(command) == Some("groups"));
    for (index, command) in groups.enumerate() {
        let types = if [5, 6].contains(&index) {
            r#""mailEnabled":true,"securityEnabled":false,"groupTypes":["Unified"]"#
        } else {
            r#""mailEnabled":false,"securityEnabled":true,"groupTypes":[]"#
        };
        assert!(command.contains(types), "{command}");
    }
}

#[test]
fn a_tenant_without_a_domain_stops_the_run_before_it_creates_anything() {
    let (result, commands) = run(
        |command| {
            command
                .starts_with(&format!("{GET}organization"))
                .then(|| Ok(String::new()))
        },
        Ok(()),
    );
    assert_eq!(
        result,
        Err("The Azure CLI didn't return the tenant's initial domain.".to_owned())
    );
    assert!(
        commands.iter().all(|command| created(command).is_none()),
        "{commands:?}"
    );
}

#[test]
fn a_failed_program_leaves_nothing() {
    let (result, commands) = run(|_| None, Err("the program failed"));
    assert_eq!(result, Err("the program failed".to_owned()));
    check_deleted(&commands);
}

/// A creation can fail on this side after Azure created the object.
#[test]
fn an_object_whose_creation_failed_is_found_by_name() {
    for (kind, name, other, tag, known) in [
        ("users", "user", "group", "jobTitle", id(2)),
        ("groups", "group", "user", "description", id(4)),
    ] {
        let (lost, other_id) = (id(1001), id(1002));
        let creations = Cell::new(0);
        let (result, commands) = run(
            |command| {
                if created(command) == Some(kind) {
                    creations.set(creations.get() + 1);
                    return (creations.get() == 2).then(|| Err("the connection closed".to_owned()));
                }
                let search = command.strip_prefix(GET)?.strip_prefix(kind)?;
                assert_eq!(
                    search,
                    format!(
                        "?$filter=startswith(displayName,'{RUN}') --query \
                         value[].join(' ', [id, to_string([{tag}])]) --output tsv"
                    )
                );
                Some(Ok(format!(
                    "{lost} [\"{TAG}\"]\n{known} [\"{TAG}\"]\n{other_id} [null]"
                )))
            },
            Ok(()),
        );
        let error = result.expect_err("no object");
        assert!(
            error.starts_with("the connection closed\n")
                && error.contains(&format!(
                    "At least one {name} whose name starts with {RUN} may still exist"
                ))
                && !error.contains(&format!("one {other}")),
            "{error}"
        );
        let deleted = deletions(&commands);
        let count = |id: &str| {
            let url = format!("{kind}/{id}");
            deleted.iter().filter(|deleted| **deleted == url).count()
        };
        assert_eq!(
            [count(&lost), count(&known), count(&other_id)],
            [1, 1, 0],
            "{deleted:?}"
        );
    }
}

/// People paste errors into issues.
#[test]
fn an_error_does_not_hold_the_tenant() {
    let (result, _) = run(
        |command| {
            (created(command) == Some("users"))
                .then(|| Err(format!("az {command} failed in tenant-id")))
        },
        Ok(()),
    );
    let error = result.expect_err("no user");
    assert!(
        error.contains("@<domain>")
            && error.contains("failed in <tenant>")
            && error.contains(r#""password":"<password>""#)
            && !error.contains("tenant.example")
            && !error.contains("tenant-id")
            && !error.contains("Aa-00000000000000ef"),
        "{error}"
    );
}

/// Microsoft Graph's service principal has a different ID in each tenant.
#[test]
fn a_refused_consent_does_not_hold_an_id_of_the_tenant() {
    let (result, commands) = run(
        |command| {
            command
                .contains("appRoleAssignments")
                .then(|| Err(format!("az {command} was refused")))
        },
        Ok(()),
    );
    let error = result.expect_err("no permission");
    assert!(
        error.contains(r#""resourceId":"<Microsoft Graph>""#) && !error.contains("graph-id"),
        "{error}"
    );
    check_deleted(&commands);
}

/// The permission to read the directory must not outlive the run's other objects.
#[test]
fn the_applications_are_deleted_first() {
    let (_, commands) = run(|_| None, Ok(()));
    let mut kinds: Vec<_> = deletions(&commands)
        .iter()
        .filter_map(|url| url.split('/').next())
        .filter(|kind| *kind != "directory")
        .collect();
    kinds.dedup();
    assert_eq!(
        kinds,
        ["servicePrincipals", "applications", "groups", "users"]
    );
}

#[test]
fn an_object_that_stays_is_named_and_the_rest_is_deleted() {
    let (result, commands) = run(
        |command| {
            command
                .strip_prefix(DELETE)?
                .starts_with("users/")
                .then(|| Err("not deleted".to_owned()))
        },
        Ok(()),
    );
    let error = result.expect_err("still there");
    assert!(
        error.contains(&format!(
            "At least one user whose name starts with {RUN} may still exist"
        )) && !error.contains("one group"),
        "{error}"
    );
    let applications = deletions(&commands)
        .iter()
        .filter(|url| url.starts_with("applications/"))
        .count();
    assert_eq!(applications, 2);
}
