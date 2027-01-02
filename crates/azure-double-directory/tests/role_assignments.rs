//! Imports Azure role assignments with a tenant and checks what the store keeps: each one as
//! Resource Manager returns it (`Microsoft.Authorization` 2022-04-01), keyed by its `name`, and
//! with a principal, a role and a subscription that exist.

use std::fs;
use std::path::Path;

use azure_double_directory::{Collection, Directory, Resource};
use azure_double_provider::ManagementError;
use serde_json::{Map, Value, json};

const TENANT: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const SUBSCRIPTION: &str = "3f2b8c1e-5a47-4d0b-9c6e-2a8f71d4e905";
const OTHER_SUBSCRIPTION: &str = "784a16c7-f35a-4302-aea4-6f8c3619f42c";
const READER: &str = "acdd72a7-3385-48ef-bd42-f606fba81ae7";
const OWNER: &str = "8e3af657-a8ff-443c-a75c-2fe8c4bcb635";
const FIRST: &str = "0a1b2c3d-0000-4000-8000-000000000001";
const SECOND: &str = "0a1b2c3d-0000-4000-8000-000000000002";
/// The seed's user Riley Reader, its group Portal Readers, and its service principal and
/// application Contoso Portal Client.
const RILEY: &str = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
const READERS: &str = "26fc98ff-0d0a-4f30-9d4a-a3a0644f73d3";
const CLIENT: &str = "95e7707b-531a-48ac-a141-60a70f92a794";

fn is_role(name: &str) -> bool {
    [READER, OWNER].contains(&name)
}

/// The seed with two subscriptions and `assignments`.
fn with_assignments(assignments: Value) -> Map<String, Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/seed/contoso.json");
    let text = fs::read_to_string(path).expect("the seed is readable");
    let mut document: Map<String, Value> =
        serde_json::from_str(&text).expect("the seed is a JSON object");
    document.insert(
        "subscriptions".to_owned(),
        json!([{ "subscriptionId": SUBSCRIPTION }, { "subscriptionId": OTHER_SUBSCRIPTION }]),
    );
    document.insert("roleAssignments".to_owned(), assignments);
    document
}

fn in_subscription(path: &str) -> String {
    format!("/subscriptions/{SUBSCRIPTION}{path}")
}

fn role(name: &str) -> String {
    format!("/providers/Microsoft.Authorization/roleDefinitions/{name}")
}

fn assignment(name: &str, scope: &str, principal: &str) -> Value {
    json!({
        "name": name,
        "properties": {
            "roleDefinitionId": role(READER),
            "principalId": principal,
            "scope": scope,
        },
    })
}

fn directory(assignments: Value) -> Result<Directory, ManagementError> {
    let directory = Directory::new().with_roles(is_role);
    directory.import(&with_assignments(assignments), None)?;
    Ok(directory)
}

fn stored(directory: &Directory, name: &str) -> Resource {
    directory
        .tenant(TENANT)
        .expect("the tenant exists")
        .resource(Collection::RoleAssignments, name)
        .expect("the assignment exists")
        .clone()
}

/// An assignment that gives only what it must reads back with its `id`, `type` and
/// `principalType`, and with a null for each property without a value, as Resource Manager returns
/// it. What it reads back imports again unchanged.
#[test]
fn an_assignment_reads_back_as_resource_manager_returns_it() {
    let directory = directory(json!([assignment(
        &FIRST.to_uppercase(),
        &format!("/subscriptions/{}/", SUBSCRIPTION.to_uppercase()),
        &RILEY.to_uppercase(),
    )]))
    .expect("the document imports");
    let assignment = stored(&directory, FIRST);
    let expected = json!({
        "id": in_subscription(&format!("/providers/Microsoft.Authorization/roleAssignments/{FIRST}")),
        "name": FIRST,
        "type": "Microsoft.Authorization/roleAssignments",
        "properties": {
            "roleDefinitionId": in_subscription(&role(READER)),
            "principalId": RILEY,
            "principalType": "User",
            "scope": in_subscription(""),
            "condition": null,
            "conditionVersion": null,
            "createdOn": null,
            "updatedOn": null,
            "createdBy": null,
            "updatedBy": null,
            "delegatedManagedIdentityResourceId": null,
            "description": null,
        },
    });
    assert_eq!(assignment.id(), FIRST);
    assert_eq!(Value::Object(assignment.graph().clone()), expected);

    let document = directory.tenant(TENANT).expect("the tenant").document();
    assert_eq!(document["roleAssignments"], json!([expected]));
    let again = Directory::new().with_roles(is_role);
    let tenant = again.import(&document, None).expect("it imports again");
    assert_eq!(tenant.document(), document);
}

#[test]
fn every_property_is_kept() {
    let group = in_subscription("/resourceGroups/Harness-RG");
    let given = json!({
        "id": format!("{group}/providers/Microsoft.Authorization/roleAssignments/{FIRST}"),
        "name": FIRST,
        "type": "Microsoft.Authorization/roleAssignments",
        "properties": {
            "roleDefinitionId": in_subscription(&role(OWNER)),
            "principalId": CLIENT,
            "principalType": "ServicePrincipal",
            "scope": group,
            "condition": "@Resource[name] StringEquals 'x'",
            "conditionVersion": "2.0",
            "createdOn": "2026-01-31T09:30:00.1234567Z",
            "updatedOn": "2026-02-01T09:30:00Z",
            "createdBy": RILEY,
            "updatedBy": "",
            "delegatedManagedIdentityResourceId": null,
            "description": "The client owns the group.",
        },
    });
    let directory = directory(json!([given])).expect("the document imports");
    assert_eq!(
        Value::Object(stored(&directory, FIRST).graph().clone()),
        given
    );
}

#[test]
fn a_condition_without_a_version_has_the_one_version() {
    let mut given = assignment(FIRST, &in_subscription(""), RILEY);
    given["properties"]["condition"] = json!("@Resource[name] StringEquals 'x'");
    let directory = directory(json!([given])).expect("the document imports");
    assert_eq!(
        stored(&directory, FIRST).graph()["properties"]["conditionVersion"],
        "2.0"
    );
}

/// A role applies at the tenant's root, a subscription, a resource group or a resource. The role's
/// ID takes the form of the scope's subscription, or the tenant's at the root.
#[test]
fn each_kind_of_scope_and_principal_is_accepted() {
    let scopes = [
        "/".to_owned(),
        in_subscription(""),
        in_subscription("/resourceGroups/rg"),
        in_subscription("/resourceGroups/rg/providers/Microsoft.KeyVault/vaults/kv"),
        in_subscription("/resourceGroups/rg/providers/Microsoft.KeyVault/vaults/kv/secrets/s"),
    ];
    for scope in &scopes {
        for (principal, kind) in [
            (RILEY, "User"),
            (READERS, "Group"),
            (CLIENT, "ServicePrincipal"),
        ] {
            let directory = directory(json!([assignment(FIRST, scope, principal)]))
                .unwrap_or_else(|error| panic!("{scope}: {error}"));
            let stored = stored(&directory, FIRST);
            let properties = &stored.graph()["properties"];
            assert_eq!(properties["scope"], *scope);
            assert_eq!(properties["principalType"], kind);
            let expected = if scope == "/" {
                role(READER)
            } else {
                in_subscription(&role(READER))
            };
            assert_eq!(properties["roleDefinitionId"], expected, "{scope}");
        }
    }
}

/// A role's ID can name the scope's subscription, but no other one.
#[test]
fn a_role_of_another_subscription_is_refused() {
    let mut given = assignment(FIRST, &in_subscription(""), RILEY);
    given["properties"]["roleDefinitionId"] = json!(format!(
        "/subscriptions/{OTHER_SUBSCRIPTION}{}",
        role(READER)
    ));
    let error = directory(json!([given])).expect_err("the subscriptions differ");
    assert_eq!((error.status.as_u16(), error.code), (400, "InvalidInput"));
    assert!(
        error.message.starts_with(&format!(
            "roleAssignments[0].properties.roleDefinitionId names subscription {OTHER_SUBSCRIPTION}, but the scope is in {SUBSCRIPTION}."
        )),
        "{error}"
    );
}

/// At the root, a role's ID can name any subscription of the tenant, and no other one.
#[test]
fn a_role_at_the_root_names_a_subscription_of_the_tenant() {
    let at_root = |subscription: &str| {
        let mut given = assignment(FIRST, "/", RILEY);
        given["properties"]["roleDefinitionId"] =
            json!(format!("/subscriptions/{subscription}{}", role(READER)));
        directory(json!([given]))
    };
    for subscription in [SUBSCRIPTION, &OTHER_SUBSCRIPTION.to_uppercase()] {
        let directory = at_root(subscription).expect("the tenant has the subscription");
        let stored = stored(&directory, FIRST);
        assert_eq!(
            stored.graph()["properties"]["roleDefinitionId"],
            role(READER)
        );
    }
    for subscription in [FIRST, "not-a-guid"] {
        let error = at_root(subscription).expect_err("the tenant doesn't have the subscription");
        assert_eq!((error.status.as_u16(), error.code), (400, "InvalidInput"));
        assert!(
            error.message.starts_with(&format!(
                "roleAssignments[0].properties.roleDefinitionId names subscription {subscription}, which the tenant doesn't have."
            )),
            "{error}"
        );
    }
}

/// The same principal, role and scope make the same assignment, in any letter case. Any one of
/// them that differs makes another.
#[test]
fn one_assignment_gives_a_principal_a_role_at_a_scope() {
    let scope = in_subscription("/resourceGroups/rg");
    let error = directory(json!([
        assignment(FIRST, &scope, RILEY),
        assignment(SECOND, &in_subscription("/RESOURCEGROUPS/RG"), RILEY),
    ]))
    .expect_err("the second is the same");
    assert_eq!((error.status.as_u16(), error.code), (400, "InvalidInput"));
    assert!(
        error.message.contains("as roleAssignments[0] already does"),
        "{error}"
    );

    let mut owner = assignment(SECOND, &scope, RILEY);
    owner["properties"]["roleDefinitionId"] = json!(role(OWNER));
    for other in [
        owner,
        assignment(SECOND, &scope, READERS),
        assignment(SECOND, &in_subscription(""), RILEY),
    ] {
        directory(json!([assignment(FIRST, &scope, RILEY), other])).expect("they differ");
    }
}

#[test]
fn a_subscription_holds_5000_assignments() {
    let many = |count: usize, subscription: &str| {
        (0..count)
            .map(|index| {
                assignment(
                    &format!("{}-0000-4000-8000-{index:012}", &subscription[..8]),
                    &format!("/subscriptions/{subscription}/resourceGroups/rg{index}"),
                    RILEY,
                )
            })
            .collect::<Vec<_>>()
    };
    let mut assignments = many(5_000, SUBSCRIPTION);
    assignments.extend(many(1, OTHER_SUBSCRIPTION));
    directory(Value::from(assignments)).expect("each subscription is within its limit");

    let error = directory(Value::from(many(5_001, SUBSCRIPTION))).expect_err("one too many");
    assert!(
        error
            .message
            .starts_with("roleAssignments[5000] is more than the 5000 role assignments"),
        "{error}"
    );
}

/// A principal or a subscription stays while an assignment names it.
#[test]
fn what_an_assignment_names_cannot_be_deleted() {
    let directory = directory(json!([assignment(
        FIRST,
        &in_subscription("/resourceGroups/rg"),
        READERS,
    )]))
    .expect("the document imports");
    let version = |collection, id: &str| {
        let tenant = directory.tenant(TENANT).expect("the tenant exists");
        tenant
            .resource(collection, id)
            .expect("it exists")
            .version()
    };
    let delete = |collection, id: &str| {
        directory.delete_resource(TENANT, collection, id, Some(version(collection, id)))
    };
    for (collection, id, reference) in [
        (Collection::Groups, READERS, "gives it an Azure role"),
        (
            Collection::Subscriptions,
            SUBSCRIPTION,
            "is at a scope in it",
        ),
    ] {
        let error = delete(collection, id).expect_err("it is in use");
        assert_eq!((error.status.as_u16(), error.code), (409, "InUse"));
        assert!(
            error
                .message
                .contains(&format!("role assignment {FIRST} {reference}")),
            "{error}"
        );
    }
    delete(Collection::Subscriptions, OTHER_SUBSCRIPTION).expect("nothing is in it");
    delete(Collection::RoleAssignments, FIRST).expect("nothing names an assignment");
    delete(Collection::Subscriptions, SUBSCRIPTION).expect("nothing is in it any more");
}

/// An assignment's name can be the GUID of an object, even of its own principal. What names the
/// object doesn't name the assignment.
#[test]
fn an_assignment_named_as_its_principal_can_be_deleted() {
    let directory =
        directory(json!([assignment(RILEY, "/", RILEY)])).expect("the document imports");
    let version = stored(&directory, RILEY).version();
    directory
        .delete_resource(TENANT, Collection::RoleAssignments, RILEY, Some(version))
        .expect("nothing names an assignment");
}

/// A refused delete lists the first ten references and counts the others.
#[test]
fn a_refused_delete_lists_ten_references() {
    for (count, ending) in [
        (10, "gives it an Azure role. Remove"),
        (12, "gives it an Azure role; and 2 more. Remove"),
    ] {
        let assignments: Vec<Value> = (0..count)
            .map(|index| {
                let scope = in_subscription(&format!("/resourceGroups/rg{index}"));
                assignment(
                    &format!("0a1b2c3d-0000-4000-8000-{index:012}"),
                    &scope,
                    READERS,
                )
            })
            .collect();
        let directory = directory(json!(assignments)).expect("the document imports");
        let version = directory
            .tenant(TENANT)
            .expect("the tenant exists")
            .resource(Collection::Groups, READERS)
            .expect("the group exists")
            .version();
        let error = directory
            .delete_resource(TENANT, Collection::Groups, READERS, Some(version))
            .expect_err("it is in use");
        assert_eq!((error.status.as_u16(), error.code), (409, "InUse"));
        let listed = error.message.matches("gives it an Azure role").count();
        assert_eq!(listed, 10, "{error}");
        assert!(error.message.contains(ending), "{error}");
    }
}

#[test]
fn the_management_operations_set_one_assignment() {
    let directory = directory(json!([])).expect("the document imports");
    let collection = Collection::RoleAssignments;
    let given = assignment(FIRST, &in_subscription(""), RILEY);
    let created = directory
        .set_resource(
            TENANT,
            collection,
            &FIRST.to_uppercase(),
            given.as_object().expect("an object"),
            None,
        )
        .expect("a new assignment needs no version");
    assert_eq!(created.id(), FIRST);

    let mut changed = created.document().clone();
    changed["properties"]["description"] = json!("Reads everything.");
    let updated = directory
        .set_resource(TENANT, collection, FIRST, &changed, Some(created.version()))
        .expect("the version matches");
    assert_eq!(
        updated.graph()["properties"]["description"],
        "Reads everything."
    );

    let error = directory
        .set_resource(TENANT, collection, "reader", &Map::new(), None)
        .expect_err("a name is a GUID");
    assert_eq!(error.code, "InvalidInput");
}

/// A directory without a list of roles can't tell whether a role exists, so it takes none.
#[test]
fn a_directory_without_roles_takes_no_assignment() {
    let directory = Directory::new();
    directory
        .import(&with_assignments(json!([])), None)
        .expect("no assignment needs a role");
    let error = directory
        .set_resource(
            TENANT,
            Collection::RoleAssignments,
            FIRST,
            assignment(FIRST, "/", RILEY)
                .as_object()
                .expect("an object"),
            None,
        )
        .expect_err("the role is unknown");
    assert_eq!(
        error.message,
        "roleAssignments[0].properties.roleDefinitionId can't be checked, because this directory has no list of roles."
    );
}
