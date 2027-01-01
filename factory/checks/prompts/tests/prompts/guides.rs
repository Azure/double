//! The service page and the repository's guides agree. A guide section about the service that
//! documents a setting for a pinned client has that setting on the page, or a link from the page;
//! a guide line doesn't say that a route the build serves is unserved; and the docs step changes
//! a guide only within the text about the service.
//!
//! Each test checks under the contract the shipped workflow passes to the docs step, so it
//! exercises the check a production run gets. The real guide and page lines are quoted whole.
use crate::support::{Tree, WORKFLOW, fixture, repo};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Stdio},
};

const STEP: &str = "write-service-docs";
/// The fixture's Connect a client guide, which names the pinned client.
const DOC: &str = "docs/services/resource-groups/connect.md";
const START: &str = "docs/start-azure-double.md";
const ARCHITECTURE: &str = "docs/architecture.md";
const MANAGEMENT: &str = "docs/management.md";
const CLI: &str = "docs/cli.md";
const XTASK: &str = "docs/xtask.md";

/// The paragraph of the fixture page that tells a client how to reach the emulator.
const POINT: &str = "Pass the emulator's address as `base_url` when you create \
                     `ResourceManagementClient`; the client needs no other change.";

/// architecture.md:135 at the incident's corrected guides.
const ARCH135: &str = r"The [portal](../portal) folder sits outside the Cargo workspace. Its `build.mjs` renders static pages, bundles the services, management, directory, fault, and feature flag page scripts, writes the Fluent 2 light and dark theme tokens into `shell.css`, and bundles the [Fluent UI](https://github.com/microsoft/fluentui) link and switch components; the tracked `portal/dist` output is embedded in the executable. The server in [src/server.rs](../crates/azure-double/src/server.rs) binds a listener for each port its hosts use, on `127.0.0.1` except for the managed identity listener, which listens on its origin's address. `--bind` moves every listener but the portal's and the managed identity listener to the addresses it names, `--portal-bind` moves the portal's listener, and the server makes each IPv6 socket accept only IPv6 connections through [socket2](https://docs.rs/socket2), so that a listener can bind both `0.0.0.0` and `::` on one port. A listener serves plain HTTP unless `start` gives it an HTTPS origin, through [Tokio rustls](https://github.com/rustls/tokio-rustls) and a certificate from `azure-double-tls`. HTTPS hosts whose origins give the same port share one listener, which routes each request to a host by the TLS server name (SNI) the client sent and the request's `Host` header, as [src/server/hosts.rs](../crates/azure-double/src/server/hosts.rs) does. A request is answered only by the routes of its host, as [src/server/routes.rs](../crates/azure-double/src/server/routes.rs) matches them. On the Portal listener, a request under `/api/management` goes to the management API; any other request that no route matches gets the fixed asset table or `/api/status`, which reports the active version, address, and capabilities, and, in its `providers` field, the [registry](registry.md)'s report of the running services, why each runs, the integrations, and the services that aren't running. The server binds the configured listeners regardless of which services run. When a request's path matches a route on its host but its method doesn't, the request gets `405` with an `Allow` header that lists the methods the path accepts. When no route on a host outside the portal matches the path, the request gets `503` with the `ServiceNotStarted` code and a message that names the `--service` option that starts the service if a service that wasn't started declares the host and no running service serves it, as the roster's `not_started_on` in [registry.rs](../crates/azure-double-provider/src/registry.rs) decides, and `501` otherwise. A management path of a service that wasn't started gets the same `503` on the portal listener. A [fault rule](management.md#fault-rules) can intercept a matching request before any route does. [src/server/respond.rs](../crates/azure-double/src/server/respond.rs) answers each request. The server hands each connection to the same request handling whatever byte stream carries it, so a TLS listener changes only how a connection is accepted. It uses [Hyper](https://hyper.rs/) for HTTP and [Tokio](https://tokio.rs/) for the runtime, signals, and listeners instead of implementing HTTP parsing itself. The [Portal guide](portal.md) describes the user experience, and the [portal README](../portal/README.md) describes building and checking its assets.";

/// management.md:444 at the incident's corrected guides.
const MGMT444: &str =
    r"- `--status <code>` keeps the requests answered with one status, such as `501`.";

/// management.md:454 at the incident's corrected guides.
const MGMT454: &str = r"The same list over HTTP is `GET /api/management/requests?status=501&limit=1`. A listener name that doesn't exist, a status outside 100 to 599, a time that isn't UTC, a limit below 1, or an `after` below 0 gets `400 InvalidInput`.";

/// management.md:497 at the incident's corrected guides.
const MGMT497: &str = r"1. Run `azure-double request list --status 501`. An `unrouted` entry there is a request for a path that Azure Double doesn't serve. Its host, method, and path show whether the client sent it to the wrong listener or used a route that Azure Double doesn't emulate. `--status 405` lists the requests whose method the route doesn't accept.";

/// start-azure-double.md:243 in the incident's build.
const START243: &str = r"The listener validates requests. Token issuance requires a provider route, which the shipped executable does not include.";

/// start-azure-double.md:231 at the incident's corrected guides.
const START231: &str = r"Set `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` to those values in the client's environment. Leave `IDENTITY_SERVER_THUMBPRINT`, `MSI_ENDPOINT`, `MSI_SECRET`, and `IMDS_ENDPOINT` unset: with them, the clients choose Service Fabric, Cloud Shell, or Azure Arc instead of App Service. For IMDS, leave all six variables unset. Set `AZURE_POD_IDENTITY_AUTHORITY_HOST` only when [using a loopback IMDS endpoint](#use-a-loopback-imds-endpoint). The clients read these variables:";

/// start-azure-double.md:233 at the incident's corrected guides.
const START233: &str = r"| Client | Managed identity source | Reads |";

/// start-azure-double.md:234 at the incident's corrected guides.
const START234: &str = r"|---|---|---|";

/// start-azure-double.md:235 at the incident's corrected guides.
const START235: &str = r"| Azure.Identity for .NET, through MSAL.NET 4.93.0 (`Microsoft.Identity.Client`) | [`AppServiceManagedIdentitySource.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/AppServiceManagedIdentitySource.cs), [`ImdsManagedIdentitySource.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs) | `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` for App Service; `AZURE_POD_IDENTITY_AUTHORITY_HOST` for IMDS, in place of `http://169.254.169.254` |";

/// start-azure-double.md:236 at the incident's corrected guides.
const START236: &str = r"| azure-identity 1.27.1 for Python | [`_credentials/managed_identity.py`](https://github.com/Azure/azure-sdk-for-python/blob/azure-identity_1.27.1/sdk/identity/azure-identity/azure/identity/_credentials/managed_identity.py), [`_credentials/imds.py`](https://github.com/Azure/azure-sdk-for-python/blob/azure-identity_1.27.1/sdk/identity/azure-identity/azure/identity/_credentials/imds.py) | The same, through MSAL Python |";

/// start-azure-double.md:237 at the incident's corrected guides.
const START237: &str = r"| MSAL Python 1.40.0 (`msal`) | [`managed_identity.py`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/v1.40.0/msal/managed_identity.py) | `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` for App Service; `AZURE_POD_IDENTITY_AUTHORITY_HOST` for IMDS, in place of `http://169.254.169.254` |";

/// start-azure-double.md:212 at the incident's corrected guides.
const START212: &str = r"For a client that reads `AZURE_POD_IDENTITY_AUTHORITY_HOST`, start Azure Double with `--managed-identity-origin http://127.0.0.1:0 --output json` and set that variable in the client to the `endpoints.managedIdentity` origin from the output, without the trailing slash. Leave the App Service and other managed identity settings below unset so the client selects IMDS. This configures the listener without changing an interface.";

/// start-azure-double.md:214 at the incident's corrected guides.
const START214: &str = r"The [client endpoint probes](client-endpoints.md) obtained tokens from a stand-in using this loopback override with MSAL.NET 4.93.0, Azure.Identity 1.21.0 for .NET, MSAL Python 1.40.0, and azure-identity 1.27.1 for Python. The probes use the managed identity clients directly, not a default credential chain. They show that those versions read the override and accept a token response over loopback HTTP. They don't establish support for other clients or configurations.";

/// the managed identity page's line 24, as the operator corrected it.
const PAGE24: &str = r"Start the [managed identity listener](../../start-azure-double.md#run-the-managed-identity-listener) in an isolated test network. For IMDS, make `http://169.254.169.254` reach that listener, as [Serve the IMDS address](../../start-azure-double.md#serve-the-imds-address) describes, or use a loopback origin. Microsoft Learn documents no IMDS endpoint override, but Azure Double's start guide does: the selected .NET and Python clients read `AZURE_POD_IDENTITY_AUTHORITY_HOST`, as [Use a loopback IMDS endpoint](../../start-azure-double.md#use-a-loopback-imds-endpoint) describes. The accepted cases leave that variable unset and use the fixed address. Changing an authority URL does not redirect their host token requests. Do not send these requests to an Azure host.";

/// the managed identity page's line 26, as the operator corrected it.
const PAGE26: &str = r"For .NET, **Azure.Identity 1.21.0** uses `ManagedIdentityCredential`, with **Azure.Core 1.64.0** forwarding acquisition to **Microsoft.Identity.Client 4.93.0** (MSAL.NET). The [App Service endpoint settings](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) are `IDENTITY_ENDPOINT` and `IDENTITY_HEADER`: set the endpoint to the local listener's `/MSI/token` URL and use the listener's configured header value. For IMDS, use the fixed link-local address and the [managed identity client workflow](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-the-azure-identity-client-library), with other hosting environment settings absent. The accepted forms are system-assigned and IMDS client-ID selection.";

/// the managed identity page's line 28, as the operator corrected it.
const PAGE28: &str = r"For Python, **azure-identity 1.27.1** uses `ManagedIdentityCredential` with **msal 1.40.0**. Set `IDENTITY_ENDPOINT` to the local `/MSI/token` URL and `IDENTITY_HEADER` to the listener's configured value, following the [App Service endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference). For IMDS, use the [host-local token endpoint](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token) with competing hosting settings absent; the selected cases do not override it. The accepted forms match the .NET cases.";

/// cli.md:177 on main.
const CLI177: &str = r"| Service addresses | Each running service's origin, from the `endpoints` field of the status, and the vault host suffix, the name every vault created through Resource Manager is a label under, `vault.<suffix>` with the Key Vault listener's port, under the default too, so a client that builds those vaults' names itself takes it from here. It's a different suffix from the Key Vault DNS suffix that register passes, `cloud.keyVaultDnsSuffix` in the status, which is where the configured vault is and is set only for a wildcard Key Vault origin. The two match for a wildcard origin `*.vault.<suffix>`. When the Key Vault listener can't serve created vaults' names, because it shares its port with another service under concrete names or its wildcard origin is under another name, such as `*.keys.azure-double.localhost`, the provider refuses to create vaults, so settings prints `Vault host suffix: none` and says why, and `vaultHostSuffix` is `null`. Blob Storage and App Configuration keep localhost addresses under Azure Double's own cloud, and no client section names them while they answer `501`. |";

/// start-azure-double.md:247 on main.
const MAIN247: &str = r"| Accepts IMDS token requests at `http://169.254.169.254/metadata/identity/oauth2/token` | Valid requests return `501 Not Implemented` without a provider | [Get a token using HTTP](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http) | Azure.Identity 1.21.0 with MSAL.NET 4.93.0 and azure-identity 1.27.1 with MSAL Python 1.40.0 in the [stand-in probes](client-endpoints.md) |";

/// start-azure-double.md:332 on main.
const MAIN332: &str = r"An origin is `https://<host>` or `https://<host>:<port>`. Use `localhost`, `127.0.0.1`, or a concrete name under the [name suffix](#choose-the-addressing), `azure-double.localhost` by default, where the listener binds. The Key Vault origin can also be a wildcard, one leading `*.` label before a concrete name under the name suffix, such as `https://*.vault.azure-double.localhost`. A wildcard directly under the suffix, such as `https://*.azure-double.localhost`, is refused, since its certificate would also cover the other services' names. The instance serves one vault: the Key Vault configuration's `vaultName` chooses its name under the wildcard, such as `contoso` for `contoso.vault.azure-double.localhost`, as [Configure the vault](services/key-vault/connect.md#configure-the-vault) describes. The listener returns `421 Misdirected Request` if the connection cannot serve the requested host. For requests routed to Key Vault, an unsupported method gets `405 Method Not Allowed` and an unknown path gets `501 Not Implemented` before Key Vault checks the configured vault name. A supported Key Vault route at any other name under the wildcard then gets `421 Misdirected Request` from the vault and reads and changes nothing. Returned identifiers and links use the name in the request.";

/// xtask.md:121 on main.
const XTASK121: &str = r"| `request: Resource Manager without a route` | `GET /` on [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview), which no provider routes, so it answers 501 |";

/// The `--contract` the shipped workflow's write-service-docs validation passes.
fn shipped() -> String {
    let workflow = fs::read_to_string(repo().join(WORKFLOW)).unwrap();
    let line = workflow
        .lines()
        .find(|line| line.contains("validation:") && line.contains("--step, write-service-docs,"))
        .unwrap();
    let after = &line[line.find("--contract, \"").unwrap() + 13..];
    after[..after.find('"').unwrap()].to_owned()
}

/// The fixture page with `after` right after the paragraph on pointing a client at the
/// emulator, and the docs output that lists each of `targets` as a link.
fn page_with(tree: &Tree, after: &str, targets: &[&str]) -> Value {
    tree.edit(DOC, POINT, &format!("{POINT}{after}"));
    let mut docs = fixture(STEP);
    let links = docs["links"].as_array_mut().unwrap();
    for target in targets {
        let kind = if target.starts_with("https://") {
            "external"
        } else {
            "relative"
        };
        links.push(json!({ "target": target, "kind": kind }));
    }
    docs
}

/// The fixture scope, for the service `service`.
fn scope_of(service: &str) -> Value {
    let mut scope = fixture("select-scope");
    scope["service"] = json!(service);
    scope
}

/// Runs Git with `args` in the tree's copy and returns its output.
fn git(tree: &Tree, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=Factory Test",
            "-c",
            "user.email=test@example.com",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A start guide whose section for the service's listener has a subsection that documents
/// `EXAMPLE_ENDPOINT_OVERRIDE` and, in a code block, `EXAMPLE_TOKEN_SCOPE` for the pinned
/// client, azure-mgmt-resource 23.1.1, names a response field and a variable to leave unset,
/// and a section about another listener that documents `OTHER_LISTENER_ORIGIN` for the same
/// client.
const GUIDE: &str = "\
# Start Azure Double

## Run the resource groups listener

`--resource-groups-origin <origin>` runs the listener on a loopback origin.

#### Use a loopback endpoint

Set `EXAMPLE_ENDPOINT_OVERRIDE` to the listener's origin. The client endpoint probes read it with azure-mgmt-resource 23.1.1. The token's `TOKEN_TYPE` field is `Bearer`. Leave `EXAMPLE_LEGACY_ENDPOINT` unset.

```console
$ export EXAMPLE_TOKEN_SCOPE=api://azure-double
```

## Run the Blob Storage listener

Set `OTHER_LISTENER_ORIGIN` for azure-mgmt-resource 23.1.1 when a test reads blobs.
";

/// A guide section about the service, one the page links, documents settings for a pinned
/// client in a subsection. A page that only links the parent section and never names the
/// settings fails; naming them or linking the subsection passes. A response field and a
/// variable the guide says to leave unset aren't settings. A section about another listener that
/// names the same client is not about this service, so its setting isn't asked for, and a run
/// pinned to contract 28 keeps passing the page.
pub(crate) fn page_names_settings_guides_give_its_clients() {
    let parent = "../../start-azure-double.md#run-the-resource-groups-listener";
    let subsection = "../../start-azure-double.md#use-a-loopback-endpoint";

    let tree = Tree::new("guides-setting-unmentioned");
    fs::write(tree.work().join(START), GUIDE).unwrap();
    let docs = page_with(
        &tree,
        &format!(" The [start guide]({parent}) runs the listener."),
        &[parent],
    );
    let failed = tree.check_under(Some(&shipped()), STEP, &docs, &[]);
    for setting in ["EXAMPLE_ENDPOINT_OVERRIDE", "EXAMPLE_TOKEN_SCOPE"] {
        failed.names(&format!(
            "write-service-docs: guide-setting-unmentioned: {setting} \
             (docs/start-azure-double.md#use-a-loopback-endpoint)"
        ));
    }
    for name in [
        "OTHER_LISTENER_ORIGIN",
        "TOKEN_TYPE",
        "EXAMPLE_LEGACY_ENDPOINT",
    ] {
        assert!(!failed.stderr.contains(name), "{}", failed.stderr);
    }
    tree.check_under(Some("28"), STEP, &docs, &[]).passes(STEP);

    let tree = Tree::new("guides-setting-linked");
    fs::write(tree.work().join(START), GUIDE).unwrap();
    let docs = page_with(
        &tree,
        &format!(
            " The [start guide]({parent}) runs the listener, and \
             [Use a loopback endpoint]({subsection}) gives the client's endpoint setting."
        ),
        &[parent, subsection],
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);

    let tree = Tree::new("guides-setting-named");
    fs::write(tree.work().join(START), GUIDE).unwrap();
    let docs = page_with(
        &tree,
        &format!(
            " The [start guide]({parent}) runs the listener. Set `EXAMPLE_ENDPOINT_OVERRIDE` to \
             its origin and `EXAMPLE_TOKEN_SCOPE` to the token's scope."
        ),
        &[parent],
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// Main's service-build workflow pins its runs to contract 38, and the guides rule starts at
/// contract 42, so a run pinned to 38 keeps the verdict main gave it. A page that never names the
/// settings a guide section about the service gives its pinned client passes under 38 with no
/// guide defect, and fails `guide-setting-unmentioned` under 42.
pub(crate) fn a_run_pinned_to_38_keeps_its_docs_verdict() {
    let parent = "../../start-azure-double.md#run-the-resource-groups-listener";
    let tree = Tree::new("guides-pinned-38");
    fs::write(tree.work().join(START), GUIDE).unwrap();
    let docs = page_with(
        &tree,
        &format!(" The [start guide]({parent}) runs the listener."),
        &[parent],
    );
    let pinned = tree.check_under(Some("38"), STEP, &docs, &[]);
    assert!(!pinned.stderr.contains("guide-"), "{}", pinned.stderr);
    pinned.passes(STEP);
    tree.check_under(Some("42"), STEP, &docs, &[]).names(
        "write-service-docs: guide-setting-unmentioned: EXAMPLE_ENDPOINT_OVERRIDE \
         (docs/start-azure-double.md#use-a-loopback-endpoint)",
    );
}

/// A page that links the guide's section for the service, and its subsection for the pinned
/// client only through a fragment with a `%` escape, `#use-a-loopback-%65ndpoint` for
/// `#use-a-loopback-endpoint`, links that subsection, as the page's link check reads it, so the
/// settings there aren't asked for.
pub(crate) fn an_escaped_fragment_links_its_section() {
    let parent = "../../start-azure-double.md#run-the-resource-groups-listener";
    let subsection = "../../start-azure-double.md#use-a-loopback-%65ndpoint";
    let tree = Tree::new("guides-setting-escaped");
    fs::write(tree.work().join(START), GUIDE).unwrap();
    let docs = page_with(
        &tree,
        &format!(
            " The [start guide]({parent}) runs the listener, and \
             [Use a loopback endpoint]({subsection}) gives the client's endpoint setting."
        ),
        &[parent, subsection],
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// A guide subsection for the pinned client whose one sentence sets a variable and says to
/// leave another unset.
const MIXED: &str = "\
# Start Azure Double

## Run the resource groups listener

#### Use a loopback endpoint

The client endpoint probes run azure-mgmt-resource 23.1.1. Set `EXAMPLE_ENDPOINT_OVERRIDE` to the listener's origin and leave `EXAMPLE_LEGACY_ENDPOINT` unset.
";

/// The exception for a variable to leave unset covers only that variable, not the setting the
/// same sentence gives: a page that links the guide's section for the service and names neither
/// fails on the setting alone, passes once it names the setting, and a run pinned to contract 28
/// keeps passing it.
pub(crate) fn leave_unset_spares_only_its_variable() {
    let parent = "../../start-azure-double.md#run-the-resource-groups-listener";
    let tree = Tree::new("guides-setting-mixed");
    fs::write(tree.work().join(START), MIXED).unwrap();
    let docs = page_with(
        &tree,
        &format!(" The [start guide]({parent}) runs the listener."),
        &[parent],
    );
    let failed = tree.check_under(Some(&shipped()), STEP, &docs, &[]);
    failed.names(
        "write-service-docs: guide-setting-unmentioned: EXAMPLE_ENDPOINT_OVERRIDE \
         (docs/start-azure-double.md#use-a-loopback-endpoint)",
    );
    assert!(
        !failed.stderr.contains("EXAMPLE_LEGACY_ENDPOINT"),
        "{}",
        failed.stderr
    );
    tree.check_under(Some("28"), STEP, &docs, &[]).passes(STEP);

    let tree = Tree::new("guides-setting-mixed-named");
    fs::write(tree.work().join(START), MIXED).unwrap();
    let docs = page_with(
        &tree,
        &format!(
            " The [start guide]({parent}) runs the listener. Set `EXAMPLE_ENDPOINT_OVERRIDE` to \
             its origin."
        ),
        &[parent],
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// A guide subsection for the pinned client whose sentences hold links: a setting word in the
/// destination of a link inside a leave-unset phrase, the phrase's `unset` as a link's text, and
/// a setting word in a destination before the phrase.
const LINKED_UNSET: &str = "\
# Start Azure Double

## Run the resource groups listener

#### Use a loopback endpoint

The client endpoint probes run azure-mgmt-resource 23.1.1.

Set `EXAMPLE_ENDPOINT_OVERRIDE` and leave `EXAMPLE_LEGACY_ENDPOINT` at its [default](https://example.com/settings) (unset).

Set nothing else: leave `EXAMPLE_OLD_HOST` [unset](https://example.com/defaults).

Set `EXAMPLE_TOKEN_SCOPE` per the [reference](https://example.com/settings), and leave `EXAMPLE_OLD_SCOPE` unset.
";

/// A leave-unset phrase is read without its link destinations and URLs, and with its link text,
/// as the setting words are: a setting word in a destination inside the phrase doesn't end it,
/// a link's text `unset` does, and one in a destination outside the phrase changes nothing. A
/// page that names no variable fails on the two settings alone, passes once it names them, and a
/// run pinned to contract 28 keeps passing it.
pub(crate) fn leave_unset_ignores_link_destinations() {
    let parent = "../../start-azure-double.md#run-the-resource-groups-listener";
    let tree = Tree::new("guides-setting-linked-unset");
    fs::write(tree.work().join(START), LINKED_UNSET).unwrap();
    let docs = page_with(
        &tree,
        &format!(" The [start guide]({parent}) runs the listener."),
        &[parent],
    );
    let failed = tree.check_under(Some(&shipped()), STEP, &docs, &[]);
    for setting in ["EXAMPLE_ENDPOINT_OVERRIDE", "EXAMPLE_TOKEN_SCOPE"] {
        failed.names(&format!(
            "write-service-docs: guide-setting-unmentioned: {setting} \
             (docs/start-azure-double.md#use-a-loopback-endpoint)"
        ));
    }
    for name in [
        "EXAMPLE_LEGACY_ENDPOINT",
        "EXAMPLE_OLD_HOST",
        "EXAMPLE_OLD_SCOPE",
    ] {
        assert!(!failed.stderr.contains(name), "{}", failed.stderr);
    }
    tree.check_under(Some("28"), STEP, &docs, &[]).passes(STEP);

    let tree = Tree::new("guides-setting-linked-unset-named");
    fs::write(tree.work().join(START), LINKED_UNSET).unwrap();
    let docs = page_with(
        &tree,
        &format!(
            " The [start guide]({parent}) runs the listener. Set `EXAMPLE_ENDPOINT_OVERRIDE` to \
             its origin and `EXAMPLE_TOKEN_SCOPE` to the token's scope."
        ),
        &[parent],
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

fn settings_table_guide(test: &str, rows: &str) -> (Tree, Value) {
    let tree = Tree::new(test);
    fs::write(
        tree.work().join(START),
        format!(
            "# Start Azure Double\n\n## Run the resource groups listener\n\n\
             #### Use a loopback endpoint\n\n\
             The client endpoint probes run azure-mgmt-resource 23.1.1.\n\n{rows}"
        ),
    )
    .unwrap();
    let parent = "../../start-azure-double.md#run-the-resource-groups-listener";
    let docs = page_with(
        &tree,
        &format!(" The [start guide]({parent}) runs the listener."),
        &[parent],
    );
    (tree, docs)
}

/// A parsed settings header applies only to the rows of its own table.
pub(crate) fn settings_table_headers_apply_to_body_rows() {
    let (tree, docs) = settings_table_guide(
        "guides-settings-table",
        "| Settings | Value |\n|---|---|\n| `EXAMPLE_ENDPOINT_OVERRIDE` | The origin. |\n\n\
         | Notes | Value |\n|---|---|\n| `EXAMPLE_OLD_HOST` | The previous origin. |\n",
    );
    let failed = tree.check_under(Some(&shipped()), STEP, &docs, &[]);
    failed.names(
        "write-service-docs: guide-setting-unmentioned: EXAMPLE_ENDPOINT_OVERRIDE \
         (docs/start-azure-double.md#use-a-loopback-endpoint)",
    );
    assert_eq!(
        failed
            .stderr
            .matches(": guide-setting-unmentioned: ")
            .count(),
        1,
        "{}",
        failed.stderr,
    );
    tree.edit(
        DOC,
        POINT,
        &format!("{POINT} Set `EXAMPLE_ENDPOINT_OVERRIDE`."),
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// Starting with a pipe does not make a line part of a settings table.
pub(crate) fn pipe_prefixed_text_does_not_supply_setting_headers() {
    let (tree, docs) = settings_table_guide(
        "guides-pipe-prefixed-setting-text",
        "| Settings | Value |\n| `EXAMPLE_OLD_HOST` | The previous origin. |\n",
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// A link destination does not make a Notes column a settings header.
pub(crate) fn setting_headers_ignore_link_destinations() {
    let (tree, docs) = settings_table_guide(
        "guides-settings-header-link",
        "[Notes](client-endpoints.md#settings) | Value\n--- | ---\n\
         `EXAMPLE_OLD_HOST` | The previous origin.\n",
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// An autolink after a tab does not hide a preceding settings label.
pub(crate) fn setting_headers_keep_labels_before_tab_separated_urls() {
    let (tree, docs) = settings_table_guide(
        "guides-settings-header-tab",
        "| Settings\t<https://example.com> | Value |\n|---|---|\n\
         | `EXAMPLE_ENDPOINT_OVERRIDE` | The origin. |\n",
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[]).names(
        "write-service-docs: guide-setting-unmentioned: EXAMPLE_ENDPOINT_OVERRIDE \
             (docs/start-azure-double.md#use-a-loopback-endpoint)",
    );
}

/// An autolink directly after punctuation does not hide the settings label.
pub(crate) fn setting_headers_keep_labels_adjacent_to_autolinks() {
    let (tree, docs) = settings_table_guide(
        "guides-settings-header-adjacent",
        "| Settings:<https://example.com> | Value |\n|---|---|\n\
         | `EXAMPLE_ENDPOINT_OVERRIDE` | The origin. |\n",
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[]).names(
        "write-service-docs: guide-setting-unmentioned: EXAMPLE_ENDPOINT_OVERRIDE \
         (docs/start-azure-double.md#use-a-loopback-endpoint)",
    );
}

/// Excluding an autolink does not join its surrounding text into a settings label.
pub(crate) fn setting_headers_keep_word_boundaries_at_autolinks() {
    let (tree, docs) = settings_table_guide(
        "guides-settings-header-autolink-boundary",
        "| Vari<https://example.com>ables | Value |\n|---|---|\n\
         | `EXAMPLE_OLD_HOST` | The previous origin. |\n",
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// The managed identity service, as a scope names it.
const IDENTITY: &str = "Managed identities for Azure resources";

/// The links of the corrected managed identity page's lines.
const IDENTITY_TARGETS: [&str; 6] = [
    "../../start-azure-double.md#run-the-managed-identity-listener",
    "../../start-azure-double.md#serve-the-imds-address",
    "../../start-azure-double.md#use-a-loopback-imds-endpoint",
    "https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference",
    "https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-the-azure-identity-client-library",
    "https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token",
];

/// A start guide with the managed identity listener's section, its loopback IMDS subsection, and
/// its App Service subsection, from the guide's real lines.
fn identity_guide() -> String {
    format!(
        "# Start Azure Double\n\n## Run the managed identity listener\n\n\
         `--managed-identity-origin <origin>` runs the listener.\n\n\
         ### Serve the IMDS address\n\n\
         Route `169.254.169.254` to the listener's address in an isolated network.\n\n\
         #### Use a loopback IMDS endpoint\n\n{START212}\n\n{START214}\n\n\
         #### Use App Service managed identity\n\n{START231}\n\n\
         {START233}\n{START234}\n{START235}\n{START236}\n{START237}\n"
    )
}

/// The managed identity guide's App Service subsection documents, for azure-identity 1.27.1,
/// `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` to set and four variables to leave unset. The
/// operator's corrected page, which names the two settings and links the loopback subsection,
/// passes. A page that names the client but not the two settings fails on each, and never on a
/// variable the guide says to leave unset, nor on one the page names.
pub(crate) fn settings_are_variables_guides_have_readers_set() {
    let mut scope = scope_of(IDENTITY);
    scope["clients"].as_array_mut().unwrap().push(json!({
        "language": "Python",
        "package": "azure-identity",
        "version": "1.27.1",
    }));
    let inputs = [("select-scope", &scope)];

    let tree = Tree::new("guides-setting-corrected");
    fs::write(tree.work().join(START), identity_guide()).unwrap();
    let docs = page_with(
        &tree,
        &format!("\n\n{PAGE24}\n\n{PAGE26}\n\n{PAGE28}"),
        &IDENTITY_TARGETS,
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &inputs)
        .passes(STEP);

    let tree = Tree::new("guides-setting-uncorrected");
    fs::write(tree.work().join(START), identity_guide()).unwrap();
    let docs = page_with(
        &tree,
        &format!(
            "\n\n{PAGE24}\n\nFor Python, azure-identity 1.27.1 uses `ManagedIdentityCredential`, \
             as the [token reference]({}) describes.",
            IDENTITY_TARGETS[5]
        ),
        &IDENTITY_TARGETS,
    );
    let failed = tree.check_under(Some(&shipped()), STEP, &docs, &inputs);
    for setting in ["IDENTITY_ENDPOINT", "IDENTITY_HEADER"] {
        failed.names(&format!(
            "write-service-docs: guide-setting-unmentioned: {setting} \
             (docs/start-azure-double.md#use-app-service-managed-identity)"
        ));
    }
    for name in [
        "AZURE_POD_IDENTITY_AUTHORITY_HOST",
        "IDENTITY_SERVER_THUMBPRINT",
        "MSI_ENDPOINT",
        "MSI_SECRET",
        "IMDS_ENDPOINT",
    ] {
        assert!(!failed.stderr.contains(name), "{}", failed.stderr);
    }
}

/// The start guide's stale line, line 8, in the section whose setext heading names the service.
const START_STALE: &str =
    "The shipped executable answers a valid request with `501 Not Implemented`.";

/// A start guide whose section for the service's listener, under a setext heading that names
/// the service, says on line 8 that a valid request gets `501` and on line 10 that the listener
/// has no provider route without a `501`, and gives `501` for an unknown path on line 12; and
/// whose section for another listener says it answers `501`, on line 16.
fn stale_start() -> String {
    format!(
        "# Start Azure Double\n\nRun the Azure Resource Manager listener\n---\n\n\
         `--arm-origin <origin>` runs the listener on a loopback origin.\n\n\
         {START_STALE}\n\n{START243}\n\n\
         A request for an unknown path gets `501 Not Implemented`.\n\n\
         ## Run the Blob Storage listener\n\n\
         A valid request to the Blob Storage listener answers `501`.\n"
    )
}

/// The stale part of the architecture table's row for the service's provider crate, on line 5.
const STALE_ROW: &str = "It serves no route, so the listener returns `501`.";

/// The architecture table's row for an unrelated listener, on line 6.
const STORAGE_ROW: &str = "| `azure-double-storage` | The Azure Storage provider. The Blob \
                           Storage listener answers `501`. |";

/// The line, 8, that names the service by a registry name.
const STALE_NAMED: &str = "The ARM listener answers `501` to every request.";

/// The line, 10, that names a route the build adds.
const STALE_ROUTE: &str =
    "A `PUT /subscriptions/{subscriptionId}/resourcegroups/{name}` request gets `501`.";

/// An architecture guide with the stale row on line 5, the unrelated row on line 6, the
/// stale lines on lines 8 and 10, a `501` for a route the build doesn't add on line 12, and a
/// `501` with the service's crate only in a link target on line 14.
fn stale_architecture() -> String {
    format!(
        "# Architecture\n\n| Crate | Role |\n|---|---|\n\
         | `azure-double-arm` | The Azure Resource Manager provider. {STALE_ROW} |\n\
         {STORAGE_ROW}\n\n{STALE_NAMED}\n\n{STALE_ROUTE}\n\n\
         A `GET /subscriptions/{{subscriptionId}}/providers` request gets `501`.\n\n\
         The [listener notes](https://example.com/azure-double-arm/listeners) say each \
         unstarted listener answers `501`.\n"
    )
}

/// The corrections to the stale lines: path, stale text, corrected text.
const CORRECTIONS: [(&str, &str, &str); 5] = [
    (
        ARCHITECTURE,
        STALE_ROW,
        "It serves the resource group routes.",
    ),
    (
        ARCHITECTURE,
        STALE_NAMED,
        "The ARM listener serves the resource group routes.\n\
         It answers `405` to a method a route doesn't accept.",
    ),
    (
        ARCHITECTURE,
        STALE_ROUTE,
        "A `PUT /subscriptions/{subscriptionId}/resourcegroups/{name}` request creates the group.",
    ),
    (
        START,
        START_STALE,
        "The shipped executable answers a valid request with the resource group.",
    ),
    (
        START,
        START243,
        "The listener validates requests and serves the resource group routes.",
    ),
];

/// A tree whose guides say the built service's routes are unserved.
fn stale_tree(test: &str) -> Tree {
    let tree = Tree::new(test);
    fs::write(tree.work().join(START), stale_start()).unwrap();
    fs::write(tree.work().join(ARCHITECTURE), stale_architecture()).unwrap();
    tree
}

/// The build implements the service's scenarios, so its provider serves the scope's routes. A
/// guide line that says a route is unserved or answers `501` fails with its path and line when
/// it names a route the build adds, or names no request path and names the service, by a
/// registry form or its provider crate, or lies in a section whose heading, setext too, names
/// it. A `501` for an unknown path, for a route the build doesn't add, for an unrelated
/// listener, or beside the service's crate only in a link target passes, as does a stale line
/// without a `501` or unserved marker. A run pinned to contract 28 keeps passing, and the
/// corrected lines pass.
pub(crate) fn guides_say_built_routes_are_served() {
    let tree = stale_tree("guides-stale");
    let docs = fixture(STEP);
    let failed = tree.check_under(Some(&shipped()), STEP, &docs, &[]);
    for line in [
        "docs/architecture.md:5",
        "docs/architecture.md:8",
        "docs/architecture.md:10",
        "docs/start-azure-double.md:8",
    ] {
        failed.names(&format!("write-service-docs: guide-stale: {line}"));
    }
    let stale = failed
        .stderr
        .lines()
        .filter(|line| line.contains(": guide-stale: "))
        .count();
    assert_eq!(stale, 4, "{}", failed.stderr);
    tree.check_under(Some("28"), STEP, &docs, &[]).passes(STEP);

    for (path, from, to) in CORRECTIONS {
        tree.edit(path, from, to);
    }
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// An escaped pipe keeps a subject's service name tied to its stale recommendation.
pub(crate) fn an_escaped_pipe_keeps_the_subject_with_its_recommendation() {
    let stale = "It serves no route.";
    let guide = format!(
        "# Architecture\n\n| Topic | Recommendation |\n|---|---|\n\
         | Provider \\| Azure Resource Manager | {stale} |\n"
    );
    only_the_stale_line(
        "guides-escaped-pipe",
        "Azure Resource Manager resource groups",
        &[(ARCHITECTURE, guide)],
        None,
        (
            "docs/architecture.md:5",
            ARCHITECTURE,
            stale,
            "It serves the resource group routes.",
        ),
    );
}

/// Each recommendation, including an extra cell, is associated with its subject.
pub(crate) fn table_claims_keep_recommendations_separate() {
    let guide = "# Architecture\n\n| Topic | First | Second |\n|---|---|---|\n\
                 | Other \\| provider | Azure Resource Manager serves routes. | \
                 Blob Storage serves no route. |\n\
                 | Other | Azure Resource Manager serves routes. Blob Storage serves no route. | \
                 Details. |\n\
                 | Azure Resource Manager | | | It serves no route. |\n";
    only_the_stale_line(
        "guides-separate-table-claims",
        "Azure Resource Manager resource groups",
        &[(ARCHITECTURE, guide.to_owned())],
        None,
        (
            "docs/architecture.md:7",
            ARCHITECTURE,
            "It serves no route.",
            "It serves resource groups.",
        ),
    );
}

/// A quoted row keeps its first cell with the recommendation when a later cell contains an escape.
pub(crate) fn block_quoted_table_keeps_its_subject_with_a_later_escaped_pipe() {
    let guide = "# Architecture\n\n## Providers\n\n\
                 > | Topic | Recommendation | Notes |\n\
                 > | --- | --- | --- |\n\
                 > | Azure Resource Manager | It serves no route. | Read \\| Write |\n";
    only_the_stale_line(
        "guides-quoted-table-escaped-pipe",
        "Azure Resource Manager resource groups",
        &[(ARCHITECTURE, guide.to_owned())],
        None,
        (
            "docs/architecture.md:7",
            ARCHITECTURE,
            "It serves no route.",
            "It serves resource groups.",
        ),
    );
}

/// A stale table recommendation is reported on its physical line with mixed endings.
pub(crate) fn guide_table_claims_keep_physical_lines_with_mixed_endings() {
    let stale = "It serves no route.";
    let guide = format!(
        "# Architecture\r\n\r\nIntro.\r\r| Topic | Recommendation |\n|---|---|\n\
         | Azure Resource Manager | {stale} |\n"
    );
    only_the_stale_line(
        "guides-mixed-ending-table",
        "Azure Resource Manager resource groups",
        &[(ARCHITECTURE, guide)],
        None,
        (
            "docs/architecture.md:7",
            ARCHITECTURE,
            stale,
            "It serves resource groups.",
        ),
    );
}

/// A bare CR followed by CRLF is two physical line breaks.
pub(crate) fn guide_table_claims_keep_bare_cr_before_crlf() {
    let stale = "It serves no route.";
    let guide = format!(
        "# Architecture\r\n\r\nIntro.\r\r\n| Topic | Recommendation |\n|---|---|\n\
         | Azure Resource Manager | {stale} |\n"
    );
    only_the_stale_line(
        "guides-bare-cr-before-crlf",
        "Azure Resource Manager resource groups",
        &[(ARCHITECTURE, guide)],
        None,
        (
            "docs/architecture.md:7",
            ARCHITECTURE,
            stale,
            "It serves resource groups.",
        ),
    );
}

/// Git edit hunks still use LF-based line numbers when a guide has bare carriage returns.
pub(crate) fn guide_edits_keep_git_lines_with_mixed_endings() {
    let tree = Tree::new("guides-mixed-ending-edit");
    let guide = "# Architecture\r\n\r\nIntro.\r\r| Topic | Recommendation |\n|---|---|\n\
                 | Azure Resource Manager | It serves no route. |\n\
                 | Blob Storage | It serves blobs. |\n";
    fs::write(tree.work().join(ARCHITECTURE), guide).unwrap();
    tree.commit_all();
    let mut build = fixture("build-the-fake");
    build["commit"] = json!(head(&tree));
    let inputs = [("build-the-fake", &build)];

    tree.edit(
        ARCHITECTURE,
        "It serves no route.",
        "It serves resource groups.",
    );
    tree.check_under(Some(&shipped()), STEP, &fixture(STEP), &inputs)
        .passes(STEP);

    tree.edit(ARCHITECTURE, "It serves blobs.", "It serves containers.");
    tree.check_under(Some(&shipped()), STEP, &fixture(STEP), &inputs)
        .names("write-service-docs: guide-edit-outside: docs/architecture.md:6");
}

/// A terminal service heading in a mixed Git line does not put an append in scope.
pub(crate) fn guide_edits_ignore_the_line_after_the_final_newline() {
    let tree = Tree::new("guides-mixed-ending-append");
    let heading = "## Azure Resource Manager\n";
    fs::write(
        tree.work().join(ARCHITECTURE),
        format!("# Architecture\n\nUnrelated.\r\r{heading}"),
    )
    .unwrap();
    tree.commit_all();
    let mut build = fixture("build-the-fake");
    build["commit"] = json!(head(&tree));
    let inputs = [("build-the-fake", &build)];
    tree.edit(
        ARCHITECTURE,
        heading,
        &format!("{heading}The listener serves the resource group routes.\n"),
    );
    tree.check_under(Some(&shipped()), STEP, &fixture(STEP), &inputs)
        .names("write-service-docs: guide-edit-outside: docs/architecture.md:4");
}

/// A setting after an escaped pipe stays associated with the recommendation that sets it.
pub(crate) fn an_escaped_pipe_keeps_a_setting_with_its_recommendation() {
    let guide = "# Start Azure Double\n\n## Run the resource groups listener\n\n\
                 #### Use a loopback endpoint\n\n\
                 azure-mgmt-resource 23.1.1 uses this setting.\n\n\
                 | Field | Recommendation |\n|---|---|\n\
                 | Primary \\| `EXAMPLE_ENDPOINT_OVERRIDE` | Set this value. \
                 Leave `EXAMPLE_OLD_HOST` unset. |\n";
    let tree = Tree::new("guides-escaped-pipe-setting");
    fs::write(tree.work().join(START), guide).unwrap();
    let parent = "../../start-azure-double.md#run-the-resource-groups-listener";
    let docs = page_with(
        &tree,
        &format!(" The [start guide]({parent}) runs the listener."),
        &[parent],
    );
    let failed = tree.check_under(Some(&shipped()), STEP, &docs, &[]);
    failed.names(
        "write-service-docs: guide-setting-unmentioned: EXAMPLE_ENDPOINT_OVERRIDE \
         (docs/start-azure-double.md#use-a-loopback-endpoint)",
    );
    assert!(
        !failed.stderr.contains("EXAMPLE_OLD_HOST"),
        "{}",
        failed.stderr
    );

    tree.edit(
        DOC,
        POINT,
        &format!("{POINT} Set `EXAMPLE_ENDPOINT_OVERRIDE`."),
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &[])
        .passes(STEP);
}

/// A code-span request path stays intact when the subject contains an escaped pipe.
pub(crate) fn an_escaped_pipe_keeps_a_request_path_with_its_claim() {
    let path = "`PUT /subscriptions/{subscriptionId}/resourcegroups/{name}`";
    let stale = "It serves no route.";
    let guide = format!(
        "# Architecture\n\n| Topic | Recommendation |\n|---|---|\n\
         | Routes \\| {path} | {stale} |\n"
    );
    only_the_stale_line(
        "guides-escaped-pipe-route",
        "Azure Resource Manager resource groups",
        &[(ARCHITECTURE, guide)],
        None,
        (
            "docs/architecture.md:5",
            ARCHITECTURE,
            stale,
            "The resource group route is served.",
        ),
    );
}

/// An edit to a row with an escaped-pipe subject stays within the service's guide text.
pub(crate) fn an_escaped_pipe_keeps_a_service_edit_in_scope() {
    let guide = "# Architecture\n\n| Topic | Recommendation |\n|---|---|\n\
                 | Provider \\| Azure Resource Manager | It serves no route. |\n\
                 | Blob Storage | It serves blobs. |\n";
    let tree = Tree::new("guides-escaped-pipe-edit");
    fs::write(tree.work().join(ARCHITECTURE), guide).unwrap();
    tree.commit_all();
    let mut build = fixture("build-the-fake");
    build["commit"] = json!(head(&tree));
    let inputs = [("build-the-fake", &build)];

    tree.edit(
        ARCHITECTURE,
        "It serves no route.",
        "It serves resource groups.",
    );
    tree.check_under(Some(&shipped()), STEP, &fixture(STEP), &inputs)
        .passes(STEP);

    tree.edit(ARCHITECTURE, "It serves blobs.", "It serves containers.");
    tree.check_under(Some(&shipped()), STEP, &fixture(STEP), &inputs)
        .names("write-service-docs: guide-edit-outside: docs/architecture.md:6");
}

/// Checks a tree with `guides` and a page that links `target`, for a build of `service`: it
/// fails only with `guide-stale` at `flagged`, the one stale line among the real ones, and
/// passes once `stale` in the guide at `path` reads `served`.
fn only_the_stale_line(
    test: &str,
    service: &str,
    guides: &[(&str, String)],
    target: Option<&str>,
    (flagged, path, stale, served): (&str, &str, &str, &str),
) {
    let tree = Tree::new(test);
    for (guide, text) in guides {
        fs::write(tree.work().join(guide), text).unwrap();
    }
    let docs = match target {
        Some(target) => page_with(
            &tree,
            &format!(" The [guide]({target}) describes it."),
            &[target],
        ),
        None => fixture(STEP),
    };
    let scope = scope_of(service);
    let inputs = [("select-scope", &scope)];
    let failed = tree.check_under(Some(&shipped()), STEP, &docs, &inputs);
    failed.names(&format!("write-service-docs: guide-stale: {flagged}"));
    let defects = failed
        .stderr
        .lines()
        .filter(|line| line.contains(": guide-"))
        .count();
    assert_eq!(defects, 1, "{}", failed.stderr);
    tree.edit(path, stale, served);
    tree.check_under(Some(&shipped()), STEP, &docs, &inputs)
        .passes(STEP);
}

/// Real guide lines that are already correct pass for a build of the service they mention, while
/// one stale line beside them fails, so the rules are live: the incident's corrected
/// architecture.md:135 and management.md:444, 454, and 497 for managed identity, with the page
/// linking the request log section; cli.md:177 and start-azure-double.md:332 for Key Vault;
/// start-azure-double.md:247 for Microsoft Entra ID; and xtask.md:121 and cli.md:177 for Azure
/// Resource Manager.
pub(crate) fn guide_lines_about_other_things_pass() {
    identity_lines_pass();
    key_vault_lines_pass();
    entra_lines_pass();
    resource_manager_lines_pass();
}

/// The incident's corrected architecture and management guide lines, for managed identity.
fn identity_lines_pass() {
    only_the_stale_line(
        "guides-real-identity",
        IDENTITY,
        &[
            (
                ARCHITECTURE,
                format!(
                    "# Architecture\n\n## Server\n\n{ARCH135}\n\n\
                     The managed identity listener answers `501` to a token request.\n"
                ),
            ),
            (
                MANAGEMENT,
                format!(
                    "# Management\n\n## Request log\n\n{MGMT444}\n\n{MGMT454}\n\n\
                     ## Troubleshoot a failing client\n\n{MGMT497}\n"
                ),
            ),
        ],
        Some("../../management.md#request-log"),
        (
            "docs/architecture.md:7",
            ARCHITECTURE,
            "answers `501` to a token request",
            "answers a token request",
        ),
    );
}

/// A CLI guide with main's client settings row, cli.md:177, in its table.
fn settings_guide() -> String {
    format!("# CLI\n\n## Print client settings\n\n| Field | Meaning |\n|---|---|\n{CLI177}\n")
}

/// Main's client settings row and HTTPS listener line, for Key Vault.
fn key_vault_lines_pass() {
    only_the_stale_line(
        "guides-real-key-vault",
        "Azure Key Vault secrets",
        &[
            (
                CLI,
                format!(
                    "{}\nThe Key Vault listener answers `501` to a secret request.\n",
                    settings_guide()
                ),
            ),
            (
                START,
                format!("# Start Azure Double\n\n## Serve a listener over HTTPS\n\n{MAIN332}\n"),
            ),
        ],
        None,
        (
            "docs/cli.md:9",
            CLI,
            "answers `501` to a secret request",
            "answers a secret request",
        ),
    );
}

/// Main's IMDS token row, in the managed identity listener's section, for Microsoft Entra ID.
fn entra_lines_pass() {
    only_the_stale_line(
        "guides-real-entra",
        "Microsoft Entra ID",
        &[(
            START,
            format!(
                "# Start Azure Double\n\n## Run the managed identity listener\n\n\
                 #### What the listener supports\n\n\
                 | Behavior | Result | Source | Evidence |\n|---|---|---|---|\n{MAIN247}\n\n\
                 The Entra listener answers `501` to a token request.\n"
            ),
        )],
        None,
        (
            "docs/start-azure-double.md:11",
            START,
            "answers `501` to a token request",
            "answers a token request",
        ),
    );
}

/// Main's benchmark row and client settings row, for Azure Resource Manager.
fn resource_manager_lines_pass() {
    only_the_stale_line(
        "guides-real-resource-manager",
        "Azure Resource Manager resource groups",
        &[
            (
                XTASK,
                format!(
                    "# xtask\n\n## cargo xtask bench\n\n| Case | Request |\n|---|---|\n\
                     {XTASK121}\n\nThe Azure Resource Manager listener answers `501`.\n"
                ),
            ),
            (CLI, settings_guide()),
        ],
        None,
        (
            "docs/xtask.md:9",
            XTASK,
            "listener answers `501`.",
            "listener serves resource groups.",
        ),
    );
}

/// The full ID of the commit at `HEAD` in the tree's copy.
pub(crate) fn head(tree: &Tree) -> String {
    git(tree, &["rev-parse", "HEAD"])
}

/// The defect for the change to the unrelated architecture row, line 6.
const OUTSIDE: &str = "write-service-docs: guide-edit-outside: docs/architecture.md:6";

/// From the build's commit, the docs step may change the guide text about the service: a
/// flagged line, grown to two lines; a stale line the check doesn't flag; a line deleted from,
/// or added to, a section whose heading names the service; and a page outside the guides. A
/// change to, or deletion of, another line, a guide file added uncommitted or committed, and,
/// when the build implements no scenario, any guide change, fails with its path and line, and
/// no line is stale then. A build commit the repository doesn't hold leaves edits unchecked,
/// and a run pinned to contract 28 doesn't check them.
pub(crate) fn guide_edits_stay_in_service_sections() {
    let tree = stale_tree("guides-edits");
    tree.commit_all();
    let mut build = fixture("build-the-fake");
    build["commit"] = json!(head(&tree));
    edits_about_the_service_pass(&tree, &build);
    edits_to_other_lines_fail(&tree, &build);
    edits_fail_when_nothing_is_built(&tree, &build);
    added_guides_fail(&tree, &build);
}

/// Corrects the stale lines, the unflagged one too, grows a flagged line, deletes a line from
/// and adds one to the start guide's section for the service, and changes the services index.
fn edits_about_the_service_pass(tree: &Tree, build: &Value) {
    for (path, from, to) in CORRECTIONS {
        tree.edit(path, from, to);
    }
    tree.edit(
        START,
        "`--arm-origin <origin>` runs the listener on a loopback origin.\n\n",
        "",
    );
    tree.edit(
        START,
        "gets `501 Not Implemented`.\n",
        "gets `501 Not Implemented`.\n\nThe listener also serves `GET /healthz`.\n",
    );
    tree.edit(
        "docs/services.md",
        "## Services\n",
        "## Services\n\nResource groups are served now.\n",
    );
    let inputs = [("build-the-fake", build)];
    tree.check_under(Some(&shipped()), STEP, &fixture(STEP), &inputs)
        .passes(STEP);
}

/// Changes, then deletes, the unrelated architecture row, and restores it.
fn edits_to_other_lines_fail(tree: &Tree, build: &Value) {
    let docs = fixture(STEP);
    let inputs = [("build-the-fake", build)];
    tree.edit(
        ARCHITECTURE,
        "The Blob Storage listener answers `501`.",
        "The Blob Storage listener serves blobs.",
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &inputs)
        .names(OUTSIDE);
    tree.check_under(Some("28"), STEP, &docs, &inputs)
        .passes(STEP);
    let mut missing = build.clone();
    missing["commit"] = json!("0123456789abcdef0123456789abcdef01234567");
    tree.check_under(
        Some(&shipped()),
        STEP,
        &docs,
        &[("build-the-fake", &missing)],
    )
    .passes(STEP);
    tree.edit(
        ARCHITECTURE,
        "The Blob Storage listener serves blobs.",
        "The Blob Storage listener answers `501`.",
    );

    tree.edit(ARCHITECTURE, &format!("{STORAGE_ROW}\n"), "");
    tree.check_under(Some(&shipped()), STEP, &docs, &inputs)
        .names(OUTSIDE);
    tree.edit(
        ARCHITECTURE,
        "It serves the resource group routes. |\n",
        &format!("It serves the resource group routes. |\n{STORAGE_ROW}\n"),
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &inputs)
        .passes(STEP);
}

/// The same guide changes, for a build that implements no scenario.
fn edits_fail_when_nothing_is_built(tree: &Tree, build: &Value) {
    let mut unbuilt = build.clone();
    for scenario in unbuilt["scenarios"].as_array_mut().unwrap() {
        scenario["status"] = json!("not-implemented");
    }
    let failed = tree.check_under(
        Some(&shipped()),
        STEP,
        &fixture(STEP),
        &[("build-the-fake", &unbuilt)],
    );
    failed.names("write-service-docs: guide-edit-outside: docs/architecture.md:5");
    failed.names("write-service-docs: guide-edit-outside: docs/start-azure-double.md:");
    assert!(!failed.stderr.contains("guide-stale"), "{}", failed.stderr);
}

/// Adds a guide file, uncommitted and then committed.
fn added_guides_fail(tree: &Tree, build: &Value) {
    let docs = fixture(STEP);
    let inputs = [("build-the-fake", build)];
    let added = "write-service-docs: guide-edit-outside: docs/extra.md:1";
    fs::write(
        tree.work().join("docs/extra.md"),
        "# Extra\n\nA guide the docs step adds.\n",
    )
    .unwrap();
    tree.check_under(Some(&shipped()), STEP, &docs, &inputs)
        .names(added);
    git(tree, &["add", "--all"]);
    git(
        tree,
        &["commit", "--quiet", "--no-verify", "--message", "Extra"],
    );
    tree.check_under(Some(&shipped()), STEP, &docs, &inputs)
        .names(added);
}
