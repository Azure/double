//! Imports the offline harness seed, `tests/seed/contoso.json`, and checks what the identity
//! providers read back: the IDs the caller chose, sign-in names and passwords, the guest's home
//! tenant, nested group membership, the certificate key credential, app role assignments, and
//! delegated permission grants. Then checks that a bad document is refused with an error that
//! says how to fix it, and that writes are conditional.

use std::fs;
use std::path::Path;

use azure_double_directory::{Collection, Directory, Resource};
use serde_json::{Map, Value, json};

const TENANT: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const ALEX: &str = "4d743db0-1f43-4957-a6f2-97959524a0d9";
const NORA: &str = "d812a5cc-e55c-4c24-8182-de5ed43b6b9b";
const RILEY: &str = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
const GINA: &str = "1998e93e-4baa-4034-8942-e2fa1562aece";
const ADMINS: &str = "7c5f1bf7-8021-4327-b7fa-3e9bb7f71241";
const OPERATORS: &str = "9caa7b50-ff88-4143-8b22-fb01d9f08078";
const READERS: &str = "26fc98ff-0d0a-4f30-9d4a-a3a0644f73d3";
const ANNOUNCE: &str = "788c1b58-5d7e-41e2-bfbd-41d6d37d9cd1";
const CLIENT_APP_ID: &str = "b3c8a1a1-2c5b-48a4-9964-acb43a12405f";
const CLIENT_SP: &str = "95e7707b-531a-48ac-a141-60a70f92a794";
const MONITOR_SP: &str = "7d497daa-d4a9-4760-a872-e15d04c01698";
const GRAPH_SP: &str = "2126ea8b-0ada-4b44-ae96-2977bc0cf1ab";
/// `openssl x509 -in tests/seed/contoso-portal-client.pem -noout -fingerprint -sha1`.
const THUMBPRINT: &str = "C8BD8E0E0F3219AF3AD61EACBF8436B27582A24C";

fn seed() -> Map<String, Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/seed/contoso.json");
    let text = fs::read_to_string(path).expect("the seed is readable");
    serde_json::from_str(&text).expect("the seed is a JSON object")
}

fn imported() -> Directory {
    let directory = Directory::new();
    directory.import(&seed(), None).expect("the seed imports");
    directory
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02X}").expect("writing to a String succeeds");
        text
    })
}

/// The seed's acceptance table, "What the seed must make true", read through the store's own API:
/// the facts each Graph read in that table depends on.
#[test]
fn what_the_seed_must_make_true() {
    let directory = imported();
    let tenant = directory.tenant(TENANT).expect("the tenant exists");

    // POST /users/{nora}/checkMemberGroups for Portal Admins: transitive, through Portal Operators.
    assert!(tenant.transitive_groups(NORA).contains(ADMINS));
    // POST /directoryObjects/{riley}/checkMemberGroups for the same group: not a member. Riley is
    // in the distribution group that shares its name, not in the security group.
    assert!(!tenant.transitive_groups(RILEY).contains(ADMINS));
    assert!(tenant.transitive_groups(RILEY).contains(ANNOUNCE));

    // GET /groups?$filter=displayName eq 'Portal Admins' or mailNickname eq 'Portal Admins':
    // two groups, one security-enabled and one not.
    let mut admins: Vec<(&str, &Value)> = tenant
        .resources(Collection::Groups)
        .filter(|group| {
            group.graph()["displayName"] == "Portal Admins"
                || group.graph()["mailNickname"] == "Portal Admins"
        })
        .map(|group| (group.id(), &group.graph()["securityEnabled"]))
        .collect();
    admins.sort_unstable_by_key(|(id, _)| *id);
    assert_eq!(admins, [(ANNOUNCE, &json!(false)), (ADMINS, &json!(true))]);

    // GET /users?$filter=userPrincipalName eq 'riley.reader@contoso.example': one Member.
    let riley = tenant
        .user_by_principal_name("riley.reader@contoso.example")
        .expect("Riley signs in by name");
    assert_eq!(riley.id(), RILEY);
    assert_eq!(riley.graph()["userType"], "Member");
    assert_eq!(tenant.user(RILEY).map(Resource::id), Some(RILEY));

    // GET /users/00000000-0000-0000-0000-000000000000: no such user.
    assert!(
        tenant
            .user("00000000-0000-0000-0000-000000000000")
            .is_none()
    );
}

/// The sign-in authority refuses a redirect URI the application didn't register, so the import
/// keeps the application's `web`, `spa`, and `publicClient` redirect URIs exactly as the Graph
/// application resource holds them, in order.
#[test]
fn applications_keep_every_registered_redirect_uri() {
    let mut document = seed();
    let client = document["applications"]
        .as_array_mut()
        .and_then(|applications| applications.first_mut())
        .and_then(Value::as_object_mut)
        .expect("the seed has the client application");
    client.insert(
        "spa".to_owned(),
        json!({ "redirectUris": ["http://localhost:5381/spa"] }),
    );
    client.insert(
        "publicClient".to_owned(),
        json!({ "redirectUris": ["http://localhost", "ms-appx-web://microsoft.aad.brokerplugin/b3c8a1a1-2c5b-48a4-9964-acb43a12405f"] }),
    );
    let registered = client.clone();
    let directory = Directory::new();
    let tenant = directory
        .import(&document, None)
        .expect("the document imports");
    let application = tenant
        .application_by_app_id(CLIENT_APP_ID)
        .expect("the client application exists");
    assert_eq!(
        application.graph()["web"]["redirectUris"],
        json!([
            "http://localhost:5381/signin-oidc",
            "http://localhost:5381/signout-callback-oidc",
            "http://localhost:5382/signin-oidc",
            "http://localhost:5382/signout-callback-oidc",
        ])
    );
    assert_eq!(
        application.graph()["spa"]["redirectUris"],
        json!(["http://localhost:5381/spa"])
    );
    assert_eq!(
        application.graph()["publicClient"]["redirectUris"],
        json!([
            "http://localhost",
            "ms-appx-web://microsoft.aad.brokerplugin/b3c8a1a1-2c5b-48a4-9964-acb43a12405f",
        ])
    );
    for key in ["web", "spa", "publicClient"] {
        assert_eq!(application.document()[key], registered[key], "{key}");
    }
}

#[test]
fn the_seed_imports_with_the_ids_the_caller_chose() {
    let directory = imported();
    let tenant = directory.tenant(TENANT).expect("the tenant exists");
    assert_eq!(tenant.id(), TENANT);
    let found = directory
        .tenant_by_domain("CONTOSO.example")
        .expect("the verified domain finds the tenant");
    assert_eq!(found.id(), TENANT);
    assert!(directory.tenant_by_domain("fabrikam.example").is_none());

    let counts: Vec<usize> = Collection::ALL
        .iter()
        .map(|collection| tenant.resources(*collection).count())
        .collect();
    assert_eq!(counts, [1, 4, 4, 2, 3, 2, 1]);

    let riley = tenant
        .user_by_principal_name("Riley.Reader@contoso.example")
        .expect("sign-in names match without case");
    assert_eq!(riley.id(), RILEY);
    assert_eq!(riley.graph()["userType"], "Member");
    for user in [ALEX, NORA, RILEY, GINA] {
        assert_eq!(tenant.password(user), Some("Harness-Pass-1!"), "{user}");
    }
    assert_eq!(
        tenant.home_tenant(GINA),
        Some("4fc8c90c-5fff-4a5f-bb43-44502e5c179a")
    );
    assert_eq!(tenant.home_tenant(RILEY), None);
    let gina = tenant
        .resource(Collection::Users, GINA)
        .expect("the guest exists");
    assert_eq!(
        gina.graph()["userPrincipalName"],
        "gina.guest_fabrikam.example#EXT#@contoso.example"
    );
    assert_eq!(gina.graph()["mail"], "gina.guest@fabrikam.example");
    assert_eq!(gina.graph()["userType"], "Guest");
    // Graph never returns a password, and the annotation is Azure Double's, not Graph's.
    assert_eq!(
        gina.graph()["passwordProfile"],
        json!({ "forceChangePasswordNextSignIn": false })
    );
    assert!(!gina.graph().contains_key("@azureDouble.homeTenantId"));
}

#[test]
fn groups_keep_their_flags_and_nest() {
    let tenant = imported().tenant(TENANT).expect("the tenant exists");
    let named: Vec<(String, bool)> = tenant
        .resources(Collection::Groups)
        .filter(|group| group.graph()["displayName"] == "Portal Admins")
        .map(|group| {
            (
                group.id().to_owned(),
                group.graph()["securityEnabled"]
                    .as_bool()
                    .expect("a Boolean"),
            )
        })
        .collect();
    assert_eq!(
        named,
        [(ANNOUNCE.to_owned(), false), (ADMINS.to_owned(), true)]
    );
    assert_eq!(tenant.members(ADMINS), [ALEX, OPERATORS]);
    assert!(
        !tenant
            .resource(Collection::Groups, ADMINS)
            .expect("the group exists")
            .graph()
            .contains_key("members@odata.bind")
    );

    let nora: Vec<&str> = tenant.transitive_groups(NORA).into_iter().collect();
    assert_eq!(nora, [ADMINS, OPERATORS]);
    let riley: Vec<&str> = tenant.transitive_groups(RILEY).into_iter().collect();
    assert_eq!(riley, [READERS, ANNOUNCE]);
    assert!(
        tenant
            .transitive_groups("00000000-0000-0000-0000-000000000000")
            .is_empty()
    );
}

#[test]
fn the_certificate_becomes_a_graph_key_credential() {
    let tenant = imported().tenant(TENANT).expect("the tenant exists");
    let credentials = tenant.key_credentials(CLIENT_APP_ID);
    assert_eq!(credentials.len(), 1);
    let credential = &credentials[0];
    assert_eq!(credential.key_id, "f09c44aa-8f30-4729-b4f2-e3016ecda18f");
    assert_eq!(credential.usage, "Verify");
    assert_eq!(hex(&credential.sha1_thumbprint), THUMBPRINT);

    let application = tenant
        .application_by_app_id(CLIENT_APP_ID)
        .expect("the application exists");
    let stored = &application.graph()["keyCredentials"][0];
    // Graph's key is the certificate's bytes in base64, and customKeyIdentifier defaults to the
    // thumbprint's bytes in base64.
    let key = stored["key"].as_str().expect("the key is text");
    assert!(!key.contains("BEGIN"), "{key}");
    assert!(key.starts_with("MII"), "{key}");
    assert_eq!(
        stored["customKeyIdentifier"],
        "yL2ODg8yGa861h6sv4Q2snWCokw="
    );
    assert_eq!(
        application.graph()["web"]["redirectUris"][3],
        "http://localhost:5382/signout-callback-oidc"
    );

    // The same certificate as base64 DER gives the same credential.
    let mut document = seed();
    document["applications"][0]["keyCredentials"][0]["key"] = json!(key);
    let directory = Directory::new();
    let again = directory
        .import(&document, None)
        .expect("base64 DER imports");
    assert_eq!(again.key_credentials(CLIENT_APP_ID), credentials);
}

#[test]
fn assignments_grants_and_names_resolve() {
    let tenant = imported().tenant(TENANT).expect("the tenant exists");
    let roles: Vec<&Value> = tenant
        .app_role_assignments_for(CLIENT_SP, GRAPH_SP)
        .iter()
        .map(|assignment| &assignment.graph()["appRoleId"])
        .collect();
    assert_eq!(
        roles,
        [
            "98830695-27a2-44f7-8c18-0c3ebc9698f6",
            "df021288-bdef-4463-88db-98f22de89214"
        ]
    );
    let assignment = tenant.app_role_assignments_for(CLIENT_SP, GRAPH_SP)[0];
    assert_eq!(assignment.graph()["principalType"], "ServicePrincipal");
    assert_eq!(
        assignment.graph()["principalDisplayName"],
        "Contoso Portal Client"
    );
    assert_eq!(assignment.graph()["resourceDisplayName"], "Microsoft Graph");
    assert_eq!(
        tenant.app_role_assignments_for(CLIENT_SP, MONITOR_SP).len(),
        0
    );

    let grants = tenant.grants_for(CLIENT_SP);
    assert_eq!(grants.len(), 1);
    assert_eq!(
        grants[0].graph()["scope"],
        "openid profile offline_access User.Read"
    );

    let monitor = tenant
        .service_principal_by_name("https://monitor.azure.com")
        .expect("the identifier URI finds the resource");
    assert_eq!(monitor.id(), MONITOR_SP);
    let graph = tenant
        .service_principal_by_name("00000003-0000-0000-c000-000000000000")
        .expect("the app ID finds the resource");
    assert_eq!(graph.id(), GRAPH_SP);
    assert_eq!(
        tenant
            .service_principal_by_app_id(CLIENT_APP_ID)
            .map(Resource::id),
        Some(CLIENT_SP)
    );
}

#[test]
fn a_tenant_reads_back_as_a_document_that_imports_the_same() {
    let tenant = imported().tenant(TENANT).expect("the tenant exists");
    let document = tenant.document();
    let copy = Directory::new();
    let again = copy.import(&document, None).expect("the export imports");
    assert_eq!(again.document(), document);
    let gina = document["users"]
        .as_array()
        .expect("users")
        .iter()
        .find(|user| user["id"] == GINA)
        .expect("the guest is exported");
    assert_eq!(gina["passwordProfile"]["password"], "Harness-Pass-1!");
    assert_eq!(
        gina["@azureDouble.homeTenantId"],
        "4fc8c90c-5fff-4a5f-bb43-44502e5c179a"
    );
    let admins = document["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .find(|group| group["id"] == ADMINS)
        .expect("the group is exported");
    assert_eq!(
        admins["members@odata.bind"],
        json!([
            format!("https://graph.microsoft.com/v1.0/directoryObjects/{ALEX}"),
            format!("https://graph.microsoft.com/v1.0/directoryObjects/{OPERATORS}")
        ])
    );
}

#[test]
fn client_secrets_are_kept_for_checks_and_never_shown() {
    let mut document = seed();
    document["applications"][0]["passwordCredentials"] = json!([{
        "keyId": "0b6f0c2e-4d0e-4c55-9f5a-3c1f3e0f6a11",
        "displayName": "harness",
        "secretText": "s3cret-value"
    }]);
    let directory = Directory::new();
    let tenant = directory.import(&document, None).expect("the seed imports");
    assert!(tenant.verify_client_secret(CLIENT_APP_ID, "s3cret-value", None));
    assert!(!tenant.verify_client_secret(CLIENT_APP_ID, "s3cret-valuE", None));
    assert!(!tenant.verify_client_secret(
        "650ef964-8c46-4452-9e25-d56b91f7955d",
        "s3cret-value",
        None
    ));
    let shown = &tenant
        .application_by_app_id(CLIENT_APP_ID)
        .expect("the application exists")
        .graph()["passwordCredentials"][0];
    assert_eq!(shown["hint"], "s3c");
    assert!(shown.get("secretText").is_none(), "{shown}");
}

/// Each change to the seed, and the start of the message that refuses it.
fn refusals() -> Vec<(&'static str, Value, &'static str)> {
    vec![
        (
            "/tenants",
            json!({ "users": [] }),
            "The document needs an 'organization' object",
        ),
        (
            "/extra",
            json!(true),
            "The document has 'extra', which isn't a collection Azure Double imports. A tenant document has organization, users, groups, applications, servicePrincipals, appRoleAssignments, and oauth2PermissionGrants.",
        ),
        (
            "/users/0/id",
            json!("alex"),
            "users[0].id is \"alex\", which isn't a GUID. Write it as 32 hexadecimal digits in the form 00000000-0000-0000-0000-000000000000.",
        ),
        (
            "/users/1/id",
            json!(ALEX),
            "users[1].id is 4d743db0-1f43-4957-a6f2-97959524a0d9, which users[0] already has. Every user, group, application, and service principal needs its own id.",
        ),
        (
            "/users/1/userPrincipalName",
            json!("ALEX.admin@contoso.example"),
            "users[1].userPrincipalName is \"ALEX.admin@contoso.example\", which users[0] already has (sign-in names ignore case).",
        ),
        (
            "/users/0/@azureDouble.homeTenantId",
            json!("4fc8c90c-5fff-4a5f-bb43-44502e5c179a"),
            "users[0] has @azureDouble.homeTenantId, but its userType is \"Member\". Only a guest has a home tenant: set \"userType\": \"Guest\", or remove the annotation.",
        ),
        (
            "/groups/1/members@odata.bind/0",
            json!("https://graph.microsoft.com/v1.0/users/00000000-0000-0000-0000-000000000000"),
            "groups[1].members@odata.bind[0] names 00000000-0000-0000-0000-000000000000, which isn't a user in the document.",
        ),
        (
            "/groups/1/members@odata.bind/0",
            json!("nora"),
            "groups[1].members@odata.bind[0] is \"nora\", which isn't a member URL. Write each member as https://graph.microsoft.com/v1.0/directoryObjects/{id}.",
        ),
        (
            "/applications/0/keyCredentials/0/key",
            json!("-----BEGIN PRIVATE KEY-----\nMIIB\n-----END PRIVATE KEY-----\n"),
            "applications[0].keyCredentials[0].key holds a private key. Give the public certificate only, and keep the private key with the client.",
        ),
        (
            "/applications/0/keyCredentials/0/key",
            json!("bm90IGEgY2VydGlmaWNhdGU="),
            "applications[0].keyCredentials[0].key isn't an X.509 certificate. Give the public certificate as PEM text (-----BEGIN CERTIFICATE-----) or as its DER bytes in base64.",
        ),
        (
            "/appRoleAssignments/0/appRoleId",
            json!("11111111-1111-1111-1111-111111111111"),
            "appRoleAssignments[0].appRoleId is 11111111-1111-1111-1111-111111111111, which isn't in the appRoles of service principal 2126ea8b-0ada-4b44-ae96-2977bc0cf1ab (Microsoft Graph).",
        ),
        (
            "/oauth2PermissionGrants/0/consentType",
            json!("Principal"),
            "oauth2PermissionGrants[0] has consentType \"Principal\", so it needs principalId: the id of the user who consented.",
        ),
    ]
}

#[test]
fn a_bad_document_is_refused_with_the_fix() {
    for (pointer, value, expected) in refusals() {
        let mut document = Value::Object(seed());
        if pointer == "/tenants" {
            document = value;
        } else {
            let (parent, last) = pointer.rsplit_once('/').expect("a pointer");
            let target = document
                .pointer_mut(if parent.is_empty() { "" } else { parent })
                .unwrap_or_else(|| panic!("{pointer} exists"));
            match target {
                Value::Object(object) => {
                    object.insert(last.to_owned(), value);
                }
                Value::Array(array) => {
                    array[last.parse::<usize>().expect("an index")] = value;
                }
                _ => panic!("{pointer} names a container"),
            }
        }
        let directory = Directory::new();
        let error = directory
            .import(document.as_object().expect("an object"), None)
            .expect_err(pointer);
        assert_eq!(
            (error.status.as_u16(), error.code),
            (400, "InvalidInput"),
            "{pointer}: {error}"
        );
        assert!(
            error.message.starts_with(expected),
            "{pointer}:\n  got {}\n want {expected}",
            error.message
        );
        assert!(directory.tenant(TENANT).is_none(), "{pointer}");
    }
}

#[test]
fn writes_need_the_version_they_change() {
    let directory = Directory::new();
    let first = directory.import(&seed(), None).expect("the seed imports");
    let version = directory.version(TENANT).expect("the tenant has a version");

    let error = directory.import(&seed(), None).expect_err("it exists");
    assert_eq!(
        (error.status.as_u16(), error.code),
        (428, "VersionRequired")
    );
    let error = directory
        .import(&seed(), Some(version + 1))
        .expect_err("stale");
    assert_eq!(
        (error.status.as_u16(), error.code),
        (412, "PreconditionFailed")
    );

    // Replacing the tenant keeps the version of every resource that didn't change.
    let mut changed = seed();
    changed["users"][0]["displayName"] = json!("Alex A. Admin");
    let second = directory
        .import(&changed, Some(version))
        .expect("the version matches");
    let alex = |tenant: &azure_double_directory::Tenant| {
        tenant
            .resource(Collection::Users, ALEX)
            .expect("alex")
            .version()
    };
    let nora = |tenant: &azure_double_directory::Tenant| {
        tenant
            .resource(Collection::Users, NORA)
            .expect("nora")
            .version()
    };
    assert_ne!(alex(&first), alex(&second));
    assert_eq!(nora(&first), nora(&second));

    // One resource changes only from its own version.
    let operators = second
        .resource(Collection::Groups, OPERATORS)
        .expect("the group exists");
    let mut group = operators.document().clone();
    group["members@odata.bind"] = json!([
        format!("https://graph.microsoft.com/v1.0/users/{NORA}"),
        format!("https://graph.microsoft.com/v1.0/users/{RILEY}")
    ]);
    let stale = directory
        .set_resource(
            TENANT,
            Collection::Groups,
            OPERATORS,
            &group,
            Some(operators.version() + 99),
        )
        .expect_err("stale");
    assert_eq!(stale.code, "PreconditionFailed");
    let updated = directory
        .set_resource(
            TENANT,
            Collection::Groups,
            OPERATORS,
            &group,
            Some(operators.version()),
        )
        .expect("the version matches");
    assert_ne!(updated.version(), operators.version());
    let tenant = directory.tenant(TENANT).expect("the tenant exists");
    assert!(tenant.transitive_groups(RILEY).contains(ADMINS));

    // A resource that others refer to can't be deleted until they stop.
    let riley = tenant.resource(Collection::Users, RILEY).expect("riley");
    let error = directory
        .delete_resource(TENANT, Collection::Users, RILEY, Some(riley.version()))
        .expect_err("riley is a member");
    assert_eq!((error.status.as_u16(), error.code), (409, "InUse"));
    assert!(
        error.message.contains("Portal Operators"),
        "{}",
        error.message
    );
}
