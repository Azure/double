//! Operations in protocols other than HTTP. Scope and discovery record them by name, protocol,
//! and kind of interaction under the same schemas as HTTP operations, each cited to the
//! protocol's published contract and the released client file that sends it.
use crate::{
    external::CALLER,
    support::{Checked, Tree, fixture},
};
use serde_json::{Value, json};

/// One data-plane operation in a protocol other than HTTP, and the released client that sends it.
struct Operation {
    protocol: &'static str,
    name: &'static str,
    interaction: &'static str,
    message: &'static str,
    contract: &'static str,
    language: &'static str,
    package: &'static str,
    version: &'static str,
    repository: &'static str,
    commit: &'static str,
    call: &'static str,
    sends: &'static str,
    speaks: &'static str,
    credential: &'static str,
    sign_in: &'static str,
    port: u16,
    tls: &'static str,
}

/// An AMQP send, a TDS batch, and an SMB create, each from a released client at its tag.
const OPERATIONS: [Operation; 3] = [
    Operation {
        protocol: "amqp",
        name: "Send messages to a queue",
        interaction: "session",
        message: "An AMQP 1.0 transfer on a sender link attached to the queue's address, carrying \
                  the message's properties and body; the service settles it with an accepted \
                  disposition.",
        contract: "https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide",
        language: "Python",
        package: "azure-servicebus",
        version: "7.12.3",
        repository: "https://github.com/Azure/azure-sdk-for-python",
        commit: "5382c10aee2eafb717518b10f85d0cd6ba33247f",
        call: "sdk/servicebus/azure-servicebus/azure/servicebus/_servicebus_sender.py#L410",
        sends: "A transfer frame per message, or one batch message, on the sender link.",
        speaks: "1.0",
        credential: "amqp-cbs",
        sign_in: "AMQP claims-based authorization: a token put to the $cbs node before the link \
                  attaches.",
        port: 5671,
        tls: "required",
    },
    Operation {
        protocol: "tds",
        name: "SQL batch",
        interaction: "request-response",
        message: "A SQLBatch packet carrying the ALL_HEADERS stream and the batch's text; the \
                  server answers with a token stream of column metadata, rows, and DONE.",
        contract: "https://learn.microsoft.com/openspecs/windows_protocols/ms-tds/b46a581a-39de-4745-b076-ec4dbb7d13ec",
        language: ".NET",
        package: "Microsoft.Data.SqlClient",
        version: "5.2.2",
        repository: "https://github.com/dotnet/SqlClient",
        commit: "a98592718693168af42ec4af3eb974d58497373e",
        call: "src/Microsoft.Data.SqlClient/netcore/src/Microsoft/Data/SqlClient/TdsParser.cs#L9006",
        sends: "A SQLBatch packet with the transaction descriptor header and the command text.",
        speaks: "7.4",
        credential: "tds-fedauth",
        sign_in: "A Microsoft Entra access token in the FEDAUTH feature extension of the LOGIN7 \
                  packet.",
        port: 1433,
        tls: "required",
    },
    Operation {
        protocol: "smb",
        name: "CREATE",
        interaction: "request-response",
        message: "An SMB2 CREATE request naming the file, its desired access, share access, and \
                  create disposition; the server answers with the file ID and its attributes.",
        contract: "https://learn.microsoft.com/openspecs/windows_protocols/ms-smb2/5606ad47-5ee0-437a-817e-70c366052962",
        language: "Python",
        package: "smbprotocol",
        version: "1.14.0",
        repository: "https://github.com/jborean93/smbprotocol",
        commit: "a951779575efe20b5f5c0385729a3e7d249d52d5",
        call: "src/smbprotocol/open.py#L1072",
        sends: "An SMB2 CREATE request on the tree connected to the share.",
        speaks: "3.1.1",
        credential: "ntlm",
        sign_in: "NTLM or Kerberos in the SMB2 SESSION_SETUP exchange, carrying the storage \
                  account name and key as the user name and password.",
        port: 445,
        tls: "none",
    },
];

/// A local command the client runs, which has no network port: the Azure CLI command that
/// prints an access token.
const COMMAND: Operation = Operation {
    protocol: "command",
    name: "az account get-access-token",
    interaction: "request-response",
    message: "The az command line with `--output json` and the resource; the command prints a \
              JSON object with the access token and its expiry.",
    contract: "https://learn.microsoft.com/cli/azure/account#az-account-get-access-token",
    language: "Python",
    package: "azure-identity",
    version: "1.19.0",
    repository: "https://github.com/Azure/azure-sdk-for-python",
    commit: "19bac3b570fbd55754b3c8e6f873663f1b5cf6e0",
    call: "sdk/identity/azure-identity/azure/identity/_credentials/azure_cli.py#L103",
    sends: "`az account get-access-token --output json --resource <resource>` in a subprocess.",
    speaks: "2",
    credential: "cli-account",
    sign_in: "The account signed in to the Azure CLI; the caller passes no credential.",
    port: 0,
    tls: "none",
};

/// The scope and discovery fixtures with `operation` added to each: in scope, with its client,
/// and discovered in the contract, with a call shape from that client.
fn adding(operation: &Operation) -> (Value, Value) {
    let mut scope = fixture("select-scope");
    scope["operations"].as_array_mut().unwrap().push(json!({
        "name": operation.name,
        "protocol": operation.protocol,
        "plane": "data",
        "api_version": "none",
        "source": { "location": operation.contract, "retrieved_on": "2026-12-20" }
    }));
    let client = json!({
        "language": operation.language,
        "package": operation.package,
        "version": operation.version
    });
    scope["clients"]
        .as_array_mut()
        .unwrap()
        .push(client.clone());

    let mut discovery = fixture("discover-behavior");
    discovery["contract"]["operations"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "operation_id": operation.name,
            "protocol": operation.protocol,
            "interaction": operation.interaction,
            "api_version": "none",
            "message": operation.message,
            "sources": [operation.contract]
        }));
    let mut analyzed = discovery["clients"][0].clone();
    analyzed["client"] = client;
    analyzed["repository"] = json!(operation.repository);
    analyzed["commit"] = json!(operation.commit);
    analyzed["call_shapes"] = json!([{
        "operation": operation.name,
        "protocol": operation.protocol,
        "message": operation.sends,
        "source": operation.call
    }]);
    analyzed["transports"] = json!([{
        "plane": "data",
        "protocol": operation.protocol,
        "version": operation.speaks,
        "interaction": operation.interaction,
        "credential": operation.credential,
        "sign_in": operation.sign_in,
        "ports": [operation.port],
        "tls": operation.tls,
        "sni": operation.tls != "none",
        "default": true,
        "contract": operation.contract,
        "sources": [operation.call, operation.contract]
    }]);
    discovery["clients"].as_array_mut().unwrap().push(analyzed);
    (scope, discovery)
}

/// Scope and discovery record an AMQP, a TDS, and an SMB operation under the shipped schemas,
/// and the check joins each by its name.
pub(crate) fn amqp_tds_and_smb_operations_pass() {
    let tree = Tree::new("protocols-pass");
    for operation in &OPERATIONS {
        let (scope, discovery) = adding(operation);
        tree.check("select-scope", &scope).passes("select-scope");
        tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
            .passes("discover-behavior");
    }
}

/// Asserts the check found evidence missing at `at` and nothing else wrong.
fn missing(checked: &Checked, step: &str, at: &str) {
    checked.names(&format!("{step}: evidence-missing: {at}"));
    let other: Vec<&str> = checked
        .stderr
        .lines()
        .filter(|line| !line.starts_with(&format!("{step}: evidence-missing: ")))
        .collect();
    assert!(other.is_empty(), "{}", checked.stderr);
}

/// A call in another protocol still cites the client file and line that sends it, at the
/// client's pinned commit, by a path in its repository or a URL that names the commit, with one
/// line anchor whose lines are positive and in order.
pub(crate) fn unsourced_protocol_call_fails() {
    let tree = Tree::new("protocols-unsourced");
    for operation in &OPERATIONS {
        let (scope, mut discovery) = adding(operation);
        let calls = &mut discovery["clients"][1]["call_shapes"][0];
        calls.as_object_mut().unwrap().remove("source");
        let checked = tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)]);
        checked.names("discover-behavior: evidence-missing: /clients/1/call_shapes/0");
        checked.names(&format!(
            "discover-behavior: call-undiscovered: {}",
            operation.name
        ));
        assert_eq!(checked.stderr.lines().count(), 2, "{}", checked.stderr);

        let (file, line) = operation.call.rsplit_once("#L").unwrap();
        let at_commit = format!(
            "{}/blob/{}/{file}#L{line}",
            operation.repository, operation.commit
        );
        let elsewhere = format!("{}/blob/main/{file}#L{line}", operation.repository);
        let other_repository = format!(
            "https://github.com/someone/fork/blob/{}/{file}#L{line}",
            operation.commit
        );
        let commit_in_path = format!(
            "{}/blob/main/{}/{file}#L{line}",
            operation.repository, operation.commit
        );
        let no_file = format!("{}/blob/{}#L{line}", operation.repository, operation.commit);
        let query_only = format!(
            "{}/blob/{}/?view=1#L{line}",
            operation.repository, operation.commit
        );
        let commit_query = format!(
            "{}/commit/{}?diff=split#L{line}",
            operation.repository, operation.commit
        );
        let climbing = format!("src/../../outside/{file}#L{line}");
        let with_query = format!(
            "{}/blob/{}/{file}?plain=1#L{line}",
            operation.repository, operation.commit
        );
        let line_zero = format!("{file}#L0");
        let second_fragment = format!("{file}#other#L{line}");
        let reversed = format!("{file}#L20-L10");
        let range_zero = format!("{file}#L0-L10");
        let range = format!("{file}#L10-L20");
        let upper_scheme = at_commit.replacen("https://", "HTTPS://", 1);
        let drive = format!("C:/{file}#L{line}");
        for (source, cited) in [
            (upper_scheme.as_str(), false),
            (drive.as_str(), false),
            ("not a citation", false),
            (file, false),
            (line_zero.as_str(), false),
            (second_fragment.as_str(), false),
            (reversed.as_str(), false),
            (range_zero.as_str(), false),
            (range.as_str(), true),
            (elsewhere.as_str(), false),
            (other_repository.as_str(), false),
            (commit_in_path.as_str(), false),
            (no_file.as_str(), false),
            (query_only.as_str(), false),
            (commit_query.as_str(), false),
            (climbing.as_str(), false),
            (at_commit.as_str(), true),
            (with_query.as_str(), true),
        ] {
            let (scope, mut discovery) = adding(operation);
            discovery["clients"][1]["call_shapes"][0]["source"] = json!(source);
            let checked =
                tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)]);
            if cited {
                checked.passes("discover-behavior");
            } else {
                checked.names("discover-behavior: call-unpinned: /clients/1/call_shapes/0");
                checked.names(&format!(
                    "discover-behavior: call-undiscovered: {}",
                    operation.name
                ));
                assert_eq!(
                    checked.stderr.lines().count(),
                    2,
                    "{source}: {}",
                    checked.stderr
                );
            }
        }
    }
}

/// Every call shape in another protocol cites its source at the client's commit, not only the
/// one that answers the selected operation: a second call shape for the same operation with a
/// placeholder source fails though the first is cited.
pub(crate) fn every_protocol_call_cites_its_source() {
    let tree = Tree::new("protocols-every-call");
    for operation in &OPERATIONS {
        let (scope, mut discovery) = adding(operation);
        let calls = discovery["clients"][1]["call_shapes"]
            .as_array_mut()
            .unwrap();
        let mut placeholder = calls[0].clone();
        placeholder["source"] = json!("see the client");
        calls.push(placeholder);
        let checked = tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)]);
        checked.names("discover-behavior: call-unpinned: /clients/1/call_shapes/1");
        assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
    }
}

/// An operation in another protocol cites its published contract by URL, even when the
/// contract's `published` list is valid.
pub(crate) fn protocol_operation_cites_urls() {
    let tree = Tree::new("protocols-operation-sources");
    for operation in &OPERATIONS {
        let (mut scope, mut discovery) = adding(operation);
        let selected = scope["operations"].as_array().unwrap().last().cloned();
        scope["operations"] = json!([selected]);
        let contract = &mut discovery["contract"];
        let discovered = contract["operations"].as_array().unwrap().last().cloned();
        contract["operations"] = json!([discovered]);
        contract["specification"] = json!({ "published": [operation.contract] });
        discovery["credential_forms"] = json!([]);
        let check = |discovery: &Value| {
            tree.check_with("discover-behavior", discovery, &[("select-scope", &scope)])
        };
        check(&discovery).passes("discover-behavior");

        for invalid in ["not a citation", "https://?q=placeholder", "https://"] {
            let mut cited = discovery.clone();
            cited["contract"]["operations"][0]["sources"] = json!([invalid]);
            let checked = check(&cited);
            checked.names("discover-behavior: schema-invalid: /contract/operations/0/sources/0");
            assert_eq!(
                checked.stderr.lines().count(),
                1,
                "{invalid}: {}",
                checked.stderr
            );

            let mut published = discovery.clone();
            published["contract"]["specification"]["published"] = json!([invalid]);
            let checked = check(&published);
            checked.names("discover-behavior: schema-invalid: /contract/specification");
        }
    }
}

/// An HTTP operation still names the method and path it sends, whether it names its protocol
/// or leaves it to the default, and nothing else about it is wrong.
pub(crate) fn http_operation_needs_method_and_path() {
    let tree = Tree::new("protocols-http");
    for named in [true, false] {
        let mut scope = fixture("select-scope");
        let operation = scope["operations"][0].as_object_mut().unwrap();
        if named {
            operation.insert("protocol".into(), json!("http"));
        }
        operation.remove("method");
        operation.remove("path");
        missing(
            &tree.check("select-scope", &scope),
            "select-scope",
            "/operations/0",
        );

        let mut discovery = fixture("discover-behavior");
        let operation = discovery["contract"]["operations"][0]
            .as_object_mut()
            .unwrap();
        if named {
            operation.insert("protocol".into(), json!("http"));
        }
        operation.remove("method");
        missing(
            &tree.check("discover-behavior", &discovery),
            "discover-behavior",
            "/contract/operations/0",
        );

        let mut discovery = fixture("discover-behavior");
        let call = discovery["clients"][0]["call_shapes"][0]
            .as_object_mut()
            .unwrap();
        if named {
            call.insert("protocol".into(), json!("http"));
        }
        call.remove("path");
        missing(
            &tree.check("discover-behavior", &discovery),
            "discover-behavior",
            "/clients/0/call_shapes/0",
        );
    }
}

/// The scope's HTTP operation that shares the SMB operation's name, and the contract entry for
/// it.
fn http_create(smb: &Operation) -> (Value, Value) {
    let mut scope = fixture("select-scope")["operations"][0].clone();
    scope["name"] = json!(smb.name);
    scope["path"] = json!("/shares/{share}/files/{file}");
    let contract = json!({
        "operation_id": smb.name,
        "method": "PUT",
        "path": "/shares/{share}/files/{file}",
        "api_version": "none",
        "long_running": false,
        "pageable": false,
        "examples": []
    });
    (scope, contract)
}

/// A scope operation joins a discovered one only in the same protocol: an SMB `CREATE` never
/// counts for an HTTP operation of that name, nor an HTTP one for the SMB operation.
pub(crate) fn same_name_in_another_protocol_is_undiscovered() {
    let tree = Tree::new("protocols-same-name");
    let smb = &OPERATIONS[2];
    let (http, contract) = http_create(smb);
    let undiscovered = format!("discover-behavior: operation-undiscovered: {}", smb.name);

    let (_, discovery) = adding(smb);
    let mut scope = fixture("select-scope");
    scope["operations"].as_array_mut().unwrap().push(http);
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .names(&undiscovered);

    let (scope, mut discovery) = adding(smb);
    let operations = discovery["contract"]["operations"].as_array_mut().unwrap();
    operations.pop();
    operations.push(contract);
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .names(&undiscovered);
}

/// Two operations this service answers can't share a name, even in different protocols, because
/// a scenario names what it covers by name alone: with an HTTP and an SMB `CREATE` in scope, a
/// scenario that covers `CREATE` would cover both. Writing the protocol before the SMB name tells
/// them apart, and a scenario that covers only the HTTP one leaves the SMB one uncovered.
pub(crate) fn same_name_in_two_answered_protocols_is_rejected() {
    let tree = Tree::new("protocols-same-name-answered");
    let smb = &OPERATIONS[2];
    let (http, _) = http_create(smb);
    let (mut scope, _) = adding(smb);
    scope["operations"].as_array_mut().unwrap().push(http);
    let checked = tree.check("select-scope", &scope);
    checked.names(&format!(
        "select-scope: operation-name-duplicate: {}: more than one operation this service answers",
        smb.name
    ));
    assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);

    let qualified = format!("smb {}", smb.name);
    let operations = scope["operations"].as_array_mut().unwrap();
    let at = operations.len() - 2;
    operations[at]["name"] = json!(qualified);
    tree.check("select-scope", &scope).passes("select-scope");

    // Discovery records the name scope selected, prefix included, as the operation ID and as the
    // call shape's operation; the published `CREATE` alone doesn't join.
    let (_, mut discovery) = adding(smb);
    let (_, contract) = http_create(smb);
    discovery["contract"]["operations"]
        .as_array_mut()
        .unwrap()
        .push(contract);
    let published = discovery.clone();
    let operations = discovery["contract"]["operations"].as_array_mut().unwrap();
    let at = operations.len() - 2;
    operations[at]["operation_id"] = json!(qualified);
    discovery["clients"][1]["call_shapes"][0]["operation"] = json!(qualified);
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .passes("discover-behavior");
    let checked = tree.check_with("discover-behavior", &published, &[("select-scope", &scope)]);
    checked.names(&format!(
        "discover-behavior: operation-undiscovered: {qualified}"
    ));

    let mut scenarios = fixture("write-and-validate-scenarios");
    let list = scenarios["scenarios"].as_array_mut().unwrap();
    let mut http_only = list[0].clone();
    http_only["case"]["id"] = json!("http-create");
    http_only["covers"] = json!([smb.name]);
    list.push(http_only);
    tree.check_with(
        "write-and-validate-scenarios",
        &scenarios,
        &[("select-scope", &scope)],
    )
    .names(&format!(
        "write-and-validate-scenarios: scope-uncovered: {qualified}: no scenario covers it"
    ));
}

/// Each selected operation in another protocol has the call a pinned released client sends for
/// it, under its name and protocol. Call shapes for other operations don't stand in for it.
pub(crate) fn selected_protocol_call_is_required() {
    let tree = Tree::new("protocols-call");
    for (at, operation) in OPERATIONS.iter().enumerate() {
        let other = &OPERATIONS[(at + 1) % OPERATIONS.len()];
        let (scope, discovery) = adding(operation);
        for (name, protocol) in [
            (other.name, operation.protocol),
            (operation.name, other.protocol),
        ] {
            let mut missing = discovery.clone();
            let call = &mut missing["clients"][1]["call_shapes"][0];
            call["operation"] = json!(name);
            call["protocol"] = json!(protocol);
            tree.check_with("discover-behavior", &missing, &[("select-scope", &scope)])
                .names(&format!(
                    "discover-behavior: call-undiscovered: {}",
                    operation.name
                ));
        }
    }
}

/// A discovery whose operations are all in protocols other than HTTP cites the protocols'
/// published specifications in place of a REST specification at a commit. A contract with an
/// HTTP operation still needs the REST specification.
pub(crate) fn protocol_only_discovery_cites_published_specifications() {
    let tree = Tree::new("protocols-published");
    for operation in &OPERATIONS {
        let (mut scope, mut discovery) = adding(operation);
        let selected = scope["operations"].as_array().unwrap().last().cloned();
        scope["operations"] = json!([selected]);
        let contract = &mut discovery["contract"];
        let discovered = contract["operations"].as_array().unwrap().last().cloned();
        contract["operations"] = json!([discovered]);
        contract["specification"] = json!({ "published": [operation.contract] });
        discovery["credential_forms"] = json!([]);
        tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
            .passes("discover-behavior");

        let (scope, mut mixed) = adding(operation);
        mixed["contract"]["specification"] = json!({ "published": [operation.contract] });
        let checked = tree.check_with("discover-behavior", &mixed, &[("select-scope", &scope)]);
        checked.names("discover-behavior: specification-unpinned: ResourceGroups_");
        assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
    }
}

/// The Learn page that says Azure Repos serves Git over SSH.
const SSH: &str = "https://learn.microsoft.com/azure/devops/repos/git/use-ssh-keys-to-authenticate";

/// A scope operation in another protocol that Azure DevOps provides, as `protocol` names it.
fn cloned(protocol: &str) -> Value {
    let mut scope = fixture("select-scope");
    scope["operations"].as_array_mut().unwrap().push(json!({
        "name": "Clone a repository over SSH",
        "protocol": protocol,
        "plane": "data",
        "api_version": "none",
        "provided_by": "azure-devops",
        "source": { "location": SSH, "retrieved_on": "2026-12-20" }
    }));
    scope
}

/// Another service's operation in a protocol other than HTTP, recorded without a method or path
/// under `external_operations`, where a released client sends it, or under `dependencies`, where
/// the service does. Either joins the scope operation in the same protocol only, and keeps its
/// own source rule. The fixture client's file stands in for the client that sends it.
pub(crate) fn protocol_operation_of_another_service() {
    let tree = Tree::new("protocols-provided");
    let recorded = |key: &str, source: &str| {
        let mut entry = json!({
            "name": "Clone a repository over SSH",
            "protocol": "ssh",
            "provided_by": "azure-devops",
            "sources": [source]
        });
        if key == "dependencies" {
            entry["purpose"] = json!("Reads the repository the deployment builds");
        }
        let mut discovery = fixture("discover-behavior");
        discovery[key] = json!([entry]);
        discovery
    };
    for (key, source, wrong, unsourced) in [
        ("external_operations", CALLER, SSH, "external-unsourced"),
        ("dependencies", SSH, CALLER, "dependency-unsourced"),
    ] {
        let scope = cloned("ssh");
        let inputs = [("select-scope", &scope)];
        tree.check_with("discover-behavior", &recorded(key, source), &inputs)
            .passes("discover-behavior");

        let elsewhere = cloned("git");
        tree.check_with(
            "discover-behavior",
            &recorded(key, source),
            &[("select-scope", &elsewhere)],
        )
        .names("discover-behavior: operation-undiscovered: Clone a repository over SSH");

        let (revision, _) = CALLER.split_once("/sdk/").unwrap();
        let specification = "https://github.com/Azure/azure-rest-api-specs/blob/\
                             0123456789abcdef0123456789abcdef01234567";
        for cited in [
            wrong,
            &format!("{revision}/?view=1#L42"),
            &format!("{specification}/?view=1"),
            "https://learn.microsoft.com/",
            "https://learn.microsoft.com/?view=1#ssh",
        ] {
            tree.check_with("discover-behavior", &recorded(key, cited), &inputs)
                .names(&format!(
                    "discover-behavior: {unsourced}: Clone a repository over SSH"
                ));
        }
    }
}

/// A scenario that covers an operation this service answers is this service's, even when
/// discovery records another service's operation in a different protocol under the same name.
pub(crate) fn same_name_in_another_protocol_keeps_its_scenario() {
    let tree = Tree::new("protocols-same-name-scenario");
    let scope = fixture("select-scope");
    let mut discovery = fixture("discover-behavior");
    discovery["external_operations"] = json!([{
        "name": "ResourceGroups_Delete",
        "protocol": "ssh",
        "provided_by": "azure-devops",
        "sources": [CALLER]
    }]);
    let mut scenarios = fixture("write-and-validate-scenarios");
    let list = scenarios["scenarios"].as_array_mut().unwrap();
    let mut only = list
        .iter()
        .find(|entry| entry["case"]["id"] == "rg-delete")
        .unwrap()
        .clone();
    only["case"]["id"] = json!("rg-delete-only");
    only["covers"] = json!(["ResourceGroups_Delete"]);
    list.push(only);
    tree.check_with(
        "write-and-validate-scenarios",
        &scenarios,
        &[("select-scope", &scope), ("discover-behavior", &discovery)],
    )
    .passes("write-and-validate-scenarios");
}

/// Discovery lists the transports of every client it analyzed; a client without them fails,
/// except in a run that started before the contract asked for them.
pub(crate) fn client_without_transports_fails() {
    let tree = Tree::new("protocols-inventory");
    let mut discovery = fixture("discover-behavior");
    discovery["clients"][0]
        .as_object_mut()
        .unwrap()
        .remove("transports");
    missing(
        &tree.check("discover-behavior", &discovery),
        "discover-behavior",
        "/clients/0",
    );
    tree.check_under(Some("5"), "discover-behavior", &discovery, &[])
        .passes("discover-behavior");

    for operation in &OPERATIONS {
        let (scope, mut discovery) = adding(operation);
        discovery["clients"][1]
            .as_object_mut()
            .unwrap()
            .remove("transports");
        let checked = tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)]);
        checked.names("discover-behavior: evidence-missing: /clients/1");
    }
}

/// A call over a protocol its client's inventory leaves out, or a scope operation over a
/// protocol and plane no analyzed client lists, fails from contract 11, and the same discovery
/// passes in a run that started under contract 10.
pub(crate) fn uninventoried_transport_fails() {
    let tree = Tree::new("protocols-uninventoried");
    for operation in &OPERATIONS {
        let (scope, mut discovery) = adding(operation);
        discovery["clients"][1]["transports"][0]["protocol"] = json!("http");
        let checked = tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)]);
        checked.names(&format!(
            "discover-behavior: transport-uninventoried: {} {}: `{}` is sent over {}",
            operation.package, operation.version, operation.name, operation.protocol
        ));
        checked.names(&format!(
            "discover-behavior: transport-uninventoried: {}: no analyzed client lists {} on the \
             data plane",
            operation.name, operation.protocol
        ));

        let (scope, mut discovery) = adding(operation);
        discovery["clients"][1]["transports"][0]["plane"] = json!("control");
        let inputs = [("select-scope", &scope)];
        let checked = tree.check_under(Some("11"), "discover-behavior", &discovery, &inputs);
        checked.names(&format!(
            "discover-behavior: transport-uninventoried: {}: no analyzed client lists {} on the \
             data plane",
            operation.name, operation.protocol
        ));
        assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
        // A run that started before the contract asked for transports skips the matching too.
        tree.check_under(Some("10"), "discover-behavior", &discovery, &inputs)
            .passes("discover-behavior");

        let (scope, mut discovery) = adding(operation);
        let mut listed = discovery["clients"][1]["transports"][0].clone();
        listed["default"] = json!(false);
        listed["switch"] = json!("An option that selects it");
        discovery["clients"][0]["transports"]
            .as_array_mut()
            .unwrap()
            .push(listed);
        discovery["clients"][1]["transports"][0]["protocol"] = json!("http");
        let checked = tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)]);
        checked.names(&format!(
            "discover-behavior: transport-uninventoried: {} {}: `{}` is sent over {}",
            operation.package, operation.version, operation.name, operation.protocol
        ));
        assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
    }
}

/// A transport with no default network port, such as a local command, lists no ports.
pub(crate) fn local_command_lists_no_ports() {
    let tree = Tree::new("protocols-portless");
    let (scope, mut discovery) = adding(&COMMAND);
    discovery["clients"][1]["transports"][0]["ports"] = json!([]);
    tree.check("select-scope", &scope).passes("select-scope");
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .passes("discover-behavior");
}

/// A transport's public contract is an https:// URL with a host, or `unknown`.
pub(crate) fn transport_contract_names_a_host() {
    let tree = Tree::new("protocols-transport-contract");
    let (scope, discovery) = adding(&OPERATIONS[0]);
    let inputs = [("select-scope", &scope)];
    for (contract, valid) in [
        ("unknown", true),
        ("https://", false),
        ("https://?q=placeholder", false),
    ] {
        let mut listed = discovery.clone();
        listed["clients"][1]["transports"][0]["contract"] = json!(contract);
        let checked = tree.check_with("discover-behavior", &listed, &inputs);
        if valid {
            checked.passes("discover-behavior");
        } else {
            checked.names("discover-behavior: schema-invalid: /clients/1/transports/0/contract");
        }
    }
}

/// Each source a transport cites is an https:// URL with a host, by the same syntax the schema
/// asks of a contract URL, or a file and line in the client's repository; a placeholder or a
/// malformed URL fails even though the schema accepts any text.
pub(crate) fn transport_sources_are_citations() {
    let tree = Tree::new("protocols-transport-sources");
    for operation in &OPERATIONS {
        let (scope, discovery) = adding(operation);
        let inputs = [("select-scope", &scope)];
        let (file, line) = operation.call.rsplit_once("#L").unwrap();
        let shouted = format!(
            "HTTPS://{}/blob/{}/{file}#L{line}",
            operation.repository.trim_start_matches("https://"),
            operation.commit
        );
        let drive = format!("C:/{file}#L{line}");
        for (sources, cited) in [
            (json!([operation.call, operation.contract]), true),
            (json!([shouted]), false),
            (json!([drive]), false),
            (json!(["TODO"]), false),
            (json!([operation.contract, "TODO"]), false),
            (json!(["https://localhost/guide"]), false),
            (json!(["https://not a.host/guide"]), false),
            (json!(["https://example..com/guide"]), false),
            (json!(["https://exa_mple.com/guide"]), false),
            (json!(["https://example.com/a guide"]), false),
            (json!(["https://example.com:8443/guide"]), true),
            (json!(["src/transport.py"]), false),
        ] {
            let mut listed = discovery.clone();
            listed["clients"][1]["transports"][0]["sources"] = sources.clone();
            let checked = tree.check_with("discover-behavior", &listed, &inputs);
            if cited {
                checked.passes("discover-behavior");
            } else {
                checked.names(&format!(
                    "discover-behavior: transport-unsourced: {} {}: {} on the data plane cites",
                    operation.package, operation.version, operation.protocol
                ));
                assert_eq!(
                    checked.stderr.lines().count(),
                    1,
                    "{sources}: {}",
                    checked.stderr
                );
            }
        }
    }
}

/// A transport that isn't the client's default names the switch that selects it.
pub(crate) fn non_default_transport_needs_switch() {
    let tree = Tree::new("protocols-switch");
    for operation in &OPERATIONS {
        let (scope, mut discovery) = adding(operation);
        let transports = discovery["clients"][1]["transports"]
            .as_array_mut()
            .unwrap();
        let mut other = transports[0].clone();
        other["default"] = json!(false);
        other["switch"] = json!("An option that selects this transport");
        transports.push(other);
        tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
            .passes("discover-behavior");

        discovery["clients"][1]["transports"][1]
            .as_object_mut()
            .unwrap()
            .remove("switch");
        missing(
            &tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)]),
            "discover-behavior",
            "/clients/1/transports/1",
        );
    }
}
