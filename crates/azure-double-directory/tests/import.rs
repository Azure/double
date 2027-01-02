//! Imports the offline harness seed, `tests/seed/contoso.json`, and checks what the identity
//! providers read back: the IDs the caller chose, sign-in names and passwords, the guest's home
//! tenant, nested group membership, the certificate key credential, app role assignments, and
//! delegated permission grants. Then imports each document in the shared corpus,
//! `tests/corpus.json`, checks that each bad one is refused with an error that says how to fix
//! it, and checks that writes are conditional.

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
    assert_eq!(counts, [1, 4, 4, 2, 3, 2, 1, 0, 0]);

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

/// A name that only the application's `identifierUris` holds finds the service principal with the
/// same `appId`, in any case.
#[test]
fn an_applications_identifier_uri_finds_its_service_principal() {
    let mut document = seed();
    document["servicePrincipals"][1]["servicePrincipalNames"] = json!([]);
    let tenant = Directory::new()
        .import(&document, None)
        .expect("the seed imports");
    assert_eq!(
        tenant
            .service_principal_by_name("HTTPS://monitor.azure.com")
            .map(Resource::id),
        Some(MONITOR_SP)
    );
    assert!(
        tenant
            .service_principal_by_name("https://vault.azure.net")
            .is_none()
    );
}

#[test]
fn users_and_groups_get_app_roles_and_one_user_consents() {
    let mut document = seed();
    document["appRoleAssignments"][0]["principalId"] = json!(ALEX);
    document["appRoleAssignments"][1]["principalId"] = json!(ADMINS);
    document["oauth2PermissionGrants"][0]["consentType"] = json!("Principal");
    document["oauth2PermissionGrants"][0]["principalId"] = json!(ALEX.to_uppercase());
    let directory = Directory::new();
    let tenant = directory.import(&document, None).expect("the seed imports");

    for (principal, kind, name) in [
        (ALEX, "User", "Alex Admin"),
        (ADMINS, "Group", "Portal Admins"),
    ] {
        let assignment = tenant
            .resources(Collection::AppRoleAssignments)
            .map(Resource::graph)
            .find(|assignment| assignment["principalId"] == principal)
            .unwrap_or_else(|| panic!("{name} has a role"));
        assert_eq!(assignment["principalType"], kind);
        assert_eq!(assignment["principalDisplayName"], name);
    }

    let grants = tenant.grants_for(CLIENT_SP);
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].graph()["consentType"], "Principal");
    assert_eq!(grants[0].graph()["principalId"], ALEX);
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
            format!("directoryObjects/{ALEX}"),
            format!("directoryObjects/{OPERATORS}")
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
    assert!(!tenant.verify_client_secret(
        "3c2d9b57-6f0e-4a1c-8f43-0d5b7c1e9a28",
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

/// The debug form of a tenant, its resources, and the directory never holds a password or a
/// client secret, so a log line or a failed assertion can't show one.
#[test]
fn debug_forms_leave_out_passwords_and_secrets() {
    let mut document = seed();
    document["applications"][0]["passwordCredentials"] = json!([{
        "keyId": "0b6f0c2e-4d0e-4c55-9f5a-3c1f3e0f6a11",
        "displayName": "harness",
        "secretText": "s3cret-value"
    }]);
    let directory = Directory::new();
    let tenant = directory.import(&document, None).expect("the seed imports");
    let riley = tenant.resource(Collection::Users, RILEY).expect("riley");
    assert_eq!(
        riley.document()["passwordProfile"]["password"],
        "Harness-Pass-1!"
    );
    assert_eq!(
        format!("{riley:?}"),
        format!(
            "Resource {{ id: \"{RILEY}\", version: {}, .. }}",
            riley.version()
        )
    );
    assert_eq!(
        format!("{tenant:?}"),
        format!(
            "Tenant {{ id: \"{TENANT}\", organization: 1, users: 4, groups: 4, applications: 2, servicePrincipals: 3, appRoleAssignments: 2, oauth2PermissionGrants: 1, subscriptions: 0, roleAssignments: 0, .. }}"
        )
    );
    let shown = format!("{directory:?}");
    for secret in ["Harness-Pass-1!", "s3cret-value"] {
        assert!(!shown.contains(secret), "{shown}");
    }
}

/// The corpus's roles: Reader alone.
fn is_role(name: &str) -> bool {
    name == "acdd72a7-3385-48ef-bd42-f606fba81ae7"
}

/// The shared corpus, `tests/corpus.json`: documents the directory accepts and refuses, each one
/// change to the seed. `azure-double directory check` reads the same corpus.
fn corpus() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus.json");
    let text = fs::read_to_string(path).expect("the corpus is readable");
    serde_json::from_str(&text).expect("the corpus is JSON")
}

/// The seed with one corpus case's change: its `value` at its JSON `pointer`, where `""` replaces
/// the whole document. A case without a pointer is the seed itself.
fn changed(case: &Value) -> Value {
    let mut document = Value::Object(seed());
    let Some(pointer) = case["pointer"].as_str() else {
        return document;
    };
    let value = case["value"].clone();
    if pointer.is_empty() {
        return value;
    }
    let (parent, last) = pointer.rsplit_once('/').expect("a pointer");
    match document
        .pointer_mut(parent)
        .unwrap_or_else(|| panic!("{pointer} exists"))
    {
        Value::Object(object) => {
            object.insert(last.to_owned(), value);
        }
        Value::Array(array) => {
            array[last.parse::<usize>().expect("an index")] = value;
        }
        _ => panic!("{pointer} names a container"),
    }
    document
}

#[test]
fn every_accepted_document_in_the_corpus_imports() {
    for case in corpus()["accepted"].as_array().expect("accepted cases") {
        let document = changed(case);
        let directory = Directory::new().with_roles(is_role);
        let tenant = directory
            .import(document.as_object().expect("an object"), None)
            .unwrap_or_else(|error| panic!("{}: {error}", case["case"]));
        assert_eq!(
            directory
                .tenant(tenant.id())
                .map(|stored| stored.id().to_owned()),
            Some(tenant.id().to_owned()),
            "{}",
            case["case"]
        );
    }
}

#[test]
fn a_bad_document_is_refused_with_the_fix() {
    for case in corpus()["refused"].as_array().expect("refused cases") {
        let pointer = &case["pointer"];
        let expected = case["starts"].as_str().expect("a message");
        let document = changed(case);
        let directory = Directory::new().with_roles(is_role);
        let error = directory
            .import(document.as_object().expect("an object"), None)
            .expect_err(&pointer.to_string());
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
