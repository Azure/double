use std::collections::BTreeSet;

use super::*;

/// Built-in roles that the scenarios of other services assign, with their GUIDs from Learn.
const KNOWN: [(&str, &str); 15] = [
    ("Owner", "8e3af657-a8ff-443c-a75c-2fe8c4bcb635"),
    ("Contributor", "b24988ac-6180-42a0-ab88-20f7382dd24c"),
    ("Reader", "acdd72a7-3385-48ef-bd42-f606fba81ae7"),
    (
        "User Access Administrator",
        "18d7d88d-d35e-4fb5-a5c3-7773c20a72d9",
    ),
    (
        "Role Based Access Control Administrator",
        "f58310d9-a9f6-439a-9e8d-f62e7b41a168",
    ),
    (
        "Key Vault Administrator",
        "00482a5a-887f-4fb3-b363-3b7fe8e74483",
    ),
    (
        "Key Vault Secrets Officer",
        "b86a8fe4-44ce-4948-aee5-eccb2c155cd7",
    ),
    (
        "Key Vault Secrets User",
        "4633458b-17de-408a-b874-0445c86b69e6",
    ),
    ("Key Vault Reader", "21090545-7ca7-4776-b22c-e363652d74d2"),
    (
        "Key Vault Data Access Administrator",
        "8b54135c-b56d-4d72-a534-26097cfdc8d8",
    ),
    (
        "App Configuration Data Owner",
        "5ae67dd6-50cb-40e7-96ff-dc2bfa4b606b",
    ),
    (
        "App Configuration Data Reader",
        "516239f1-63e1-4d78-a4de-a74fb236a071",
    ),
    (
        "Storage Blob Data Owner",
        "b7e6dc6d-f1e8-4753-8033-0f276bb0955b",
    ),
    (
        "Storage Blob Data Contributor",
        "ba92f5b4-2d11-453d-a403-e96b0029c9fe",
    ),
    (
        "Storage Blob Data Reader",
        "2a2b9908-6ea1-4ae2-8e65-a410df84e7d1",
    ),
];

/// `recorded` skips a line that isn't JSON, and `find` needs the name first in lowercase, so this
/// reads every line.
#[test]
fn each_recorded_line_is_a_built_in_role() {
    let mut names = BTreeSet::new();
    for line in lines() {
        let role: Value = serde_json::from_str(line).expect("the line is JSON");
        let name = role["name"].as_str().expect("a role has a name");
        assert_eq!(guid(name).as_deref(), Some(name));
        assert_eq!(role["type"], "BuiltInRole", "{name}");
        assert_eq!(find(name).as_ref(), Some(&role), "{name}");
        assert!(role["assignableScopes"].is_array(), "{name}");
        for field in ["createdBy", "updatedBy"] {
            assert_eq!(role.get(field), None, "{name}");
        }
        assert!(names.insert(name.to_owned()), "{name} is there twice");
    }
    assert_eq!(names.len(), recorded().count());
}

#[test]
fn the_record_holds_the_roles_that_services_document() {
    for (role_name, id) in KNOWN {
        let role = find(id).expect("the role is recorded");
        assert_eq!(role["roleName"], role_name);
    }
}

#[test]
fn a_condition_has_its_version_and_only_the_preview_shows_it() {
    let role = find("8b54135c-b56d-4d72-a534-26097cfdc8d8").expect("the role is recorded");
    let shown = |conditions| {
        describe(role.clone(), Scope::Tenant, conditions)["properties"]["permissions"][0].clone()
    };
    assert_eq!(shown(true)["conditionVersion"], "2.0");
    assert_ne!(shown(true).get("condition"), None);
    assert_eq!(shown(false).get("conditionVersion"), None);
    assert_eq!(shown(false).get("condition"), None);
}

#[test]
fn a_filter_is_one_comparison_of_a_name_or_a_type() {
    let name = |name: &str| Some(Filter::Name(name.to_owned()));
    let kind = |kind: &str| Some(Filter::Type(kind.to_owned()));
    for (text, expected) in [
        ("roleName eq 'Reader'", name("Reader")),
        ("ROLENAME EQ 'reader'", name("reader")),
        (
            "roleName  eq   'Key Vault Reader'",
            name("Key Vault Reader"),
        ),
        ("type eq 'BuiltInRole'", kind("BuiltInRole")),
        ("Type eq 'customrole'", kind("customrole")),
        ("type eq 'Other'", None),
        ("type eq ''", None),
        ("roleName eq ''", None),
        ("roleName eq '", None),
        ("roleName eq Reader", None),
        ("roleName eq \"Reader\"", None),
        ("roleName eq'Reader'", None),
        ("roleName eq 'Rea''der'", None),
        ("roleName ne 'Reader'", None),
        ("roleName eq 'Reader' and type eq 'BuiltInRole'", None),
        ("atScopeAndBelow()", None),
        ("roleName", None),
        ("roleName eq", None),
    ] {
        assert_eq!(Filter::parse(text), expected, "{text}");
    }
}

#[test]
fn a_guid_is_read_in_each_form_azure_reads() {
    let reader = "acdd72a7-3385-48ef-bd42-f606fba81ae7";
    for text in [
        reader,
        "ACDD72A7-3385-48EF-BD42-F606FBA81AE7",
        "acdd72a7338548efbd42f606fba81ae7",
        "{acdd72a7-3385-48ef-bd42-f606fba81ae7}",
        "(acdd72a7-3385-48ef-bd42-f606fba81ae7)",
    ] {
        assert_eq!(guid(text).as_deref(), Some(reader), "{text}");
    }
    for text in [
        "",
        "reader",
        "{}",
        "{acdd72a7-3385-48ef-bd42-f606fba81ae7",
        "{acdd72a7-3385-48ef-bd42-f606fba81ae7)",
        "acdd72a7-3385-48ef-bd42-f606fba81ae",
        "gcdd72a7338548efbd42f606fba81ae7",
        // 32 bytes whose eighth byte is inside a character.
        "acdd72aé338548efbd42f606fba81ae",
    ] {
        assert_eq!(guid(text), None, "{text}");
    }
}

/// The specification of these operations isn't Resource Manager's spec pin, so a route that named
/// one would count towards the wrong coverage.
#[test]
fn no_route_names_an_operation() {
    for route in RoleRoute::routes() {
        assert_eq!(route.operation, None);
    }
}
