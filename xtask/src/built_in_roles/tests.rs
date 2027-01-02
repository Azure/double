use serde_json::{Value, json};

use super::*;
use crate::scratch::Scratch;

const READER: &str = "acdd72a7-3385-48ef-bd42-f606fba81ae7";
const OWNER: &str = "8e3af657-a8ff-443c-a75c-2fe8c4bcb635";

fn role(name: &str, role_name: &str) -> Value {
    json!({
        "name": name,
        "roleName": role_name,
        "type": "BuiltInRole",
        "description": "A role.",
        "assignableScopes": ["/"],
        "permissions": [{
            "actions": ["*/read", "Microsoft.Support/*"],
            "notActions": [],
            "dataActions": [],
            "notDataActions": []
        }],
        "createdOn": "2015-02-02T21:55:09.8806423Z",
        "updatedOn": "2021-11-11T20:13:47.8628684Z"
    })
}

fn export(roles: &[Value]) -> Value {
    json!({"exportedOn": "2027-01-02", "apiVersion": API_VERSION, "roles": roles})
}

/// Why the task refuses `export`.
fn refused(export: &Value) -> String {
    check_export(export.to_string().as_bytes())
        .expect_err("the export is refused")
        .to_string()
}

fn checked(roles: &[Value]) -> (Header, BTreeMap<String, Role>) {
    check_export(export(roles).to_string().as_bytes()).expect("the export is valid")
}

fn arguments(args: &[&str]) -> Result<Arguments, String> {
    parse(args.iter().map(OsString::from))
}

#[test]
fn the_arguments_name_an_export_and_learns_folder() {
    let expected = |output: Option<&str>| Arguments {
        export: "export.json".into(),
        learn: "learn".into(),
        output: output.map(PathBuf::from),
    };
    assert_eq!(
        arguments(&["export.json", "--learn", "learn"]),
        Ok(expected(None))
    );
    assert_eq!(
        arguments(&["--output", "out", "--learn", "learn", "export.json"]),
        Ok(expected(Some("out")))
    );
    for args in [
        &[][..],
        &["export.json"],
        &["--learn", "learn"],
        &["export.json", "--learn"],
        &["export.json", "--learn", ""],
        &["", "--learn", "learn"],
        &["export.json", "other.json", "--learn", "learn"],
        &["export.json", "--learn", "learn", "--learn", "other"],
    ] {
        assert_eq!(arguments(args), Err(USAGE.to_owned()), "{args:?}");
    }
    assert_eq!(
        arguments(&["export.json", "--force"]),
        Err(format!("unknown built-in-roles option: --force\n{USAGE}"))
    );
}

#[test]
fn an_export_that_is_not_only_built_in_roles_is_refused() {
    let with = |field: &str, value: Value| {
        let mut role = role(READER, "Reader");
        role[field] = value;
        refused(&export(&[role]))
    };
    for (message, expected) in [
        (
            with("type", json!("CustomRole")),
            "is a CustomRole, not a BuiltInRole",
        ),
        (
            with("name", json!("reader")),
            "has a name that isn't a GUID",
        ),
        (
            with("createdBy", json!("someone")),
            "unknown field `createdBy`",
        ),
        (
            with("description", Value::Null),
            "invalid type: null, expected a string",
        ),
        (
            with(
                "permissions",
                json!([{"actions": [], "notActions": [], "dataActions": [], "notDataActions": [],
                    "condition": "true"}]),
            ),
            "has a condition without a conditionVersion",
        ),
        (
            refused(&export(&[
                role(READER, "Reader"),
                role(&READER.to_uppercase(), "Reader"),
            ])),
            "two roles have the name",
        ),
        (refused(&export(&[])), "the export holds no role"),
    ] {
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn a_role_is_recorded_under_its_guid_in_lowercase() {
    let (header, roles) = checked(&[role(&READER.to_uppercase(), "Reader")]);
    assert_eq!(roles, checked(&[role(READER, "Reader")]).1);
    let text = record(&header, &roles).expect("the record is written");
    assert!(text.contains(&format!("\"name\":\"{READER}\"")), "{text}");
}

#[test]
fn a_role_assignable_at_an_accounts_path_is_refused() {
    for scope in [
        "/subscriptions",
        "/Subscriptions/aaaaaaaa-0000-4000-8000-000000000001",
        "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/ops",
        "/providers/Microsoft.Management/managementGroups/contoso",
    ] {
        let mut role = role(READER, "Reader");
        role["assignableScopes"] = json!(["/", scope]);
        let message = refused(&export(&[role]));
        assert!(message.contains(scope), "{message}");
    }
    let mut role = role(READER, "Reader");
    role["assignableScopes"] = json!(["/providers/Microsoft.Capacity"]);
    assert_eq!(checked(&[role]).1.len(), 1);
}

#[test]
fn an_export_needs_a_date_and_the_version_with_conditions() {
    for date in [
        "",
        "2027-1-2",
        "2027-01-02T03:04:05Z",
        "02/01/2027",
        "2027-01-0x",
    ] {
        let mut export = export(&[role(READER, "Reader")]);
        export["exportedOn"] = json!(date);
        assert!(refused(&export).contains("not a date"), "{date}");
    }
    let mut export = export(&[role(READER, "Reader")]);
    export["apiVersion"] = json!("2022-04-01");
    assert!(refused(&export).contains("api-version 2022-04-01"));
    for bytes in [&b""[..], b"[]", b"{}"] {
        check_export(bytes).expect_err("the export is refused");
    }
}

#[test]
fn a_record_holds_one_role_per_line_in_the_order_of_the_guids() {
    let (header, roles) = checked(&[role(READER, "Reader"), role(OWNER, "Owner")]);
    let text = record(&header, &roles).expect("the record is written");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].starts_with(r#"{"exportedOn":"2027-01-02","#));
    assert!(lines[1].starts_with(&format!(r#"{{"name":"{OWNER}""#)));
    assert!(lines[2].starts_with(&format!(r#"{{"name":"{READER}""#)));
    assert_eq!(parse_record(&text).expect("the record is read"), roles);
    parse_record("").expect_err("a record without a header is refused");
}

/// A page with one role, in the form of Learn's pages.
fn page(name: &str, role_name: &str, actions: &[&str]) -> String {
    let role = json!({
        "assignableScopes": ["/"],
        "description": "A role.",
        "id": format!("/providers/Microsoft.Authorization/roleDefinitions/{name}"),
        "name": name,
        "permissions": [{"actions": actions, "notActions": [], "dataActions": [],
            "notDataActions": []}],
        "roleName": role_name,
        "roleType": "BuiltInRole",
        "type": "Microsoft.Authorization/roleDefinitions"
    });
    format!("# Roles\n\n```json\n{role:#}\n```\n\nText.\n")
}

/// The task, from its files to the record it writes. The report counts what changed since the
/// last record and what Learn says differently. The order of the actions isn't a difference.
#[test]
fn the_task_replaces_the_record_and_reports_the_differences() {
    let scratch = Scratch::new("xtask", "built-in-roles");
    let (export_file, learn, output) = (
        scratch.path("export.json"),
        scratch.path("learn"),
        scratch.path("record.jsonl"),
    );
    fs::create_dir_all(&learn).expect("the folder is made");
    fs::write(
        learn.join("general.md"),
        page(READER, "Reader", &["Microsoft.Support/*", "*/read"]).replace('\n', "\r\n")
            + &page(OWNER, "Owner", &["*"]),
    )
    .expect("the page is written");
    fs::write(learn.join("index.yml"), "```json\nnot a page\n```").expect("the file is written");
    let task = |roles: &[Value]| {
        fs::write(&export_file, export(roles).to_string()).expect("the export is written");
        run([
            export_file.clone().into_os_string(),
            "--learn".into(),
            learn.clone().into_os_string(),
            "--output".into(),
            output.clone().into_os_string(),
        ])
    };
    task(&[role(READER, "Reader")]).expect("the record is written");
    let previous = parse_record(&fs::read_to_string(&output).expect("the record is there"))
        .expect("the record is read");
    assert_eq!(previous, checked(&[role(READER, "Reader")]).1);

    // A refused export leaves the record as it was.
    task(&[role("reader", "Reader")]).expect_err("the export is refused");
    let kept = fs::read_to_string(&output).expect("the record is there");
    assert_eq!(parse_record(&kept).expect("the record is read"), previous);

    let (header, roles) = checked(&[role(OWNER, "Owner")]);
    let learn = learn_roles(&learn).expect("the pages are read");
    let text = report(&header, &roles, &previous, &learn);
    for expected in [
        "The record holds 1 built-in roles, exported on 2027-01-02",
        "Learn defines 2 roles.",
        &format!("Added to the record: 1\n  Owner ({OWNER})"),
        &format!("Removed from the record: 1\n  Reader ({READER})"),
        "Changed in the record: 0",
        &format!("On Learn but not in the export: 1\n  Reader ({READER})"),
        &format!("With other permissions on Learn: 1\n  Owner ({OWNER})"),
    ] {
        assert!(text.contains(expected), "{expected}\n{text}");
    }

    let (header, renamed) = checked(&[role(READER, "Reader of all")]);
    let text = report(&header, &renamed, &previous, &learn);
    assert!(text.contains(&format!(
        "Changed in the record: 1\n  Reader of all ({READER})"
    )));
    assert!(
        text.contains("With other permissions on Learn: 0"),
        "{text}"
    );
}

#[test]
fn a_folder_without_readable_roles_is_an_error() {
    let scratch = Scratch::new("xtask", "built-in-roles-learn");
    let folder = scratch.path("learn");
    let error = |folder: &Path| {
        learn_roles(folder)
            .expect_err("the folder is refused")
            .to_string()
    };
    assert!(error(&folder).contains("could not read"));
    fs::create_dir_all(&folder).expect("the folder is made");
    assert!(error(&folder).contains("defines a role"));
    fs::write(folder.join("general.md"), "```json\n{\"name\": 1}\n```\n")
        .expect("the page is written");
    assert!(error(&folder).contains("general.md: a role's JSON"));
}
