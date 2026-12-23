//! Runs `azure-double start` with and without `--service` and reads what the registry reports:
//! the running services in `GET /api/status` and `GET /api/management/service`, the answers for a
//! service that was not started, and the refusal of a plan before any listener binds.

use crate::support::authority;
use crate::support::child;
use crate::support::instance;
use crate::support::support_tickets;
use crate::support::unseeded;
use std::ffi::OsStr;
use std::net::TcpListener;
use std::process::Stdio;

use azure_double_ambient::{ServiceClock, Space};
use azure_double_provider::registry::{CLOCK, Handles, MANIFESTS, Registry, SPACE};
use azure_double_provider::resources::{RESOURCES, Resources};
use child::{Child, HANG_LIMIT};
use instance::{Instance, send};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

/// The locations of `vaults` in the recorded Providers - Get answer that Key Vault's
/// declaration cites, in its order.
const VAULT_LOCATIONS: &str = "North Central US, East US, North Europe, West Europe, East Asia, \
    Southeast Asia, East US 2, Central US, South Central US, West US, Japan East, Japan West, \
    Australia East, Australia Southeast, Brazil South, Central India, South India, West India, \
    Canada Central, Canada East, UK South, UK West, West Central US, West US 2, East US 2 EUAP, \
    Central US EUAP, Korea Central, Korea South, France Central, France South, Australia Central, \
    Australia Central 2, UAE Central, UAE North, South Africa North, South Africa West, \
    Switzerland North, Switzerland West, Germany North, Germany West Central, Norway East, \
    Norway West, Brazil Southeast, West US 3, Jio India Central, Jio India West, Sweden Central, \
    Qatar Central, Poland Central, Malaysia South, Taiwan North, Italy North, Israel Central, \
    Mexico Central, Spain Central, New Zealand North, Malaysia West, Indonesia Central, \
    Chile Central, Israel Northwest, Austria East, Belgium Central, Denmark East, \
    India South Central";

/// Key Vault declares its Resource Manager manifest, and the platform exposes it through the
/// handles, with the api-version its vault routes serve.
#[test]
fn key_vaults_manifest_starts_with_the_vault_type() {
    let running = Registry::new(vec![
        azure_double_directory::declaration(),
        azure_double_arm::declaration(),
        azure_double_keyvault::declaration(),
    ])
    .start(
        &["key-vault"],
        Handles::new()
            .with(&CLOCK, ServiceClock::new())
            .with(&RESOURCES, Resources::default())
            .with(&SPACE, Space::default()),
    )
    .expect("Key Vault's manifest agrees with its routes");

    let manifests = running
        .handles()
        .get(&MANIFESTS)
        .expect("the platform supplies the manifests");
    let listed = manifests.list();
    let [manifest] = listed.as_slice() else {
        panic!("one manifest: {listed:?}");
    };
    assert_eq!(manifest.namespace, "Microsoft.KeyVault");
    assert_eq!(manifest.default_resource, None);
    let [vaults] = manifest.resource_types else {
        panic!("one resource type: {manifest:?}");
    };
    assert_eq!(vaults.name, "vaults");
    assert_eq!(vaults.locations.join(", "), VAULT_LOCATIONS);
    assert_eq!(vaults.capabilities, "SupportsTags, SupportsLocation");
    assert_eq!(
        manifests.api_versions("Microsoft.KeyVault", "vaults"),
        ["2026-05-15"]
    );
}

/// The test provider's manifest declares `Microsoft.Support`, which no product service does.
#[test]
fn the_support_test_providers_manifest_declares_microsoft_support() {
    let running = Registry::new(vec![
        azure_double_directory::declaration(),
        azure_double_arm::declaration(),
        support_tickets::declaration(),
    ])
    .start(
        &["support"],
        Handles::new()
            .with(&CLOCK, ServiceClock::new())
            .with(&RESOURCES, Resources::default())
            .with(&SPACE, Space::default()),
    )
    .expect("the manifest agrees with the routes");

    let manifests = running
        .handles()
        .get(&MANIFESTS)
        .expect("the platform supplies the manifests");
    let listed = manifests.list();
    let [manifest] = listed.as_slice() else {
        panic!("one manifest: {listed:?}");
    };
    assert_eq!(manifest.namespace, "Microsoft.Support");
    let [tickets] = manifest.resource_types else {
        panic!("one resource type: {manifest:?}");
    };
    assert_eq!(tickets.name, "supportTickets");
    assert_eq!(
        manifests.api_versions("Microsoft.Support", "supportTickets"),
        ["2024-04-01"]
    );
}

/// The test executable serves a `Microsoft.Support` write behind Resource Manager's checks, so a
/// test can see what Resource Manager refuses before the provider answers.
#[test]
fn the_test_executable_guards_a_support_ticket_write_with_resource_managers_checks() {
    const TENANT: &str = "11111111-1111-4111-8111-111111111111";
    const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
    const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
    const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    let server = Instance::start(
        env!("CARGO_BIN_EXE_azure-double-with-support-provider"),
        &[],
    );
    server.run_json(&["time", "stop"]);
    server.run_json(&["time", "set", "--instant", "2030-01-02T03:04:05Z"]);
    let secret = authority::random();
    let tenant = json!({
        "organization": {"id": TENANT},
        "applications": [{"id": CLIENT, "appId": CLIENT,
            "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                "secretText": secret, "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z"}]}],
        "servicePrincipals": [{"id": "77777777-7777-4777-8777-777777777777", "appId": CLIENT},
            {"id": "88888888-8888-4888-8888-888888888888", "appId": ARM_APP,
                "servicePrincipalNames": [ARM_APP, "https://management.azure.com/",
                    "https://management.azure.com"]}],
        "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First",
            "state": "Enabled"}]
    });
    let imported = authority::send(
        server.endpoint("portal"),
        "POST",
        "/api/management/tenants",
        &json!({"document": tenant}).to_string(),
        &[],
    );
    assert_eq!(imported.status, 200, "{}", imported.body);
    let issued = authority::send(
        server.endpoint("authority"),
        "POST",
        &format!("/{TENANT}/oauth2/v2.0/token"),
        &authority::form(&[
            ("grant_type", "client_credentials"),
            ("client_id", CLIENT),
            ("client_secret", &secret),
            ("scope", "https://management.azure.com/.default"),
        ]),
        &[],
    );
    assert_eq!(issued.status, 200, "{}", issued.body);
    let bearer = format!(
        "Bearer {}",
        issued.json()["access_token"].as_str().expect("a token")
    );
    let id =
        format!("/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Support/supportTickets/ticket");
    let put = |version: &str, headers: &[(&str, &str)]| {
        authority::send(
            server.endpoint("resourceManager"),
            "PUT",
            &format!("{id}?api-version={version}"),
            "{}",
            headers,
        )
    };
    let signed_in = [("Authorization", bearer.as_str())];

    let anonymous = put("2024-04-01", &[]);
    assert_eq!(anonymous.status, 401, "{}", anonymous.body);
    let unsupported = put("2020-04-01", &signed_in);
    assert_eq!(unsupported.status, 400, "{}", unsupported.body);
    assert_eq!(unsupported.json()["error"]["code"], "UnsupportedApiVersion");
    let admitted = put("2024-04-01", &signed_in);
    assert_eq!(admitted.status, 200, "{}", admitted.body);
    assert_eq!(
        admitted.json(),
        json!({"id": id, "name": "ticket", "type": "Microsoft.Support/supportTickets"})
    );
}

/// The names of the running services, in start order.
fn running(server: &Instance) -> Vec<String> {
    let status = server.call("GET", "/api/status", None, None).json();
    status["providers"]["running"]
        .as_array()
        .unwrap_or_else(|| panic!("status lists the running services: {status}"))
        .iter()
        .map(|service| service["name"].as_str().expect("a name").to_owned())
        .collect()
}

fn services_of(server: &Instance) -> Value {
    server
        .call("GET", "/api/management/service", None, None)
        .json()
}

#[test]
fn with_no_selection_every_service_starts_and_each_is_served_as_before() {
    let server = Instance::start(BIN, &[]);

    // The order follows the generated list, which is not part of the contract, so compare the set.
    let mut started = running(&server);
    started.sort_unstable();
    assert_eq!(
        started,
        [
            "app-configuration",
            "arm",
            "authority",
            "clock",
            "compute",
            "devops",
            "directory",
            "event-hubs",
            "faults",
            "graph",
            "key-vault",
            "mail",
            "managed-identity",
            "monitor",
            "service-bus",
            "storage"
        ]
    );
    let services = services_of(&server);
    assert_eq!(services["notStarted"], json!([]), "{services}");
    let ready = &server.ready;
    assert!(ready["endpoints"]["portal"].is_string(), "{ready}");
    for host in ["authority", "graph", "keyVault", "resourceManager"] {
        let answer = send(
            server.port(host),
            "GET",
            "/nothing-is-served-here",
            &[],
            &[],
        );
        assert_eq!(answer.status, 501, "{host}: {}", answer.text());
    }
    let tenants = server.call("GET", "/api/management/tenants", None, None);
    assert_eq!(tenants.status, 200, "{}", tenants.text());
}

#[test]
fn a_selected_service_starts_with_what_it_needs_and_nothing_else() {
    let server = Instance::start(BIN, &["--service", "key-vault"]);

    assert_eq!(
        running(&server),
        ["clock", "directory", "arm", "key-vault", "faults"]
    );
    let services = services_of(&server);
    let not_started: Vec<&str> = services["notStarted"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|service| service["name"].as_str().expect("a name"))
        .collect();
    assert!(not_started.contains(&"graph"), "{services}");
    assert!(not_started.contains(&"devops"), "{services}");
    assert!(!not_started.contains(&"key-vault"), "{services}");
}

#[test]
fn status_gives_each_running_service_the_reason_it_started() {
    let server = Instance::start(BIN, &["--service", "key-vault"]);

    let status = server.call("GET", "/api/status", None, None).json();

    let reasons: Vec<Value> = status["providers"]["running"]
        .as_array()
        .unwrap_or_else(|| panic!("status lists the running services: {status}"))
        .iter()
        .map(|service| json!([service["name"], service["reason"], service["path"]]))
        .collect();
    assert_eq!(
        reasons,
        [
            json!(["clock", "core", null]),
            json!(["directory", "dependency", ["key-vault", "directory"]]),
            json!(["arm", "dependency", ["key-vault", "arm"]]),
            json!(["key-vault", "asked", null]),
            json!(["faults", "core", null]),
        ],
        "{status}"
    );
}

/// Key Vault's vault routes on the Resource Manager listener run Resource Manager's checks, so
/// selecting only Key Vault starts Resource Manager too, and a vault request without a token gets
/// Resource Manager's `401 AuthenticationFailed`, not Azure Double's `501` for a service that isn't
/// running.
#[test]
fn a_vault_request_with_only_key_vault_selected_gets_resource_managers_checks() {
    const TENANT: &str = "11111111-1111-4111-8111-111111111111";
    const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    let server = Instance::start(BIN, &["--service", "key-vault"]);
    let tenant = json!({"document": {
        "organization": {"id": TENANT, "displayName": "Contoso",
            "verifiedDomains": [{"name": "contoso.example"}]},
        "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First"}]
    }});
    let imported = server.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&tenant.to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());

    let answer = send(
        server.port("resourceManager"),
        "PUT",
        &format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/g/providers/Microsoft.KeyVault/vaults/v?api-version=2026-05-15"
        ),
        &[("Content-Type", "application/json")],
        br#"{"location":"westus"}"#,
    );

    assert_eq!(answer.status, 401, "{}", answer.text());
    assert_eq!(
        answer.json()["error"]["code"],
        "AuthenticationFailed",
        "{}",
        answer.text()
    );
}

#[test]
fn a_host_whose_service_was_not_started_answers_not_started_naming_the_flag() {
    let server = Instance::start(BIN, &["--service", "key-vault"]);

    let answer = send(server.port("graph"), "GET", "/v1.0/organization", &[], &[]);

    assert_eq!(answer.status, 503, "{}", answer.text());
    let error = &answer.json()["error"];
    assert_eq!(error["code"], "ServiceNotStarted");
    let message = error["message"].as_str().expect("a message");
    assert!(message.contains("graph"), "{message}");
    assert!(message.contains("--service graph"), "{message}");
    let reply = send(server.port("keyVault"), "GET", "/nothing-here", &[], &[]);
    assert_eq!(reply.status, 501, "a started service's host is unchanged");
}

#[test]
fn a_management_route_of_a_service_that_was_not_started_answers_not_started() {
    let server = Instance::start(BIN, &["--service", "key-vault"]);

    let answer = server.call("GET", "/api/management/mail/anything", None, None);

    assert_eq!(answer.status, 503, "{}", answer.text());
    let message = answer.json()["error"]["message"]
        .as_str()
        .expect("a message")
        .to_owned();
    assert!(message.contains("--service mail"), "{message}");
}

#[test]
fn a_provider_listener_can_bind_without_selecting_its_service() {
    let server = Instance::start(BIN, &["--service", "key-vault", "--queue-port", "0"]);
    let answer = send(server.port("queue"), "GET", "/account/queue", &[], &[]);

    assert_eq!(answer.status, 503, "{}", answer.text());
    let reply = answer.json();
    assert_eq!(reply["error"]["code"], "ServiceNotStarted");
    let message = reply["error"]["message"]
        .as_str()
        .expect("an error message");
    assert!(message.contains("--service storage"), "{message}");
}

#[test]
fn mail_selection_starts_mail_and_the_platform_services() {
    let server = Instance::start(BIN, &["--service", "mail"]);

    assert_eq!(running(&server), ["clock", "mail", "faults"]);
    let answer = server.call("GET", "/api/management/mail/anything", None, None);
    assert_ne!(answer.status, 503, "mail is running: {}", answer.text());
}

#[test]
fn the_service_command_lists_what_runs() {
    let server = Instance::start(BIN, &["--service", "mail"]);

    let shown = server.run_json(&["service", "show"]);

    let names: Vec<&str> = shown["running"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|service| service["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["clock", "mail", "faults"]);
}

/// `service list` lists every service this build declares, running or not, with its title and
/// category, the option that starts each one that isn't running, and the resource types each
/// running one serves. The CLI prints what the API answers.
#[test]
fn the_service_list_names_every_service_by_category_whether_it_runs_or_not() {
    let server = Instance::start(BIN, &["--service", "mail"]);

    let answer = server.call("GET", "/api/management/services", None, None);

    assert_eq!(answer.status, 200, "{}", answer.text());
    let listed = answer.json();
    let entry = |name: &str| -> Value {
        listed
            .as_array()
            .unwrap_or_else(|| panic!("a list: {listed}"))
            .iter()
            .find(|service| service["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed: {listed}"))
            .clone()
    };
    let shown = |name: &str| {
        let service = entry(name);
        json!([
            service["title"],
            service["category"],
            service["running"],
            service["start"]
        ])
    };
    assert_eq!(
        shown("key-vault"),
        json!(["Azure Key Vault", "Security", false, "--service key-vault"])
    );
    assert_eq!(shown("mail"), json!(["Mail", "Other", true, null]));
    assert_eq!(
        shown("clock"),
        json!(["Service clock", "Other", true, null])
    );
    assert_eq!(
        shown("authority"),
        json!([
            "Microsoft Entra ID",
            "Identity",
            false,
            "--service authority"
        ])
    );
    assert_eq!(entry("key-vault")["summary"], "Azure Key Vault secrets.");
    // A service that isn't running serves nothing, so it lists no resource types.
    assert_eq!(entry("key-vault")["resourceTypes"], json!([]));

    let mut names: Vec<&str> = listed
        .as_array()
        .expect("a list")
        .iter()
        .map(|service| service["name"].as_str().expect("a name"))
        .collect();
    let categories: Vec<&str> = listed
        .as_array()
        .expect("a list")
        .iter()
        .map(|service| service["category"].as_str().expect("a category"))
        .collect();
    let mut grouped = categories.clone();
    grouped.dedup();
    let mut distinct = grouped.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(
        grouped.len(),
        distinct.len(),
        "the list keeps each category's services together: {categories:?}"
    );
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "app-configuration",
            "arm",
            "authority",
            "clock",
            "compute",
            "devops",
            "directory",
            "event-hubs",
            "faults",
            "graph",
            "key-vault",
            "mail",
            "managed-identity",
            "monitor",
            "service-bus",
            "storage"
        ]
    );
    assert_eq!(server.run_json(&["service", "list"]), listed);
}

/// Each declared service is listed under its own title and category, ordered by category and
/// then by title, the order the All services page shows them in.
#[test]
fn every_service_is_listed_under_its_title_and_category() {
    let server = Instance::start(BIN, &["--service", "mail"]);

    let answer = server.call("GET", "/api/management/services", None, None);

    assert_eq!(answer.status, 200, "{}", answer.text());
    let listed: Vec<[String; 3]> = answer
        .json()
        .as_array()
        .expect("a list")
        .iter()
        .map(|service| {
            ["name", "title", "category"]
                .map(|field| service[field].as_str().expect("text").to_owned())
        })
        .collect();
    let expected = [
        ["event-hubs", "Azure Event Hubs", "Analytics"],
        ["compute", "Virtual Machine Scale Sets", "Compute"],
        ["app-configuration", "App Configuration", "Developer tools"],
        ["devops", "Azure DevOps", "DevOps"],
        ["managed-identity", "Managed Identities", "Identity"],
        ["authority", "Microsoft Entra ID", "Identity"],
        ["graph", "Microsoft Graph", "Identity"],
        ["directory", "Tenants", "Identity"],
        ["service-bus", "Azure Service Bus", "Integration"],
        ["monitor", "Azure Monitor", "Management and governance"],
        ["arm", "Azure Resource Manager", "Management and governance"],
        ["key-vault", "Azure Key Vault", "Security"],
        ["storage", "Azure Storage", "Storage"],
        ["faults", "Fault rules", "Other"],
        ["mail", "Mail", "Other"],
        ["clock", "Service clock", "Other"],
    ];
    assert_eq!(listed, expected.map(|row| row.map(str::to_owned)));
}

/// With every service running, Key Vault lists the resource type it serves, with the number of
/// vaults it holds, and `resource list` answers an empty list for a type no one holds.
#[test]
fn a_running_service_lists_the_resource_types_it_serves() {
    let server = Instance::start(BIN, &[]);

    let listed = server
        .call("GET", "/api/management/services", None, None)
        .json();
    let vaults = listed
        .as_array()
        .expect("a list")
        .iter()
        .find(|service| service["name"] == "key-vault")
        .expect("key-vault is listed");
    assert_eq!(vaults["running"], true, "{vaults}");
    assert_eq!(
        vaults["resourceTypes"],
        json!([{"type": "Microsoft.KeyVault/vaults", "count": 0}])
    );
    let resources = server.call(
        "GET",
        "/api/management/resources?type=Microsoft.KeyVault%2Fvaults",
        None,
        None,
    );
    assert_eq!(resources.status, 200, "{}", resources.text());
    assert_eq!(resources.json(), json!([]));
}

/// Without Key Vault running, `resource list` of the type Key Vault serves answers `503
/// ServiceNotStarted` with the option that starts it, as a request for any service that isn't
/// running does. A type no declared service serves lists nothing.
#[test]
fn a_type_whose_service_isnt_running_names_the_option_that_starts_it() {
    let server = Instance::start(BIN, &["--service", "mail"]);

    let answer = server.call(
        "GET",
        "/api/management/resources?type=microsoft.keyvault%2Fvaults",
        None,
        None,
    );

    assert_eq!(answer.status, 503, "{}", answer.text());
    assert_eq!(
        answer.json()["error"],
        json!({"code": "ServiceNotStarted", "message": "The service 'key-vault' is not running in this Azure Double. Start Azure Double with --service key-vault to run it."})
    );
    let unknown = server.call(
        "GET",
        "/api/management/resources?type=Contoso.Widgets%2Fwidgets",
        None,
        None,
    );
    assert_eq!(unknown.status, 200, "{}", unknown.text());
    assert_eq!(unknown.json(), json!([]));
}

/// Every type a running service lists, such as Storage's `Microsoft.Storage/storageAccounts`,
/// answers `503 ServiceNotStarted` with the option that starts its service while that service
/// isn't running, whether or not the service declares a manifest.
#[test]
fn every_listed_type_names_its_stopped_service() {
    let everything = Instance::start(BIN, &[]);
    let listed = everything
        .call("GET", "/api/management/services", None, None)
        .json();
    drop(everything);
    let mut types: Vec<(String, String)> = Vec::new();
    for service in listed.as_array().expect("a list") {
        let name = service["name"].as_str().expect("a name");
        for kind in service["resourceTypes"].as_array().expect("a list") {
            types.push((
                name.to_owned(),
                kind["type"].as_str().expect("a type").to_owned(),
            ));
        }
    }
    assert!(
        types.iter().any(|(name, kind)| name == "storage"
            && kind.eq_ignore_ascii_case("Microsoft.Storage/storageAccounts")),
        "Storage lists its accounts: {types:?}"
    );

    let mail = Instance::start(BIN, &["--service", "mail"]);
    for (name, kind) in &types {
        let answer = mail.call(
            "GET",
            &format!(
                "/api/management/resources?type={}",
                kind.replace('/', "%2F")
            ),
            None,
            None,
        );
        assert_eq!(answer.status, 503, "{kind}: {}", answer.text());
        assert_eq!(
            answer.json()["error"],
            json!({"code": "ServiceNotStarted", "message": format!("The service '{name}' is not running in this Azure Double. Start Azure Double with --service {name} to run it.")}),
            "{kind}"
        );
    }
}

/// `resource search` finds a service that isn't running, as All services lists it, but no resource
/// type, since a service that isn't running serves none.
#[test]
fn a_search_finds_a_service_that_isnt_running() {
    let server = Instance::start(BIN, &["--service", "mail"]);

    let answer = server.call("GET", "/api/management/search?query=key", None, None);

    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(
        answer.json(),
        json!([{"kind": "service", "name": "Azure Key Vault", "id": "key-vault", "detail": "Security", "total": 1}])
    );
}

/// `resource search` refuses a query that is empty once trimmed or longer than 100 characters, and a
/// limit outside 1 to 50, with `400 InvalidInput` that names what to send, and accepts the bounds
/// themselves. The CLI sends the same request and prints the same refusal.
#[test]
fn a_search_refuses_a_query_or_limit_out_of_range() {
    let server = Instance::start(BIN, &["--service", "mail"]);
    let long = "a".repeat(101);
    let long_query = format!("query={long}");
    let cases = [
        (
            "query=%20%20",
            vec!["--query", "  "],
            "The query is empty. Send 1 to 100 characters to search for.".to_owned(),
        ),
        (
            long_query.as_str(),
            vec!["--query", long.as_str()],
            "The query is 101 characters long. Send 1 to 100 characters to search for.".to_owned(),
        ),
        (
            "query=vault&limit=0",
            vec!["--query", "vault", "--limit", "0"],
            "The limit 0 is out of range. Send 1 to 50, or leave out limit for 8 matches of each kind."
                .to_owned(),
        ),
        (
            "query=vault&limit=51",
            vec!["--query", "vault", "--limit", "51"],
            "The limit 51 is out of range. Send 1 to 50, or leave out limit for 8 matches of each kind."
                .to_owned(),
        ),
    ];
    for (query, options, message) in cases {
        let answer = server.call(
            "GET",
            &format!("/api/management/search?{query}"),
            None,
            None,
        );
        assert_eq!(answer.status, 400, "{query}: {}", answer.text());
        assert_eq!(
            answer.json()["error"],
            json!({"code": "InvalidInput", "message": message}),
            "{query}"
        );
        let output = server.run(&[&["resource", "search"], options.as_slice()].concat());
        assert_ne!(output.status.code(), Some(0), "{options:?}");
        let printed = String::from_utf8_lossy(&output.stderr);
        assert!(printed.contains(&message), "{options:?}: {printed}");
    }
    // The bounds themselves are accepted: a 100-character query and a limit of 50.
    let longest = "a".repeat(100);
    for query in [
        format!("query={longest}"),
        "query=vault&limit=50".to_owned(),
    ] {
        let answer = server.call(
            "GET",
            &format!("/api/management/search?{query}"),
            None,
            None,
        );
        assert_eq!(answer.status, 200, "{query}: {}", answer.text());
    }
    let output = server.run(&["resource", "search", "--query", &longest, "--limit", "50"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn an_unknown_service_name_fails_before_any_listener_binds() {
    let held = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = held.local_addr().expect("an address").port().to_string();

    let output = unseeded::command(BIN)
        .args(["start", "--portal-port", &port, "--service", "post"])
        .stdin(Stdio::null())
        .output()
        .expect("azure-double runs");

    assert_ne!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty(), "no ready line is printed");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unknown service 'post'"), "{stderr}");
    assert!(stderr.contains("--service <name>"), "{stderr}");
    assert!(
        !stderr.contains("in use") && !stderr.to_lowercase().contains("bind"),
        "the plan fails before the port is tried: {stderr}"
    );
}

/// An `AZURE_DOUBLE_GRAPH_SEED` that isn't a whole number stops `start` when it starts Graph: the
/// process exits with an error, prints no ready line, and the message names the variable.
#[test]
fn an_invalid_graph_seed_stops_start() {
    let (status, stdout, stderr) = Child::spawn(
        unseeded::command(BIN)
            .args(["start", "--service", "graph"])
            .args([
                "--portal-port",
                "0",
                "--authority-port",
                "0",
                "--graph-port",
                "0",
            ])
            .env("AZURE_DOUBLE_GRAPH_SEED", "0x2a"),
    )
    .exit_within(HANG_LIMIT);

    assert_ne!(status.code(), Some(0));
    assert!(stdout.is_empty(), "no ready line is printed");
    assert!(
        stderr.contains("AZURE_DOUBLE_GRAPH_SEED is 0x2a,"),
        "the message names the variable: {stderr}"
    );
}

/// An `AZURE_DOUBLE_NETWORK_ADDRESS` that isn't an IP address stops `start`, and the message names
/// the variable. Commands that answer no requests ignore it.
#[test]
fn an_invalid_network_address_stops_only_start() {
    let run = |args: &[&str]| {
        let (status, stdout, stderr) = Child::spawn(
            unseeded::command(BIN)
                .args(args)
                .env("AZURE_DOUBLE_NETWORK_ADDRESS", "localhost"),
        )
        .exit_within(HANG_LIMIT);
        (status.code(), stdout, stderr)
    };

    let (status, stdout, stderr) = run(&["start", "--portal-port", "0"]);
    assert_eq!(status, Some(1), "{stderr}");
    assert!(stdout.is_empty(), "no ready line is printed");
    assert!(
        stderr.contains("AZURE_DOUBLE_NETWORK_ADDRESS is localhost, which isn't an IP address."),
        "{stderr}"
    );

    let (status, _, stderr) = run(&["--version"]);
    assert_eq!(status, Some(0), "{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
}

/// An `AZURE_DOUBLE_SHOW_SECRETS` other than `1` stops `start`, so a mistyped value never decides
/// silently whether errors show secrets.
#[test]
fn an_invalid_show_secrets_stops_start() {
    let (status, stdout, stderr) = Child::spawn(
        unseeded::command(BIN)
            .args(["start", "--portal-port", "0"])
            .env("AZURE_DOUBLE_SHOW_SECRETS", "true"),
    )
    .exit_within(HANG_LIMIT);
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(stdout.is_empty(), "no ready line is printed");
    assert!(
        stderr.contains("AZURE_DOUBLE_SHOW_SECRETS is true, which isn't 1."),
        "{stderr}"
    );
}

/// An `AZURE_DOUBLE_GRAPH_SEED` that isn't a whole number matters only to `start`: commands that
/// answer no requests still run and succeed.
#[test]
fn an_invalid_graph_seed_leaves_other_commands_running() {
    for args in [
        &["--version"][..],
        &["--help"][..],
        &["certificate", "--help"][..],
    ] {
        let output = unseeded::command(BIN)
            .args(args)
            .env("AZURE_DOUBLE_GRAPH_SEED", "0x2a")
            .stdin(Stdio::null())
            .output()
            .expect("azure-double runs");

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {stderr}");
        assert!(!output.stdout.is_empty(), "{args:?} prints its output");
        assert!(
            !stderr.contains("AZURE_DOUBLE_GRAPH_SEED"),
            "{args:?} reads no seed: {stderr}"
        );
    }
}

#[test]
fn the_services_variable_selects_what_starts_without_the_option() {
    let server = Instance::start_with(
        BIN,
        &[],
        &[("AZURE_DOUBLE_SERVICES", OsStr::new(" mail, ,key-vault "))],
    );

    let mut started = running(&server);
    started.sort_unstable();
    assert_eq!(
        started,
        ["arm", "clock", "directory", "faults", "key-vault", "mail"]
    );
}

#[test]
fn the_service_option_replaces_the_services_variable() {
    let server = Instance::start_with(
        BIN,
        &["--service", "mail"],
        &[("AZURE_DOUBLE_SERVICES", OsStr::new("key-vault"))],
    );

    assert_eq!(running(&server), ["clock", "mail", "faults"]);
}

#[test]
fn an_unknown_name_in_the_services_variable_fails_naming_the_variable() {
    let output = unseeded::command(BIN)
        .args(["start", "--portal-port", "0"])
        .env("AZURE_DOUBLE_SERVICES", "mail,post")
        .stdin(Stdio::null())
        .output()
        .expect("azure-double runs");

    assert_ne!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty(), "no ready line is printed");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unknown service 'post'"), "{stderr}");
    assert!(stderr.contains("AZURE_DOUBLE_SERVICES"), "{stderr}");
}
