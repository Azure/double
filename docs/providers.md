# Providers

A *provider* is a crate that emulates one Azure service. It implements the `Provider` trait from the [`azure-double-provider`](../crates/azure-double-provider/src/lib.rs) crate, which declares the provider's versioned HTTP routes, an optional command group for the `azure-double` command line, and the management operations that read or change its data. A provider crate registers itself with a [declaration](registry.md), and the server and the command line serve every declared provider the same way. Adding a provider changes neither the server, the command line, nor a list of providers.

## Providers in the executable

Each provider's pages for test authors are its [service guide](services.md), in its folder under `docs/services/`.

| Service | Code | In the `azure-double` executable | What it does |
|---|---|---|---|
| [Azure DevOps](services/azure-devops/README.md) | [azure-double-devops](../crates/azure-double-devops) | Yes; listener off by default | Runs local project, Git, and PR-extension workflows |
| [Azure Key Vault](services/key-vault/README.md) | [azure-double-keyvault](../crates/azure-double-keyvault) | Yes | Emulates the Azure Key Vault secrets data plane, and serves each created vault at its own local endpoint |
| Azure Storage | [azure-double-storage](../crates/azure-double-storage) | Yes; listener off by default | Declares the Blob host with no routes, so the listener answers `501` |
| [Microsoft Entra ID](services/entra/README.md) | [azure-double-entra](../crates/azure-double-entra) | Yes | Serves the local sign-in authority's flows and tokens |
| [Microsoft Graph](services/graph/README.md) | [azure-double graph](../crates/azure-double/src/graph.rs) | Yes | Serves the v1.0 directory reads and membership checks |
| Managed identity listener | None | Listener only | Refuses requests without the App Service secret or the IMDS `Metadata` header; otherwise answers `501`, because no provider serves its token routes |
| [Azure Resource Manager](services/arm/README.md) | [azure-double-arm](../crates/azure-double-arm/src/lib.rs) | Yes | Returns cloud metadata for Azure CLI registration. The Key Vault provider serves the Key Vault vault operations on this listener ([Vaults - Create Or Update, Vaults - Get and Vaults - Delete](services/key-vault/vaults.md)) |

## Add a provider

The steps for adding a provider to the `azure-double` executable are:

1. Create a crate under `crates/` that depends on `azure-double-provider`, and give it the workspace lints with `[lints] workspace = true`.
2. In the new crate, implement `Provider` for a type: `routes` returns the provider's routes, `handle` answers a request that matched one of them, and `command_group` returns the provider's command group, if it has one. If people or agents manage the provider's data, `management` declares those operations and `manage` runs them, as [management operations](#management-operations) describes. `serving` is a startup notification. The server calls it once with the hosts it is about to serve, after it reports that it's ready and before it accepts a connection. It must return promptly, so a provider that needs longer work, such as a background thread, starts that work there and returns. The server doesn't wait for work that a provider detaches when it shuts down, so that work must be safe to stop at any point. Commands that serve nothing create every provider too, so creating a provider starts no such work.
3. In `crates/azure-double/Cargo.toml`, add the new crate as a dependency.
4. In the new crate, write a `declaration()` function that returns a [declaration](registry.md#declare-a-service): the service's name, what it needs, what it offers, the hosts it serves, and how to build it. In the crate's `Cargo.toml`, add `[package.metadata.azure-double]` with `provider = true`, and in `crates/azure-double/Cargo.toml` add a path dependency on the crate. The `azure-double` build reads that key from each path dependency and calls `declaration()`, so no source file lists the provider.
5. Run `cargo run --locked -p azure-double -- --help`. If the provider has a command group, the help lists it after `portal`, and it lists the provider's management commands under `Management commands`.
6. Run `cargo run --locked -p azure-double -- start` and send a request to one of the provider's routes at the endpoint that the startup banner lists for the route's host. The provider's response comes back.

The [example provider's route list](../crates/azure-double-provider-example/src/lib.rs#L109) and [management declarations](../crates/azure-double-provider-example/src/manage.rs) show how a provider registers routes, a command group, and management operations. Its executable, [`azure-double-example`](../crates/azure-double-provider-example/src/main.rs), uses the same `azure_double::run` entry point as `azure-double`. The [contract tests](../crates/azure-double-provider-example/tests/contract.rs) and [start tests](../crates/azure-double-provider-example/tests/start.rs) exercise the example over HTTP and on the command line. The `azure-double` executable doesn't include it.

## Hosts

A *host* is one service that `azure-double start` serves. Every host but the managed identity listener is on `127.0.0.1`, the loopback address that only programs on the same machine can reach, `--bind` can move every one but the portal to other addresses, and `--portal-bind` can move the portal ([CLI guide](start-azure-double.md#choose-the-addresses-that-listeners-bind)). The managed identity listener listens on its origin's address, which can be `169.254.169.254`. A client reaches each Azure service at its own endpoint, such as `https://management.azure.com/` for Azure Resource Manager, so Azure Double gives each host its own listener, and a route answers only for its own host. The same path on another host matches nothing there. HTTPS hosts whose origins give the same port share one listener, which sends each request to the host whose name the request targets ([CLI guide](start-azure-double.md#share-a-port-among-https-services)). The following table lists the hosts and the listener that `azure-double start` runs for each one. The [listener table](start-azure-double.md) in the CLI guide lists what each listener serves, its default port, and the option that sets the port.

| Host | Listener |
|---|---|
| `Host::Portal` | Portal |
| `Host::ResourceManager` | Resource Manager |
| `Host::Authority` | Sign-in authority |
| `Host::Graph` | Microsoft Graph |
| `Host::KeyVault` | Key Vault |
| `Host::DevOps` | [Azure DevOps](services/azure-devops/README.md), off unless selected |
| `Host::Blob` | Blob Storage, off unless selected |
| `Host::AppConfiguration` | App Configuration, off unless selected |
| `Host::ManagedIdentity` | Managed identity: IMDS's `/metadata/identity/oauth2/token` (`IMDS_TOKEN_PATH`) and App Service's `/MSI/token` (`APP_SERVICE_TOKEN_PATH`) |

`azure-double start` runs `Host::DevOps` only with `--devops-port` or `--devops-origin`. It runs `Host::Blob` only with `--blob-port` or `--blob-origin`. It runs `Host::AppConfiguration` only with `--app-configuration-port` or `--app-configuration-origin`. It runs `Host::ManagedIdentity` only with `--managed-identity-origin`, as the [CLI guide](start-azure-double.md#run-the-managed-identity-listener) describes. The managed identity listener refuses an App Service request without its secret before a route sees it, so a route on `/MSI/token` serves only checked requests. `azure-double portal start` runs only `Host::Portal`. A listener speaks plain HTTP unless `start` gives it an [HTTPS origin](start-azure-double.md#serve-a-listener-over-https); the managed identity listener always speaks plain HTTP. The listener code hands each connection to the same request handling whatever byte stream carries it, so TLS changes only how a connection is accepted.

`Host::KeyVault` selects the Key Vault service listener. Its reported address identifies the service listener, not an individual vault. A provider can read the original request's `Host` header through `call.request.headers()`.

An *origin* is the scheme, host, and port advertised to clients. For example, the Resource Manager listener can advertise `http://localhost:7401/` while its socket binds to `127.0.0.1:7401`. Build response URLs, such as a discovery document's token endpoint or a list's next-page link, from `call.origins` rather than the request's `Host` header. `call.origins.get(host)` returns the advertised origin with the actual port, or `None` if the host isn't running.

### Call another host

A provider sometimes needs a document from another host while it answers a request. For example, a service that checks access tokens reads the sign-in authority's signing keys from its `jwks_uri`. `call.origins.fetch(url)` sends `GET url` to a running listener and returns the response, with its status, headers, and body. The provider needs no setting, environment variable, or certificate file of its own to make the call:

- **HTTPS.** `azure-double start` records the installation root, each operator's certificate from `--host-certificate`, and any additional roots in `call.origins`. With at least one HTTPS listener, `--trust-root <file>` adds PEM roots for that run. `fetch` trusts, for each name, what the listener presents for it. For a name an operator gave a certificate, that is exactly the operator's certificate while it's within its validity period, and no root. When the operator gave one for the exact name and one for a wildcard that covers it, `fetch` expects the exact name's, as the listener does. For any other name, it is a certificate that chains to one of the roots, and no operator's certificate. So the call succeeds without an entry in the system's trust store.
- **Plain HTTP.** `fetch` sends the request as it is.
- **Name resolution.** `fetch` connects to the address that `start` recorded for the listener, so the call performs no DNS lookup.

`fetch` refuses a URL whose scheme, host, and port aren't the origin of a running listener, or another name that listener serves for its host, without connecting. It does not infer a public or alternate origin. `call.origins.get(host)` still returns the host's own origin. `fetch` also refuses, without connecting, a URL whose host, port, path, or query a request line can't carry, such as one with a space or a line break, or a port that isn't only digits. Each step of the call times out after 5 seconds (`FETCH_TIMEOUT`), and a body over 1 MiB (`FETCH_LIMIT`) is an error. A response with any status, such as `404`, is `Ok`. The error names the URL and the problem, such as `can't fetch https://example.com/keys: its scheme, host, and port aren't the origin of a running Azure Double listener`.

The example provider's `GET /example/v1.0/fetch?url=<url>` route, on the Resource Manager host, answers with what `fetch` returned for `url`, or `502` with the error. Its [fetch tests](../crates/azure-double-provider-example/tests/fetch.rs) fetch the sign-in authority's discovery document over HTTPS and over plain HTTP, and fetch from a name served with an operator's certificate.

The [fetch trust tests](../crates/azure-double-provider-example/tests/fetch_pin.rs) check that, for a name with an operator's certificate, `fetch` refuses a certificate a root issued, and that, for any other name, it refuses an operator's certificate given for another name.

A provider that checks a token reads the sign-in authority's discovery document and signing keys with `call.origins.fetch_metadata(url)`, which returns the JSON body of a `200 OK` response and an error for any other status or body. For a running listener's URL it sends the request as `fetch` does. For any other URL, such as a test issuer outside Azure Double that an override or a provider's configuration names, it connects to IPv4 loopback at the URL's port and keeps the URL's host for the `Host` header and the TLS server name, so the request never leaves the machine. Over HTTPS it trusts what `call.origins.tls_client_config()` trusts, described next, and fails before it connects when nothing is trusted. Microsoft Graph and Key Vault both read authority metadata this way, so `--trust-root` is the one place to trust an outside issuer's root; each provider still decides which issuer, audience, and caller it accepts.

A provider that sends another request to a server outside Azure Double can't use `fetch`. It builds its own HTTPS client from `call.origins.tls_client_config()`, a `rustls::ClientConfig` (the crate re-exports `rustls`) that trusts every root and operator's certificate `start` recorded, so the provider still needs no trust setting of its own. Because the server isn't one of Azure Double's listeners, the client doesn't tie a certificate to the name it was given for. It accepts an operator's certificate, byte for byte, for any name the certificate lists and while it's within its validity period, and any other certificate only when it chains to a recorded root. Without anything to trust, as in plain-HTTP mode, it returns an error, so the client fails closed. The example provider's `GET /example/v1.0/own-client?url=<url>` route reads `url` with such a client. It connects only to `localhost`, a name under it, or a loopback address, and refuses any other host without resolving it. Its [trust tests](../crates/azure-double-provider-example/tests/trust.rs) check that it trusts the installation root, an operator's certificate, and a root an operator names, but not an intermediate in a `--host-certificate` file, refuses an operator's certificate once it expires or before it's valid, and refuses any other server before it sends a request. They also check that a provider's trust changes at the next start, along with the certificate the listener presents, when the installation root or a `--trust-root` file changes.

## Routes

A `Route` names one method and one path template on one host. The server reads every provider's routes once, when it starts. The following table lists the fields of a route.

| Field | Type | Meaning |
|---|---|---|
| `id` | `&'static str` | Names the route. `handle` receives it as `call.route`, so the provider knows which route matched. |
| `host` | `Host` | The listener that serves the route, as the [hosts](#hosts) section describes. |
| `method` | `http::Method` | The one method the route answers. |
| `path` | `&'static str` | The path template, such as `/v1.0/groups/{id}`. |
| `operation` | `Option<&'static str>` | The `operationId` that the route answers in the service's REST specification in [Azure REST API specifications](https://github.com/Azure/azure-rest-api-specs), such as `Some("GetSecret")`. Use `None` when the service has no specification there, as for Graph, Entra sign-in and the example provider, or when its specification doesn't define the route, as for cloud metadata. Several routes can answer one operation, such as a path and its trailing-slash alias, which a client sends although the specification lists only the path. |

When a route names an operation, the service's entry in the [service registry](services/services.yaml) pins the specification, and an HTTP test that sends the request has a `// covers: <short> <OperationId>` comment before its `#[test]` function, one comment per operation. [cargo xtask coverage](xtask.md#cargo-xtask-coverage) reports each named operation on the service's page, and `cargo xtask lint` fails when a named operation has no such test or the pinned specification defines it with another method or path.

A path template is a list of segments separated by `/`. A provider route segment can contain one `{name}` capture. A whole-segment capture matches any nonempty segment. A capture with literal text, such as `servicePrincipals(appId={id})`, matches only when the literal prefix and suffix match and the captured text between them is nonempty. The capture never spans `/`. A segment without a capture matches only itself. Resource Manager compares resource and resource group names without regard to case, except where its [naming rules](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules) note otherwise. On the Resource Manager host, Azure Double matches literals without regard to ASCII case, because the Resource Manager specification and its released clients spell the same segment in more than one case. The [resources specification at api-version 2024-11-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2024-11-01/resources.json#L462) writes `resourceGroups` in the path that lists a group's resources, and [`resourcegroups`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2024-11-01/resources.json#L529) in the resource group operations. Azure.ResourceManager 1.14.0 ([`ResourceGroupsRestOperations.cs`, line 45](https://github.com/Azure/azure-sdk-for-net/blob/20650984a4054fe812c415898c0593415c97da06/sdk/resourcemanager/Azure.ResourceManager/src/Resources/Generated/RestOperations/ResourceGroupsRestOperations.cs#L45)) and azure-mgmt-resource 26.0.0, which the Azure CLI uses ([`resources/operations/_operations.py`, line 76](https://github.com/Azure/azure-sdk-for-python/blob/39b88dfc36d00e03bb3f8637baa3fd9e2ac5377d/sdk/resources/azure-mgmt-resource/azure/mgmt/resource/resources/operations/_operations.py#L76)), send `resourcegroups` for a resource group. On every other host, literals match only in their own case. A capture keeps the case the client sent. The query string isn't part of the match. Management operation templates still require each capture to occupy a whole segment.

On the Resource Manager host, a template in the form Resource Manager [gives a resource ID](https://learn.microsoft.com/azure/azure-resource-manager/templates/template-functions-resource#resourceid), such as `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}`, also names a resource type. When the services start, the registry reads each such template into its resource type table, `Running::resource_types`. The table says which service serves each method on one resource, or on the collection, of a type at tenant, subscription or resource group scope. A nested type keeps every type segment, such as `Microsoft.KeyVault/vaults/secrets`, and a trailing-slash alias adds its route to the same entry. A template that ends with a type segment enters only with `GET`, which lists the collection ([Resource Manager list operations](https://github.com/Azure/typespec-azure/blob/b076b74d949ab415fff993dee63963287224be3d/website/src/content/docs/docs/howtos/ARM/resource-operations.md#resource-list-operations-get)); with `PUT`, `PATCH`, `DELETE` or `POST` it stays out. Resource Manager APIs send an action on a resource, such as one that manages its credentials, as a `POST` ([Resource Manager resource actions](https://github.com/Azure/typespec-azure/blob/b076b74d949ab415fff993dee63963287224be3d/website/src/content/docs/docs/howtos/ARM/resource-operations.md#resource-actions-post)), so a `GET` to a literal after a resource's name lists a nested type: `GET .../widgets/{widgetName}/listKeys` reads as the collection of `Contoso.Widgets/widgets/listKeys`. A template with a second `providers` segment after the namespace, in any letter case, stays out, such as an extension scope on a resource or `.../managementGroups/{groupId}/providers`. A service adds a type by declaring its routes and edits no other file. One service owns each type, as one resource provider defines the resource types of its namespace ([Azure resource providers and types](https://learn.microsoft.com/azure/azure-resource-manager/management/resource-providers-and-types)), and it may serve the type at several scopes, on a resource and on the collection. Two services that serve one type fail to start, with an error that names both services and the type, whatever the method, the target or the scope of each route. The table changes no answer: the server matches each request to a route as [matching order](#matching-order) describes.

### Versions

When a service puts its API version in the path, the version is a literal segment of the template, such as `v1.0` in `/v1.0/groups`. A request for a version that the provider doesn't declare matches no route and gets `501`.

When a service sends its API version as a query parameter, such as the `api-version` parameter of Azure Resource Manager, the template doesn't contain the version. The provider reads the parameter from `call.request.uri().query()` and answers a missing or unsupported version itself, with the status and error body that its service returns. For example, the example provider, which emulates no Azure service, answers `GET /example/items/{name}` without `api-version=2026-01-01` with `400` and a JSON error whose `code` is its own `MissingApiVersion` or `UnsupportedApiVersion`. A provider for an Azure service returns the status, error code, and message that the service's published contract and recorded responses show.

### Matching order

For each request, the server tries the routes of the request's listener in the order of the `providers()` list, and within one provider in the order that `routes` returns them. The first route whose template matches the path and whose method matches the request answers it. The following table shows how the server answers each kind of request.

| Request | Response |
|---|---|
| A path and method that match a route | The provider's response from `handle` |
| A path that matches one or more routes, with a method that none of them answers | `405` with the plain-text body `Method not allowed.` and an `Allow` header that lists the methods of those routes in declaration order, such as `GET, PUT` |
| A body larger than 16 MiB (16,777,216 bytes) on a matched route | `413` with the plain-text body `Request body too large.`, without a call to `handle`. The server reads and discards up to 64 MiB more of the body first, so a client that sends its whole body before it reads the answer gets the `413`. A client that sends `Expect: 100-continue` with a larger `Content-Length` gets the `413` before it sends the body. |
| A body that the server can't read on a matched route | `400` with the plain-text body `The request body could not be read.` |
| A path under `/api/management`, on the portal listener | The [management API](management.md), before any provider route. A provider can't declare a portal route there: Azure Double refuses to start and names the route. |
| A path that matches no route, on the portal listener | The portal's own pages and `/api/status`, as the [CLI guide](cli.md#start-the-portal) describes |
| A path that matches no route, on any other listener | `501` with `Content-Type: application/json` and the body `{"error":{"code":"NotImplemented","message":"Azure Double doesn't emulate GET /v1.0/groups."}}`, which names the request's method and path without its query |

Before the server answers `405`, `501`, or a portal error to a request that no route receives, it reads and discards up to 64 MiB of the request's body, so a client that sends its body after the headers gets the answer instead of a reset connection. A client that sends `Expect: 100-continue` gets the answer without sending the body.

A request that no route serves gets `501`, not `404`, because a client reads `404` as a resource that doesn't exist and may act on it. For example, [`az group exists`](https://github.com/Azure/azure-cli/blob/4c4fbeb41777f4dc1b74c6875cbc894f8ebfa582/src/azure-cli/azure/cli/command_modules/resource/commands.py#L316) calls the Azure SDK's resource group [`check_existence`](https://github.com/Azure/azure-sdk-for-python/blob/azure-mgmt-resource_23.2.0/sdk/resources/azure-mgmt-resource/azure/mgmt/resource/resources/v2022_09_01/operations/_operations.py#L10483), which returns `false` for a `404`. The body uses the error format of the [Azure REST API guidelines](https://github.com/microsoft/api-guidelines/blob/vNext/azure/Guidelines.md#handling-errors). The azure-core [retry policy](https://github.com/Azure/azure-sdk-for-python/blob/azure-core_1.32.0/sdk/core/azure-core/azure/core/pipeline/policies/_retry.py) retries `408`, `429`, `500`, `502`, `503`, and `504`, but not `501`, so a client reports the error at once.

A route answers only its own method. A `GET` route doesn't answer `HEAD`. If a provider needs `HEAD`, it declares a second route.

## Handle a call

The server calls `handle` with a `Call` for each request that matches one of the provider's routes, and sends the `Response` it returns without changing it. The provider sets the status, the headers, including `Content-Type`, and the body. For example, a provider can answer a long-running request with `202`, the `Location` to poll, and a `Retry-After` delay, or answer an error with its service's own error body. On a path that matches a route, the server itself writes only the plain-text `405`, `413`, and `400` responses in the [matching order](#matching-order) table. These responses, and the `501` for a path that matches no route, are Azure Double's own, not those of any Azure service. A provider that emulates how its service answers another method declares a route for that method and answers it in `handle`.

The 16 MiB body limit only bounds the memory that one request can take. Microsoft documents request bodies of up to 4 MB for an Azure Resource Manager [template and another 4 MB for its parameter file](https://learn.microsoft.com/azure/azure-resource-manager/templates/best-practices#template-limits), which the Azure CLI sends together in one deployment request. Microsoft also documents up to 4 MB for a Microsoft Graph [profile photo](https://learn.microsoft.com/graph/api/profilephoto-update). Because the limit is above these sizes, a provider receives these requests and answers an oversized one with its service's own error. Some services accept larger bodies, such as a Microsoft Graph [file upload](https://learn.microsoft.com/graph/api/driveitem-put-content) of up to 250 MB in one request. A route like that gets the server's `413` above 16 MiB, so the server doesn't serve it as the service does.

The following table lists what a `Call` holds.

| Member | Holds |
|---|---|
| `route` | The `id` of the route that matched |
| `params` | Every segment that the route's `{name}` segments captured, as `&[(&'static str, String)]` pairs of name and segment in template order, still percent-encoded as the client sent them |
| `param(name)` | The segment that `{name}` captured, still percent-encoded as the client sent it, or `None` if the route has no such segment |
| `request` | The request as an `http::Request<Bytes>`, with its body read in full |
| `origins` | The origin of every running host, as an `&Origins`, which the [hosts](#hosts) section describes. `origins.fetch(url)` calls another host, as [call another host](#call-another-host) describes. |
| `gate` | The one authorization point, as a `&Gate`. A provider that decides who may call it asks the gate, as [ask the authorization point](#ask-the-authorization-point) describes. |

`Call` is `#[non_exhaustive]`, so a field added later doesn't break a provider. A test that calls a provider without the server builds the call with `Call::new(route, params, request, origins, gate)` and passes `&Gate::standard()` for the gate.

`handle` is synchronous and runs on a thread of its own, so the server keeps answering other requests while it runs. A provider can therefore wait on another host, even its own listener, with `call.origins.fetch`. Calls on separate connections run at the same time, and a management operation can run while they do. `Provider` requires `Send + Sync`, so the compiler refuses a provider whose data two calls could change without synchronization. That rules out data races. Two calls can still both read an item and both write it, so a provider keeps its data in a store that checks each change against the version it read, such as the state engine's `Store`. The example provider's [concurrent test](../crates/azure-double-provider-example/tests/concurrent.rs) sends creates and reads from eight clients at once, with a management list running, and checks that every item is kept and that exactly one client creates an item they all race to create. Another test holds a call in `handle` on the example's `POST /example/v1.0/stored/{name}/wait` route, which waits until the item exists, and checks that management operations finish while the call is held and that the call answers only once a management operation creates the item.

### Ask the authorization point

A provider that decides who may call it keeps its own checks, because each service has its own tokens, challenges, and error bodies, and a released client depends on each. The provider no longer makes the final decision alone. It hands what its checks found to the core's one authorization point, and answers as the point's decision says.

1. Build a `Verdict` from what the checks found. `Verdict::Accepted(principal)` means they accepted the request and found the caller. Build the principal with `Principal::verified`. `Verdict::Refused(Refusal { response, stage, accept_all })` means they refused it. The `response` is the `401` or `403` that the service's released clients expect, the `stage` is `Stage::Authentication` or `Stage::Authorization`, and `accept_all` is the identity the request runs as if the authorizer overrides the refusal, or `None` when the provider can't serve a request without a caller it found.
2. Call `call.gate.decide(Ask { .. })`. The `Ask` also holds the `Plane`, which is `Plane::Control` or `Plane::Data`, the `Host`, the request, the action, and the scope. Until an authorizer defines a vocabulary of actions, the action is the provider's own name for the operation: Key Vault passes the permission's name, and Microsoft Graph passes the route's `id`.
3. Answer as the `Decision` says. `Decision::Allow { principal, reason }` means the request goes on as `principal`, and `Decision::Deny { response, reason }` means the provider sends `response`. `Decision` is `#[must_use]`, so the compiler warns about a provider that ignores one.

The authorizer an instance starts with, `Standard`, returns the provider's verdict unchanged. A request that the provider accepted goes on as the caller it found, and a request that it refused gets the provider's own response, with the status, headers, and body it wrote. A provider answers exactly as it did before it asked. Key Vault, Microsoft Graph and Resource Manager ask the gate this way.

### Read the service time

A provider that issues or checks anything with a lifetime, such as a token, an authorization code, a session, or a secret's expiry, reads the time from the instance's one [service clock](management.md#service-time), so `azure-double time` moves it with every other provider. The provider takes an `azure_double_ambient::ServiceClock` when it's created, keeps it, and calls `clock.now()` for the current service instant wherever it would read the time. A `ServiceClock` is a cheap handle: each clone reads and changes the same clock, without a lock.

The platform offers the clock as `CLOCK`. A provider's declaration calls `.needs(&CLOCK)` and passes the handle from `handles.require(&CLOCK)?` to its provider, as [`Example::declaration`](../crates/azure-double-provider-example/src/lib.rs) does. The fault rules, Activity Log, and `azure-double time` commands share that clock. The example's [managed identity tokens](../crates/azure-double-provider-example/src/token.rs) carry `iat`, `nbf`, and `exp` in service time. The example refuses a token outside its lifetime, or with an absent or unrepresentable `nbf` or `exp`, with `401` and an `invalid_token` challenge.

### Report resources under resource groups

A provider that keeps Resource Manager resources under resource groups tells the Resource Manager provider about them, so it doesn't delete a group that still holds one. Declare `.needs(&RESOURCES)` using `azure_double_provider::resources::RESOURCES`, which the platform supplies. In the declaration's builder, register an implementation of `Holdings` with `handles.require(&RESOURCES)?.register(name, holdings)`. Its `under(scope)` returns the `Admission` of each resource the provider holds whose resource ID is under `scope`: the group incarnation that admitted it and whether its write confirmed it; `resources::is_under` compares IDs segment by segment, percent-decoded and without regard to ASCII case, and `resources::group_of` reads a path's group the same way. [Key Vault's declaration](../crates/azure-double-keyvault/src/declaration.rs) registers its vaults this way. The Resource Manager asks again when a delete would finish, so a resource that a write confirms while the delete runs keeps the group when that write, or a later update that keeps its admission, tells the group so before the delete's end.

A provider needs no code of its own to refuse writes into a group whose delete is in progress. The Resource Manager registers its groups with the same index as `Scopes`, and the gate in each call asks them after the authorization point allows a control-plane `PUT` on the Resource Manager host. A `PUT` to a resource in such a group gets `409 ResourceGroupBeingDeleted` as the gate's `Decision::Deny`, with `Reason::Scope`, before the provider writes anything. A provider that [asks the authorization point](#ask-the-authorization-point) before it changes state and answers a denial with its response gets this refusal.

The gate's answer can be stale by the time the provider writes: a delete can start, or finish, between them, and the group can be created again. So a provider publishes a resource in a group inside `Resources::commit(id, publish, seal, retract)`, without a lock:

1. `commit` asks every `Scopes` with `enter`. It runs nothing if one refuses: `409 ResourceGroupBeingDeleted` while the delete runs, and `404 ResourceGroupNotFound` after it finished. Otherwise the group returns its incarnation, which is never reused, and `commit` gives the write its own number, `Admission::write`, which is never reused either.
2. `publish(admission)` is the one store write of the resource, which stores an `Admission` with it and returns that admission with what it wrote. `Admission::replacing` chooses it from the resource the write replaces: an update of a confirmed resource of the same incarnation keeps that resource's admission, confirmed and with the number of the write that confirmed it, and any other write stores its own, unconfirmed. The choice reads only the replaced resource, which the store write's compare-and-swap checks. A write admitted under an earlier incarnation than the resource it would replace, as `Admission::predates` tells, writes nothing and returns its own admission, which the group refuses in the next step, so a write admitted before the group was deleted and created again can't replace a resource of the new group.
3. `commit` asks every `Scopes` with `confirm`, about the stored admission. A group whose admitting incarnation is gone refuses with the same `404`, and `commit` calls `retract` with what `publish` returned. A group that keeps the write notes an unconfirmed admission's number on the group's entry. A kept confirmed admission removes the note of the write that confirmed the resource instead, if the entry still has it, so the resource counts from then on even while that write waits to tell the group.
4. `seal` marks the resource confirmed with a compare-and-swap on exactly the version `publish` wrote.
5. `commit` asks `confirm` again, with the stored admission confirmed, and on a refusal calls `retract` with what `seal` returned. A group that keeps the write removes its note, and the resource counts as a holding from then on.

`retract` removes the resource only if its version is still the one passed, so a newer write of the same resource survives. The Resource Manager doesn't wait for writes: a delete finishes at its end, and the request that first sees the end settles it with one rule, counting only confirmed resources whose write the group no longer notes. A provider's reads skip a resource for which `Resources::reachable(id, admission)` is `false`: one whose admission isn't confirmed, whose confirming write the group still notes, or whose admitting incarnation is gone. When a scope refuses, `commit` returns its response; answer the request with it. [Key Vault's vault `PUT`](../crates/azure-double-keyvault/src/vaults.rs) publishes this way; its `KeyVault::with_resources` keeps the index the declaration passes it.

Work that finishes on the service clock, such as a long-running operation, stays finished when the clock moves back. Record `clock.progress()` when the work starts, and ask a later `progress()` whether it `reached` the work's end since the recorded `version()`, as the [resource-group delete](../crates/azure-double-arm/src/resource_groups.rs) does.

### Read feature flags

Add `azure-double-flags` as a dependency and declare `.needs(&FEATURE_FLAGS)` using `azure_double_flags::FEATURE_FLAGS`. In the declaration's builder, pass `handles.require(&FEATURE_FLAGS)?` to the provider. This handle shares the instance's store with the [management API and commands](management.md#feature-flags). Each instance starts with its own store.

Keep the handle and call `Flags::is_on` when the provider needs the flag's current value. A Boolean saved at startup doesn't reflect later management changes.

### Send mail

A provider that tells a person something, such as an alert that fired, can send it to a [mailbox](mail.md) instead of to a real mail system. The provider takes an `azure_double_mail::Mailbox` in its constructor, keeps it, and calls `mailbox.deliver(draft)` where it has the message to send. A `Mailbox` is a cheap handle: each clone delivers to the same inboxes. The contract needs no change for a provider to send mail, and [Send mail from an emulator](mail.md#send-mail-from-an-emulator) shows the code. No provider sends mail.

## Command groups

A provider adds one command group to the `azure-double` command line by returning a `CommandGroup` from `command_group`. The following table lists its fields.

| Field | Meaning |
|---|---|
| `name` | The word that follows `azure-double`, such as `example` in `azure-double example greet` |
| `summary` | One line for the list of command groups in `azure-double --help` |
| `run` | A function that receives the arguments after the group's name and returns the exit status |

`azure-double --help` lists the built-in `directory`, `management`, and `portal` groups first, then each provider's group in the order of the `providers()` list, with the summaries aligned. The built-in `start` command, the `directory`, `management`, and `portal` groups, `--help`, and `--version` take precedence: a provider group with one of those names never runs. If two providers use the same name, the first one in the list runs. A management command takes precedence over a provider group when the arguments start with the command's noun, so `azure-double-example example item list` runs the example provider's management command and `azure-double-example example greet` runs its group.

The group answers its own `--help`. For an argument it doesn't accept, it calls `usage_error` with the problem, the argument and the group's help command. `usage_error` writes one line to standard error in the format that every `azure-double` command uses, and returns exit status `2`. For example, the example provider reports an unknown command like this:

```console
$ azure-double-example example nonesuch
Unknown example command or option "nonesuch". Run 'azure-double example --help' for usage.
```

## Management operations

A provider whose data a person or an agent changes, such as the users in a tenant, declares each change once as a management `Operation` from `management`, and runs it in `manage`. From that one declaration, Azure Double serves an HTTP request under `/api/management` on the portal listener, an `azure-double <noun> <verb>` command, and the request the portal sends, so the command line, the portal, and scripts make the same change and see the same state. A provider writes no command-line or HTTP code for an operation.

[Manage Azure Double](management.md#declare-management-operations-in-a-provider) lists the fields of an operation, the kinds of input, the checks Azure Double runs on every declaration when it starts, and how to regenerate the [management reference](management-reference.md).

Management handlers receive the advertised origins of running listeners in `Manage::origins`. A handler can use those origins to return a link to a local service or find out that an optional listener is off.
