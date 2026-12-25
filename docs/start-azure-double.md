# Start Azure Double

`azure-double start` runs the portal and each emulated Azure service in the foreground, each on its own TCP port unless HTTPS services [share a port](#share-a-port-among-https-services). By default, the portal and service listeners bind `127.0.0.1`; see the address options below. The portal speaks plain HTTP and advertises `127.0.0.1`. By default, Resource Manager, the sign-in authority, and Microsoft Graph speak HTTPS at `localhost`, with a certificate from the [installation root](manage-installation-root.md), and Key Vault and Azure DevOps speak plain HTTP at `localhost`. [`--addressing named`](#choose-the-addressing) serves Azure Double's own cloud instead, and an [origin option](#serve-a-listener-over-https) gives one service an HTTPS origin of its own. [Use the default addressing](#use-the-default-addressing) and [Use Azure Double's own cloud](#use-azure-doubles-own-cloud) set a machine up for each, step by step. Before any listener starts, the command imports each tenant document given with [`--seed` or `AZURE_DOUBLE_SEED`](#load-tenants-at-start). When every listener accepts connections, the command prints each address and the Azure CLI cloud registration, then waits. Press Ctrl+C, or send SIGINT or SIGTERM, to stop every listener; the command then exits with status `0`.

## Default ports

The following table lists the listeners. Each one uses a fixed port by default, so a cloud registered with the Azure CLI keeps working each time Azure Double starts. Set a port to `0` to let the operating system choose a free one.

| Listener | Serves | Default port | Option |
|---|---|---|---|
| Portal | The [portal](portal.md) pages and `/api/status` | 7400 | `--portal-port <port>` |
| Resource Manager | Azure Resource Manager, the control plane that creates and manages resources | 7401 | `--resource-manager-port <port>` |
| Sign-in authority | The Microsoft Entra sign-in authority, which signs users and applications in and issues their tokens | 7402 | `--authority-port <port>` |
| Microsoft Graph | Microsoft Graph, the API for directory objects such as users, groups, and applications | 7403 | `--graph-port <port>` |
| Key Vault | The Azure Key Vault service listener. The printed address identifies the listener, not an individual vault. | 7404 | `--key-vault-port <port>` |
| Azure DevOps | The [project, Git, and reviewer workflows](services/azure-devops/README.md) | Off unless selected | `--devops-port <port>` or `--devops-origin <https-origin>` |
| Blob Storage | The Azure Blob Storage data plane, as the [Azure Storage page](services/storage/README.md) describes. | Off unless selected | `--blob-port <port>` or `--blob-origin <https-origin>` |
| Queue Storage | The Azure Queue Storage data plane, for storage accounts created through [Resource Manager](services/storage/README.md#use-queue-storage-in-azure-double). | Off unless selected | `--queue-port <port>` or `--queue-origin <https-origin>` |
| App Configuration | The Azure App Configuration data plane. Its provider serves no routes, so it answers `501`. | Off unless selected | `--app-configuration-port <port>` or `--app-configuration-origin <https-origin>` |

Each listener serves the routes of the [providers](providers.md) built into the executable for its service. A path that no route matches gets `501` on every listener but the portal, which serves its own pages for it, as the [provider guide](providers.md#matching-order) describes.

## Read startup output

In this run, `timeout` sends SIGINT after two seconds, as Ctrl+C does:

```console
$ timeout --preserve-status -s INT 2 ./target/debug/azure-double start
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   https://localhost:7401/
  Sign-in authority  https://localhost:7402/
  Microsoft Graph    https://localhost:7403/
  Key Vault          http://localhost:7404/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery
  az cloud set --name AzureDouble

Press Ctrl+C to stop.
$ echo "exit $?"
exit 0
```

For scripts, `--output json` writes one JSON object when every listener is ready, instead of the banner. `endpoints` gives the URLs to pass to clients. Each `hosts` entry gives the service, scheme, advertised host, port, and `bind` array of socket addresses. When `start` imports [seeds](#load-tenants-at-start), `tenants` lists them. Port `0` chooses a different port on each run. A port option serves its listener over plain HTTP at `localhost`, so every service in this run speaks plain HTTP.

```console
$ ./target/debug/azure-double start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --output json
{"endpoints":{"authority":"http://localhost:62785/","graph":"http://localhost:62786/","keyVault":"http://localhost:62787/","portal":"http://127.0.0.1:62783/","resourceManager":"http://localhost:62784/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":62783,"scheme":"http","service":"portal"},{"bind":["127.0.0.1"],"host":"localhost","port":62784,"scheme":"http","service":"resourceManager"},{"bind":["127.0.0.1"],"host":"localhost","port":62785,"scheme":"http","service":"authority"},{"bind":["127.0.0.1"],"host":"localhost","port":62786,"scheme":"http","service":"graph"},{"bind":["127.0.0.1"],"host":"localhost","port":62787,"scheme":"http","service":"keyVault"}],"ready":true}
```

Selecting the Azure DevOps listener adds `endpoints.devOps`. With `--devops-port`, it speaks plain HTTP and advertises `127.0.0.1`. Its HTTPS origin follows the same local-only rules as the other service listeners.

Selecting the Blob Storage listener with `--blob-port` or `--blob-origin` adds `endpoints.blob`, and selecting the Queue Storage listener with `--queue-port` or `--queue-origin` adds `endpoints.queue`. [Fault rules](management.md#fault-rules) and the [request log](management.md#request-log) name them by the host names `blob` and `queue`.

Selecting the App Configuration listener adds `endpoints.appConfiguration`, and fault rules and the request log call it `appConfiguration`.

## Fix startup errors

The command binds every listener before it prints anything. If one can't bind, it closes the listeners it already bound, writes the reason and the option that moves that listener to standard error, and exits with status `1`. A [seed](#load-tenants-at-start) that can't be imported also exits with status `1`, before any listener starts. In this run, another `azure-double start` already uses the default ports:

```console
$ ./target/debug/azure-double start --portal-port 0 --authority-port 0 --graph-port 0
Port 7401 is already in use, so the Resource Manager listener can't start. Stop the program that uses it, or choose another port with --resource-manager-port.
$ echo "exit $?"
exit 1
```

An unknown option, a missing value, an invalid port, two listeners given the same port other than `0`, an output format other than `json`, or an empty `--seed` value exits with status `2`, as other [usage errors](cli.md#usage-errors) do. Run `azure-double start --help` to list the options. The defaults count, so `--graph-port 7400` clashes with the portal:

```text
--portal-port and --graph-port both choose port "7400". Run 'azure-double start --help' for usage.
```

## Load tenants at start

`--seed <document>` gives a [tenant document](management.md#tenants) that `start` imports before any listener starts, so the first request to the sign-in authority finds the tenant. Repeat `--seed` to import more than one document. `start` imports them in the order given, so a later document with the same organization ID replaces an earlier one. The banner lists each seeded tenant, its authority address, and the users who can sign in to it. Those users are the ones whose `accountEnabled` is `true`, whose `userPrincipalName` isn't empty, and whose `userType` is `Member`, or `Guest` with a password in the document; the list leaves out every other user. Under the users, the banner prints the `changes` that [`tenant import`](management.md#tenants) prints: each field the import stores in another form than the document gives it. It prints nothing there when the tenant holds the document as given. This run starts with the fictional Contoso tenant that the directory's tests use, whose import changes its certificate and its member addresses:

```console
$ ./target/debug/azure-double start --seed crates/azure-double-directory/tests/seed/contoso.json
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   https://localhost:7401/
  Sign-in authority  https://localhost:7402/
  Microsoft Graph    https://localhost:7403/
  Key Vault          http://localhost:7404/

Seeded tenants and the users who can sign in to them:

  Contoso Harness
    Tenant     96105bea-7666-4165-8e4e-220407addb9b
    Authority  https://localhost:7402/96105bea-7666-4165-8e4e-220407addb9b
    Users      alex.admin@contoso.example
               gina.guest_fabrikam.example#EXT#@contoso.example
               nora.nested@contoso.example
               riley.reader@contoso.example
    changes:
      {
        "applications[0].keyCredentials[0].customKeyIdentifier": "added",
        "applications[0].keyCredentials[0].key": "changed",
        "groups[0].members@odata.bind[0]": "changed",
        "groups[0].members@odata.bind[1]": "changed",
        "groups[1].members@odata.bind[0]": "changed",
        "groups[2].members@odata.bind[0]": "changed",
        "groups[2].members@odata.bind[1]": "changed",
        "groups[3].members@odata.bind[0]": "changed"
      }

...
Press Ctrl+C to stop.
```

With `--output json`, `tenants` lists the same tenants, each with its `tenant` ID, `displayName`, `authority` address, `users` array, and `changes` object. `changes` has the shape that `tenant import --output json` gives it, and is `{}` when the tenant holds the document as given. The banner, like the [management commands](management.md), shows a control character in a seeded name as an escape such as `\n` or `\u{1b}`, so a name can't add a row to the banner or act on the terminal. `--output json` gives each name as the seed does.

From another terminal, `tenant list` shows the seeded tenant while `start` runs:

```console
$ ./target/debug/azure-double tenant list
TENANT                                DISPLAY-NAME     USERS  GROUPS  APPLICATIONS  SERVICE-PRINCIPALS  APP-ROLE-ASSIGNMENTS  OAUTH2-PERMISSION-GRANTS  SUBSCRIPTIONS  ETAG
96105bea-7666-4165-8e4e-220407addb9b  Contoso Harness  4      4       2             3                   2                     1                         0              "1"
```

Without `--seed`, `start` imports the documents that the `AZURE_DOUBLE_SEED` environment variable lists, in order. Separate them as `PATH` separates folders: with `:` on Linux and macOS, and `;` on Windows. Set the variable once, for example in a shell profile or a dev container's environment, and each `start` imports the same tenants. Any `--seed` replaces the variable for that run instead of adding to it. When the variable is unset or empty, `start` imports no seed:

```console
$ export AZURE_DOUBLE_SEED=crates/azure-double-directory/tests/seed/contoso.json
$ ./target/debug/azure-double start
Azure Double is running on this machine. It never stands in for Azure in production.
...
Seeded tenants and the users who can sign in to them:

  Contoso Harness
...
Press Ctrl+C to stop.
```

A seed passes the same checks as `azure-double tenant import`, with these differences:

- A seed replaces a tenant that has the same ID without `--if-match`.
- The 16 MiB limit on a management request's body doesn't apply.
- An error gives the seed file's path.
- `start` reports the changes the import makes in the banner, under the tenant, and in the tenant's `changes` in `tenants` with `--output json`, instead of in an import reply.

A seed that can't be read or imported stops `start` before any listener starts. Standard error gives the seed, the problem, and how to start without the seed: take it out of `--seed`, or out of `AZURE_DOUBLE_SEED` when the variable lists it. The command exits with status `1`. A problem with a field gives the field's path and may quote the field's value, unless the field holds a password or a client secret. For example, when the seed doesn't exist:

```console
$ ./target/debug/azure-double start --seed missing.json
Azure Double can't import the seed missing.json. The file can't be read. Check that it exists and that you can read it. To start without it, take it out of --seed.
$ echo "exit $?"
exit 1
```

`start` imports seeds into the tenant store of the `directory` service. When no service that starts keeps tenants, such as when `--service` names only services that don't need the directory, `start` refuses a seed the same way and says to leave it out.

Sign-in needs the `authority` service too. `--service graph`, for example, starts the directory but not the authority, so `start` imports the seed and lists the tenant and its users, but the banner's `Authority` row says `not running; add --service authority to sign in` instead of giving an address, and `--output json` gives the tenant's `authority` as `null`. The authority's listener still binds, and answers each request with HTTP 503 until a start that includes the `authority` service. A build without the `authority` service reports its seeded tenants the same way, with `not running; this build has no authority service` in the `Authority` row, even when another of its providers serves routes on the authority's listener: only the `authority` service signs users in.

Azure Double keeps its tenants in memory, so they last only until it stops. Each `start` imports its seeds again, so give the same `--seed` to each `start`, or set `AZURE_DOUBLE_SEED` once.

## Run the managed identity listener

A managed identity lets code on an Azure resource get tokens without a secret of its own: the code asks an endpoint on the resource, and the Azure SDKs' managed identity credentials find that endpoint the way the resource's documentation describes. `--managed-identity-origin <origin>` runs a plain-HTTP listener that checks request headers on both token paths used by the [Azure SDKs](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview).

The installed `azure-double` executable includes no provider for either path. A token request that passes the listener's header check returns `501 Not Implemented` with a JSON error body. The setup below configures the listener, not a token issuer.

| Endpoint | Path | Where a client finds it |
|---|---|---|
| The Azure Instance Metadata Service (IMDS) token endpoint of a virtual machine | `/metadata/identity/oauth2/token` | `http://169.254.169.254` ([How to use managed identities on a VM to get a token](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http)), unless `AZURE_POD_IDENTITY_AUTHORITY_HOST` is set, as the [client table](#use-app-service-managed-identity) shows |
| The App Service and Azure Functions token endpoint | `/MSI/token` | `IDENTITY_ENDPOINT`, with the secret `IDENTITY_HEADER` sent as the `X-IDENTITY-HEADER` request header ([REST endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference)) |

The listener's host is `managedIdentity`, the name that [fault rules](management.md#fault-rules) and the [request log](management.md#request-log) use. A [provider](providers.md) issues tokens through routes on `Host::ManagedIdentity`.

The [example provider's start tests](../crates/azure-double-provider-example/tests/start.rs) verify synthetic token responses for IMDS (`api-version=2018-02-01`) and App Service (`api-version=2019-08-01`) by sending HTTP requests to `azure-double-example` on loopback. Run them from the repository root with `cargo test --locked -p azure-double-provider-example --test start`. The managed identity tests in that suite launch the example executable with these arguments:

```sh
azure-double-example start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --managed-identity-origin http://127.0.0.1:0 --managed-identity-header synthetic-secret --output json
```

These are example-only HTTP tests. The separate [client endpoint probes](client-endpoints.md#run-the-probes) use a stand-in, not either executable, and their IMDS cases use an endpoint override rather than the fixed IMDS address.

Before a provider sees an IMDS token request, the listener checks its `Metadata` header. A request without `Metadata: true`, in lowercase, gets the `400` that IMDS documents for it, `bad_request_102` ([HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)), and the request log records it as answered by `metadata-header`:

```json
{"error":"bad_request_102","error_description":"Required metadata header not specified"}
```

The origin is `http://<address>` or `http://<address>:<port>`, with no path. The port defaults to `80`, IMDS's port, and `0` lets the operating system choose one. `<address>` is an IPv4 loopback address, such as `127.0.0.1`, or `169.254.169.254`. Any other origin is a usage error.

#### Serve the IMDS address

Clients that use the fixed IMDS address send requests to `169.254.169.254` port `80`. The listener can bind that address only if a local interface already has it. Azure Double never adds the address, and the shipped executable has no token provider: a valid token request returns `501 Not Implemented`. Keep `AZURE_POD_IDENTITY_AUTHORITY_HOST` unset when testing the fixed address. When no interface has that address, `start` exits with status `1`:

```text
The managed identity listener can't listen on 169.254.169.254, because no network interface here has that address. Add the address first, as 'azure-double start --help' describes, or choose a loopback origin with --managed-identity-origin.
```

In a container, give the address to Azure Double's container on an internal network, and run the clients in containers on the same network. Nothing changes on the host. With Podman:

```console
$ podman network create --internal --subnet 169.254.169.0/24 imds
$ podman run -d --name azure-double --network imds --ip 169.254.169.254 <image> azure-double start --managed-identity-origin http://169.254.169.254 --output json
$ podman run --rm --network imds <client image> <client command>
```

`--internal` keeps the network off every other network, including the internet. A client container on the network reaches `http://169.254.169.254/metadata/identity/oauth2/token` as it would on a virtual machine. Port `80` is below 1024, so Azure Double's process needs root inside its container, as above, or the `CAP_NET_BIND_SERVICE` capability.

On an Azure Linux 4 host without containers, an administrator adds the address to the loopback interface with `sudo ip address add 169.254.169.254/32 dev lo`, from the `iproute` package (`sudo dnf install iproute`), and removes it with `sudo ip address del 169.254.169.254/32 dev lo`. This step was checked only in a container: as root, with the `NET_ADMIN` capability, in the Azure Linux 4 core image `mcr.microsoft.com/azurelinux/core:4-2026120601`, where it let the listener start on `169.254.169.254`. Don't add the address on an Azure virtual machine, where it would hide the real IMDS.

#### Use a loopback IMDS endpoint

For a client that reads `AZURE_POD_IDENTITY_AUTHORITY_HOST`, start Azure Double with `--managed-identity-origin http://127.0.0.1:0 --output json` and set that variable in the client to the `endpoints.managedIdentity` origin from the output, without the trailing slash. Leave the App Service and other managed identity settings below unset so the client selects IMDS. This configures the listener without changing an interface. The shipped executable returns `501 Not Implemented` for a valid token request.

The [client endpoint probes](client-endpoints.md) obtained tokens from a stand-in using this loopback override with MSAL.NET 4.93.0, Azure.Identity 1.21.0 for .NET, MSAL Python 1.40.0, and azure-identity 1.27.1 for Python. The probes use the managed identity clients directly, not a default credential chain. They show that those versions read the override and accept a token response over loopback HTTP. They don't establish support for other clients or configurations.

#### Use App Service managed identity

The listener checks every request to `/MSI/token` before any provider sees it. A request whose `X-IDENTITY-HEADER` isn't the listener's secret gets `401`, which the request log records as answered by `identity-header`. App Service documents no error body, so the body is the managed identity token error that Microsoft documents for a malformed request, `invalid_request` ([HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)), in the OAuth 2.0 error fields ([RFC 6749, section 5.2](https://www.rfc-editor.org/rfc/rfc6749#section-5.2)):

```json
{"error":"invalid_request","error_description":"The X-IDENTITY-HEADER header doesn't match IDENTITY_HEADER."}
```

The secret is 32 random hexadecimal digits, new each start, unless `--managed-identity-header <secret>` gives one: printable ASCII with no spaces. A test that sets its client's environment before Azure Double starts gives the value it set. The banner prints the two settings after the Azure CLI commands, and `--output json` gives them as `managedIdentity.appService`:

```console
$ ./target/debug/azure-double start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --managed-identity-origin http://127.0.0.1:0 --managed-identity-header synthetic-secret --output json
{"endpoints":{"authority":"http://localhost:62790/","graph":"http://localhost:62791/","keyVault":"http://localhost:62792/","managedIdentity":"http://127.0.0.1:62793/","portal":"http://127.0.0.1:62788/","resourceManager":"http://localhost:62789/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":62788,"scheme":"http","service":"portal"},{"bind":["127.0.0.1"],"host":"localhost","port":62789,"scheme":"http","service":"resourceManager"},{"bind":["127.0.0.1"],"host":"localhost","port":62790,"scheme":"http","service":"authority"},{"bind":["127.0.0.1"],"host":"localhost","port":62791,"scheme":"http","service":"graph"},{"bind":["127.0.0.1"],"host":"localhost","port":62792,"scheme":"http","service":"keyVault"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":62793,"scheme":"http","service":"managedIdentity"}],"managedIdentity":{"appService":{"IDENTITY_ENDPOINT":"http://127.0.0.1:62793/MSI/token","IDENTITY_HEADER":"synthetic-secret"}},"ready":true}
```

Set `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` to those values in the client's environment. Leave `IDENTITY_SERVER_THUMBPRINT`, `MSI_ENDPOINT`, `MSI_SECRET`, and `IMDS_ENDPOINT` unset: with them, the clients choose Service Fabric, Cloud Shell, or Azure Arc instead of App Service. For IMDS, leave all six variables unset. Set `AZURE_POD_IDENTITY_AUTHORITY_HOST` only when [using a loopback IMDS endpoint](#use-a-loopback-imds-endpoint). The clients read these variables:

| Client | Managed identity source | Reads |
|---|---|---|
| Azure.Identity for .NET, through MSAL.NET 4.93.0 (`Microsoft.Identity.Client`) | [`AppServiceManagedIdentitySource.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/AppServiceManagedIdentitySource.cs), [`ImdsManagedIdentitySource.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs) | `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` for App Service; `AZURE_POD_IDENTITY_AUTHORITY_HOST` for IMDS, in place of `http://169.254.169.254` |
| azure-identity 1.27.1 for Python | [`_credentials/managed_identity.py`](https://github.com/Azure/azure-sdk-for-python/blob/azure-identity_1.27.1/sdk/identity/azure-identity/azure/identity/_credentials/managed_identity.py), [`_credentials/imds.py`](https://github.com/Azure/azure-sdk-for-python/blob/azure-identity_1.27.1/sdk/identity/azure-identity/azure/identity/_credentials/imds.py) | The same, through MSAL Python |
| MSAL Python 1.40.0 (`msal`) | [`managed_identity.py`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/v1.40.0/msal/managed_identity.py) | `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` for App Service; `AZURE_POD_IDENTITY_AUTHORITY_HOST` for IMDS, in place of `http://169.254.169.254` |

The [client endpoint probes](client-endpoints.md) obtained tokens from stand-ins using the IMDS endpoint override and the App Service settings. The shipped executable checks the request headers, then returns `501 Not Implemented` for a valid token request.

#### What the listener supports

The listener validates requests. Token issuance requires a provider route, which the shipped executable does not include.

| Behavior | Status | Source | Released clients |
|---|---|---|---|
| Accepts IMDS token requests at `http://169.254.169.254/metadata/identity/oauth2/token` | Valid requests return `501 Not Implemented` without a provider | [Get a token using HTTP](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http) | Azure.Identity 1.21.0 with MSAL.NET 4.93.0 and azure-identity 1.27.1 with MSAL Python 1.40.0 in the [stand-in probes](client-endpoints.md) |
| Answers an IMDS token request without `Metadata: true` with `400` and `bad_request_102` | Implemented and tested | [HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference) | None |
| Accepts App Service token requests at `IDENTITY_ENDPOINT` that carry `IDENTITY_HEADER` as `X-IDENTITY-HEADER` | Valid requests return `501 Not Implemented` without a provider | [REST endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) | Azure.Identity 1.21.0 with MSAL.NET 4.93.0 in the [stand-in probes](client-endpoints.md) |
| The status and body of an App Service token request with a missing or wrong `X-IDENTITY-HEADER` | Unresolved: App Service documents no error response. The listener answers `401` with `invalid_request`, the VM page's [HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference) | None for App Service | Azure.Identity 1.21.0 with MSAL.NET 4.93.0, which reads `error` and `error_description` from [`ManagedIdentityErrorResponse.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ManagedIdentityErrorResponse.cs) |
| IMDS requests sent to the address in `AZURE_POD_IDENTITY_AUTHORITY_HOST` | Loopback listener implemented; the [client probes](client-endpoints.md) tested the override against a stand-in. Microsoft Learn doesn't document the variable. | [MSAL.NET 4.93.0](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs), [MSAL Python 1.40.0](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/v1.40.0/msal/managed_identity.py) | MSAL.NET 4.93.0, Azure.Identity 1.21.0, MSAL Python 1.40.0, and azure-identity 1.27.1 in the stand-in probes |

## Choose the addressing

`--addressing` chooses how `start` names the services that have neither a port option nor an origin option. Both setups serve Resource Manager, the sign-in authority, and Microsoft Graph over HTTPS, and Azure Double's own cloud serves Key Vault over HTTPS too, with a certificate that `start` issues from the [installation root](manage-installation-root.md) and keeps in Azure Double's own state. [`azure-double status`](cli.md#check-readiness) reports whether this machine is ready for the running instance's addressing: whether the system trust store holds the root and whether each served name other than `localhost` and IP addresses, and a sample name under the [vault names](services/key-vault/vaults.md), resolves to loopback.

| Setup | Option | Resource Manager | Sign-in authority | Microsoft Graph | Key Vault | Identities |
|---|---|---|---|---|---|---|
| The default | `--addressing localhost` | `https://localhost:7401/` | `https://localhost:7402/` | `https://localhost:7403/` | `http://localhost:7404/` | The public cloud's, such as the Resource Manager audience `https://management.core.windows.net/`; the cloud is named `AzureDouble` |
| Azure Double's own cloud | `--addressing named` | `https://management.<suffix>:7401/` | `https://login.<suffix>:7402/` | `https://graph.<suffix>:7403/` | `https://<vault>.vault.<suffix>:7404/` | Derived from the suffix, such as the Resource Manager audience `https://management.<suffix>/`; the cloud is named after the suffix |

`--name-suffix <suffix>` chooses the suffix of Azure Double's own cloud. It defaults to `azure-double.localhost` and must end in `.localhost`. Each suffix names its own cloud, so two instances with different suffixes register as different clouds. The suffix also bounds the [origin options](#serve-a-listener-over-https): every origin uses `localhost`, `127.0.0.1`, or a name under the suffix.

`--addressing` doesn't name the opt-in listeners, Azure DevOps, Blob Storage, Queue Storage, and App Configuration: under either addressing, each keeps the address its own port or origin option gives, such as `localhost`. In Azure, Blob Storage, Queue Storage, and App Configuration are named per resource, such as `<account>.blob.core.windows.net`, `<account>.queue.core.windows.net`, and `<store>.azconfig.io`, so their names under the suffix belong with each service's double.

Azure Double's own cloud needs a client whose resolver sends every `*.localhost` name to this machine on its own, as [RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.3) lets resolvers do. `start` never changes the hosts file, a resolver, a trust store, or a client's configuration, and it prints the same on a machine that's ready for its addressing as on one that isn't; `azure-double status` reports what's missing. A client without native `*.localhost` resolution uses the default.

In this run, `start --addressing named` serves Azure Double's own cloud under `azure-double.localhost`, and `GET /metadata/endpoints` publishes its name, audience, and Key Vault suffix:

```console
$ azure-double start --addressing named
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   https://management.azure-double.localhost:7401/
  Sign-in authority  https://login.azure-double.localhost:7402/
  Microsoft Graph    https://graph.azure-double.localhost:7403/
  Key Vault          https://*.vault.azure-double.localhost:7404/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name azure-double.localhost --endpoint-resource-manager https://management.azure-double.localhost:7401/ --endpoint-active-directory https://login.azure-double.localhost:7402 --endpoint-active-directory-resource-id https://management.azure-double.localhost/ --endpoint-microsoft-graph-resource-id https://graph.azure-double.localhost:7403/ --suffix-keyvault-dns .vault.azure-double.localhost:7404 --skip-endpoint-discovery
  az cloud set --name azure-double.localhost

Press Ctrl+C to stop.
```

```console
$ eval "$(azure-double certificate env)"
$ curl -sS "https://management.azure-double.localhost:7401/metadata/endpoints?api-version=2022-09-01"; echo
{"authentication":{"audiences":["https://management.azure-double.localhost/"],"loginEndpoint":"https://login.azure-double.localhost:7402/"},"microsoftGraphResourceId":"https://graph.azure-double.localhost:7403/","name":"azure-double.localhost","resourceManager":"https://management.azure-double.localhost:7401/","suffixes":{"keyVaultDns":"vault.azure-double.localhost:7404"}}
```

`azure-double certificate names` prints the names the certificate of a start with that addressing covers, and changes nothing. It takes the same `--addressing` and `--name-suffix` options, and `--output json` prints a JSON array:

```console
$ azure-double certificate names
localhost
127.0.0.1
::1
$ azure-double certificate names --addressing named
localhost
127.0.0.1
::1
management.azure-double.localhost
login.azure-double.localhost
graph.azure-double.localhost
*.vault.azure-double.localhost
$ azure-double certificate names --addressing named --name-suffix other.localhost --output json
["localhost","127.0.0.1","::1","management.other.localhost","login.other.localhost","graph.other.localhost","*.vault.other.localhost"]
```

A client trusts the root that issues the certificate with [`azure-double certificate env`, `export`, or `trust`](cli.md#manage-the-installation-root); until it does, it refuses the HTTPS listeners, as curl does with exit status `60`.

[`azure-double init`](cli.md#create-a-seed-for-the-azure-cli) takes the same `--addressing` and `--name-suffix` options, and names the Resource Manager and Microsoft Graph service principals in the seed for that cloud's audiences. Start with the options that you initialized with, so the seed's tenant signs in to both.

## Use the default addressing

The default, `--addressing localhost`, serves every service at `localhost`, so a client needs no name resolution beyond `localhost`. Each step that changes something outside Azure Double's own state says how to undo it:

1. Run `azure-double start`. It changes nothing outside Azure Double's own state. Press Ctrl+C to stop it.
2. Trust the [installation root](manage-installation-root.md). For the clients you start from one shell, run `eval "$(azure-double certificate env)"` in Bash, or `azure-double certificate env | Invoke-Expression` in PowerShell, in that shell; closing the shell undoes it. For every program in an Azure Linux 4 container, run `azure-double certificate trust` as root there; `azure-double certificate untrust` undoes it.
3. Give each client the settings that [`azure-double cloud settings`](cli.md#print-client-settings) prints, which changes nothing. To add the cloud to the Azure CLI and Azure PowerShell instead, run [`azure-double cloud register`](cli.md#register-azure-double-as-a-cloud); `azure-double cloud unregister` undoes it.

[`azure-double status`](cli.md#check-readiness) reports what this machine still lacks, and changes nothing.

Released clients stop at these limits under the default:

- Key Vault speaks plain HTTP at `localhost`, and every Key Vault client that the [client endpoint probes](client-endpoints.md#results) ran refuses plain HTTP. Over HTTPS, a Key Vault client still refuses a vault at `localhost`, because it accepts a challenge only when the vault's host ends with a dot and the challenge resource's host, as [Client settings](services/key-vault/configure.md#client-settings) shows. A Key Vault client needs a vault name under the name suffix, from [Azure Double's own cloud](#use-azure-doubles-own-cloud) or from the [origin option](#serve-a-listener-over-https) `--key-vault-origin https://*.vault.azure-double.localhost:7404`, and a resolver that sends that name to loopback, as [vaults](services/key-vault/vaults.md) describes.
- The .NET `GraphServiceClient(credential)` sends a token only to Microsoft Graph's own host names, so it sends none to Azure Double. The provider that takes other hosts is an option in code, as the [client endpoint probes](client-endpoints.md#where-each-client-checks-the-scheme) record. This holds under Azure Double's own cloud too.
- An Azure Identity credential asks Microsoft's public cloud about an authority it doesn't know, and signs in to Azure Double only when the application's code turns [instance discovery](services/entra/README.md#instance-discovery) off. `cloud settings` names that gap for each SDK. The Azure CLI turns discovery off through the environment variable `AZURE_CORE_INSTANCE_DISCOVERY=false`. This holds under Azure Double's own cloud too.

## Use Azure Double's own cloud

Under `--addressing named`, every service has a name of its own under the name suffix and the cloud has identities of its own, as [Choose the addressing](#choose-the-addressing) lists. These steps set it up on a machine and take it down again. Each step that changes something outside Azure Double's own state says how to undo it, and Azure Double makes none of those changes on its own.

1. Check that your clients [resolve `*.localhost` names](#which-clients-resolve-localhost-names) to loopback. If they don't, [use the default](#use-the-default-addressing).
2. Run `azure-double start --addressing named`. Add `--name-suffix <suffix>`, such as `--name-suffix team.localhost`, to serve the cloud under a suffix other than `azure-double.localhost`; the cloud takes its name from the suffix too. Start changes nothing outside Azure Double's own state, and prints the same whether or not this machine is ready. Press Ctrl+C to stop it.
3. In another shell, run `azure-double status`. It changes nothing, and gives each check's state, with what closes it when the check isn't ready. In this run, in an Azure Linux 4 container that has no `/etc/nsswitch.conf` and no network, the root isn't trusted, and each served name is `unknown`, because glibc would ask DNS for it:

   ```console
   # azure-double status
   ready       instance: Azure Double answers at http://127.0.0.1:7400/ and serves Azure Double's own cloud.
   gap         root trust: The system trust store doesn't hold the installation root CA:DB:4B:7F:78:60:0E:0D:95:A7:DC:62:9D:56:54:2B:C3:B0:C5:7B:C0:D5:BB:09:E3:A2:B8:4A:D0:FB:0C:C5, so clients that use it refuse Azure Double's HTTPS certificates.
               Run: azure-double certificate trust
   ready       served certificates: Each HTTPS listener presents a certificate that chains to the installation root CA:DB:4B:7F:78:60:0E:0D:95:A7:DC:62:9D:56:54:2B:C3:B0:C5:7B:C0:D5:BB:09:E3:A2:B8:4A:D0:FB:0C:C5: management.azure-double.localhost on port 7401, login.azure-double.localhost on port 7402, graph.azure-double.localhost on port 7403, azure-double-status.vault.azure-double.localhost on port 7404.
   unknown     management.azure-double.localhost: /etc/hosts doesn't list management.azure-double.localhost, and a lookup in glibc's default order, which applies as /etc/nsswitch.conf gives none, asks dns, which can send it off this machine, so status can't tell how management.azure-double.localhost resolves without sending a lookup.
               Run: azure-double start --addressing localhost
   unknown     login.azure-double.localhost: /etc/hosts doesn't list login.azure-double.localhost, and a lookup in glibc's default order, which applies as /etc/nsswitch.conf gives none, asks dns, which can send it off this machine, so status can't tell how login.azure-double.localhost resolves without sending a lookup.
               Run: azure-double start --addressing localhost
   unknown     graph.azure-double.localhost: /etc/hosts doesn't list graph.azure-double.localhost, and a lookup in glibc's default order, which applies as /etc/nsswitch.conf gives none, asks dns, which can send it off this machine, so status can't tell how graph.azure-double.localhost resolves without sending a lookup.
               Run: azure-double start --addressing localhost
   unknown     *.vault.azure-double.localhost: /etc/hosts can't list every name under *.vault.azure-double.localhost, and a lookup in glibc's default order, which applies as /etc/nsswitch.conf gives none, asks dns, which can send it off this machine, so status can't tell how *.vault.azure-double.localhost resolves without sending a lookup.
               Run: azure-double start --addressing localhost
   1 gap, 4 checks unknown.
   # echo "exit $?"
   exit 1
   ```

4. Trust the installation root. In an Azure Linux 4 container, run `azure-double certificate trust` as root; `azure-double certificate untrust` undoes it. Elsewhere, run `eval "$(azure-double certificate env)"` in Bash, or `azure-double certificate env | Invoke-Expression` in PowerShell, in each shell you start clients from; closing the shell undoes it. On Linux, `status` checks only the system trust store, so after `certificate env` its root trust check stays as it was. On Windows and macOS, `status` doesn't read the trust store: it reports root trust as `unknown`, and prints the command that trusts the root for the current user on that system, as the [`root trust` check](cli.md#check-readiness) gives it. On Windows, `Remove-Item "Cert:\CurrentUser\Root\$((Get-PfxCertificate azure-double-root.cer).Thumbprint)"` undoes that command. On macOS, `security remove-trusted-cert azure-double-root.pem` removes the trust it adds.
5. Close each name check that isn't ready. Such a check means that `status` can't show that this machine's resolver sends the name to loopback. On Linux, the resolver setting `hosts: files myhostname` in `/etc/nsswitch.conf`, which [vaults](services/key-vault/vaults.md) describes, closes them when the `myhostname` module is installed. An Azure Linux 4 container has the module and no `/etc/nsswitch.conf`, so there, as root, `echo 'hosts: files myhostname' > /etc/nsswitch.conf` closes them, and `rm /etc/nsswitch.conf` undoes it. Where the file exists, change its `hosts:` line instead, and put the old line back to undo it. On Windows and macOS, `status` reads only the hosts file, where one line, such as `127.0.0.1 management.azure-double.localhost`, maps one name, so each vault needs a line of its own; removing the lines undoes them. Otherwise, stop Azure Double and [use the default](#use-the-default-addressing), as the command that `status` names for each name check, `azure-double start --addressing localhost`, does.
6. Run `azure-double status` again. In the same run, after `certificate trust` and the resolver setting, every check is ready:

   ```console
   # azure-double status
   ready       instance: Azure Double answers at http://127.0.0.1:7400/ and serves Azure Double's own cloud.
   ready       root trust: The system trust store holds the installation root CA:DB:4B:7F:78:60:0E:0D:95:A7:DC:62:9D:56:54:2B:C3:B0:C5:7B:C0:D5:BB:09:E3:A2:B8:4A:D0:FB:0C:C5.
   ready       served certificates: Each HTTPS listener presents a certificate that chains to the installation root CA:DB:4B:7F:78:60:0E:0D:95:A7:DC:62:9D:56:54:2B:C3:B0:C5:7B:C0:D5:BB:09:E3:A2:B8:4A:D0:FB:0C:C5: management.azure-double.localhost on port 7401, login.azure-double.localhost on port 7402, graph.azure-double.localhost on port 7403, azure-double-status.vault.azure-double.localhost on port 7404.
   ready       management.azure-double.localhost: management.azure-double.localhost resolves to loopback on this machine: a lookup in the order in /etc/nsswitch.conf ends with myhostname before any source that can send it off the machine, and myhostname resolves every name under localhost to loopback, as RFC 6761 reserves them.
   ready       login.azure-double.localhost: login.azure-double.localhost resolves to loopback on this machine: a lookup in the order in /etc/nsswitch.conf ends with myhostname before any source that can send it off the machine, and myhostname resolves every name under localhost to loopback, as RFC 6761 reserves them.
   ready       graph.azure-double.localhost: graph.azure-double.localhost resolves to loopback on this machine: a lookup in the order in /etc/nsswitch.conf ends with myhostname before any source that can send it off the machine, and myhostname resolves every name under localhost to loopback, as RFC 6761 reserves them.
   ready       *.vault.azure-double.localhost: *.vault.azure-double.localhost resolves to loopback on this machine: a lookup in the order in /etc/nsswitch.conf ends with myhostname before any source that can send it off the machine, and myhostname resolves every name under localhost to loopback, as RFC 6761 reserves them.
   No gaps: this machine is ready.
   # echo "exit $?"
   exit 0
   ```

7. Run `azure-double cloud register` to add the cloud to the Azure CLI and Azure PowerShell. Both name it after the suffix, such as `azure-double.localhost`. The Azure CLI selects it, and register prints the Azure PowerShell command that signs in to it, `Connect-AzAccount -Environment azure-double.localhost`. `azure-double cloud unregister` undoes it and selects the cloud that was selected before. [Register Azure Double as a cloud](cli.md#register-azure-double-as-a-cloud) has the detail, and [`azure-double cloud settings`](cli.md#print-client-settings) prints each client's settings without changing anything.

To take the setup down, undo the steps in reverse order: run `azure-double cloud unregister`, undo the resolver setting or the hosts-file lines, run `azure-double certificate untrust`, and press Ctrl+C in the shell that runs `start`.

### Which clients resolve `*.localhost` names

[RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.3) lets a resolver send every name under `localhost` to loopback. Whether a client does depends on its platform and runtime:

- On Linux, glibc does when its `hosts:` line in `/etc/nsswitch.conf` names a module that applies the rule before `dns`: `resolve`, for [systemd-resolved](https://www.freedesktop.org/software/systemd/man/latest/systemd-resolved.service.html#Synthetic%20Records), or `myhostname`, for [nss-myhostname](https://www.freedesktop.org/software/systemd/man/latest/nss-myhostname.html). Each answers `127.0.0.1` and `::1` for any name that ends in `.localhost`. Without one, glibc reads the hosts file and asks DNS. An Azure Linux 4 container has no `/etc/nsswitch.conf`, and installs both modules. In the run above, `getent hosts contoso.vault.azure-double.localhost` there finds no address without the file, and answers `::1` with `hosts: files myhostname` in it.
- Programs that ask the operating system get its answer. Python's [`getaddrinfo`](https://docs.python.org/3/library/socket.html#socket.getaddrinfo), which the Azure CLI uses, and Node.js's [`dns.lookup`](https://nodejs.org/api/dns.html#dnslookuphostname-options-callback) do.
- .NET, from .NET 11, answers loopback for a `*.localhost` name that the operating system doesn't resolve ([dotnet/runtime#123076](https://github.com/dotnet/runtime/pull/123076)). Earlier versions return the operating system's answer.
- Current browsers answer loopback for every `*.localhost` name themselves, except Safari on macOS ([Support for the .localhost top-level domain](https://learn.microsoft.com/en-us/aspnet/core/test/localhost-tld#browser-compatibility)).
- Azure Double's tests don't run on Windows or macOS, so this page doesn't say whether they resolve `*.localhost` names. There, map each name to loopback in the hosts file, as [Use Azure Double's own cloud](#use-azure-doubles-own-cloud) describes.

## Serve a listener over HTTPS

Some released clients ask for sign-in metadata, keys, and tokens only over HTTPS. Configure the client with Azure Double's local base address, for example through a [`GraphServiceClient` constructor that takes a base address](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/5.99.0/src/Microsoft.Graph/GraphServiceClient.cs#L30-L93). An application that can't override a public endpoint doesn't reach Azure Double through that endpoint. See [Clients that refuse HTTP](design/values.md#clients-that-refuse-http).

Give a service one of the following options in place of its port option. The [management commands](cli.md#manage-a-running-azure-double) reach the portal only over plain HTTP, so the portal has no origin option.

| Listener | Option |
|---|---|
| Resource Manager | `--resource-manager-origin <origin>` |
| Sign-in authority | `--authority-origin <origin>` |
| Microsoft Graph | `--graph-origin <origin>` |
| Key Vault | `--key-vault-origin <origin>` |
| Blob Storage | `--blob-origin <origin>` |
| Queue Storage | `--queue-origin <origin>` |
| App Configuration | `--app-configuration-origin <origin>` |

An origin is `https://<host>` or `https://<host>:<port>`. Use `localhost`, `127.0.0.1`, or a concrete name under the [name suffix](#choose-the-addressing), `azure-double.localhost` by default, where the listener binds. The Key Vault origin can also be a wildcard, one leading `*.` label before a concrete name under the name suffix, such as `https://*.vault.azure-double.localhost`. A wildcard directly under the suffix, such as `https://*.azure-double.localhost`, is refused, since its certificate would also cover the other services' names. The instance serves one vault: the Key Vault configuration's `vaultName` chooses its name under the wildcard, such as `contoso` for `contoso.vault.azure-double.localhost`, as [Configure the Key Vault listener](services/key-vault/configure.md) describes. The listener returns `421 Misdirected Request` if the connection cannot serve the requested host. For requests routed to Key Vault, an unsupported method gets `405 Method Not Allowed` and an unknown path gets `501 Not Implemented` before Key Vault checks the configured vault name. A supported Key Vault route at any other name under the wildcard then gets `421 Misdirected Request` from the vault and reads and changes nothing. Returned identifiers and links use the name in the request.

Azure Double refuses public names, including public wildcards such as `*.vault.azure.net`, even if they resolve locally. It refuses a `.localhost` name outside the name suffix, such as `graph.localhost`, and `*.localhost`, a Key Vault wildcard directly under the name suffix, a `*` anywhere but the whole first label, and a wildcard for any other listener. When a refused `.localhost` name has a counterpart under the name suffix, the message names it: `https://*.vault.localhost:0` gets `Use https://*.vault.azure-double.localhost:0 instead.` It does not look up the name or read or change the hosts file. The port defaults to 443, which may require privileges. Port `0` lets the operating system choose a free port; the banner and `--output json` report that port and the HTTPS origin.

During the TLS handshake, the listener presents the operator's certificate for the requested local DNS name, when supplied. Repeat `--host-certificate <name>=<certificate>,<key>` to supply PEM certificates and keys, including an explicit certificate for `localhost`. The name follows the same rules as an origin's host, so it can be a wildcard under the name suffix such as `*.vault.azure-double.localhost`, whose certificate must list that wildcard. A wildcard origin needs a certificate for the same wildcard; a certificate for one vault doesn't serve them all. Each HTTPS listener selects only certificates for the services it serves. See the [host certificate checks](design/certificates.md#host-certificates).

Otherwise, the listener presents a leaf that `start` issues from the installation root for `localhost`, `127.0.0.1`, `::1`, and each name that listener serves, including each of its origins' hosts and, on the Key Vault listener, `*.vault.<suffix>` for the vaults created through Resource Manager, so every origin under the name suffix, such as the wildcard Key Vault origin `https://*.vault.azure-double.localhost`, needs no certificate option. `start` keeps the leaf in Azure Double's own state and changes no trust store and no name resolution. [`azure-double certificate names`](#choose-the-addressing) prints the names the leaves cover for an addressing. HTTPS startup, which includes a plain `start`, creates the installation root if needed; a start whose every service has a port option serves only plain HTTP and does not. Trust the root for the client process with [`certificate env`, `certificate export`, or `certificate trust`](cli.md#manage-the-installation-root).

This curl example validates the certificate with the exported installation root, without changing the system trust store. Run the commands in the same network namespace as Azure Double, and run curl from another shell while `start` is running. A successful handshake still gets HTTP `501` for an unrouted path.

```console
$ azure-double start --key-vault-origin https://contoso.vault.azure-double.localhost:18444
$ curl --noproxy '*' -sS -o /dev/null -w '%{http_code}\n' --cacert root.pem --resolve contoso.vault.azure-double.localhost:18444:127.0.0.1 https://contoso.vault.azure-double.localhost:18444/
501
```

A malformed origin, an origin outside `localhost`, `127.0.0.1`, and the name suffix, or a port and origin for the same listener is a usage error (exit `2`). IPv6 origins are not supported by this IPv4 listener. If the root or a certificate cannot be loaded, startup fails before binding any listener (exit `1`).

## Share a port among HTTPS services

HTTPS origins with different concrete local names and the same nonzero port share a listener. Each listener presents only the configured certificates for its services, with the installation leaf as fallback. A shared listener routes by the request authority and the TLS server name. Unserved or mismatched targets receive `421 Misdirected Request`, including before the request body when the client waits for `100 Continue`. The request log records that answer as `misdirected`. The [startup JSON](#read-startup-output) lists each service separately even when they share a socket.

Use `localhost`, `127.0.0.1`, or a concrete name under the name suffix, or for Key Vault a wildcard under it such as `*.vault.azure-double.localhost`. An exact name takes precedence over a wildcard. Public DNS names, public wildcards, and automatic alternate host names are not accepted. No hosts-file or machine trust change is needed for a client that can supply the local URL and a process-scoped CA file.

## Choose the addresses that listeners bind

By default, every listener binds `127.0.0.1`. An HTTPS listener also binds `::1` when available if any of its origins uses `localhost`, a concrete name under the name suffix, or a wildcard under it such as `*.vault.azure-double.localhost`. An origin that names `127.0.0.1` alone does not add `::1`. Only programs on the same machine can reach these default bindings. `--bind <address>` makes every listener except the portal's and the managed identity listener bind the IP address it names, in place of the defaults. Repeat it to bind more than one address. `0.0.0.0` stands for every IPv4 address on the machine, and `::` for every IPv6 address. A listener binds the same port on each address, and its IPv6 sockets accept only IPv6 connections, so `0.0.0.0` and `::` can share a port. To keep loopback as well, name it too, as in `--bind 127.0.0.1 --bind <address>`.

The portal's listener binds `127.0.0.1` whatever `--bind` names, because it serves the [management API](management.md), which has no authentication. Any program that reaches the management API can change the tenant data and the fault rules of the running Azure Double ([CWE-306: Missing Authentication for Critical Functionality](https://cwe.mitre.org/data/definitions/306.html)).

`--portal-bind <address>` moves the portal's listener to the address it names, in place of `127.0.0.1`. Give it once, with `0.0.0.0`, `::`, `127.0.0.1`, or `::1`: the portal's page needs the management API, which answers only requests addressed to a loopback name, so another address would serve a page whose changes fail. When the portal can't listen on the address, `start` exits with status 1 and names `--portal-bind`. It's for a [container](container-image.md#run-the-image), where `127.0.0.1` is the container's own loopback address and a published port can't reach it. Run `start --portal-bind 0.0.0.0` in the container, and publish the port only on the host's loopback address. The management API's [checks](management.md#who-can-call-it) stop a web page from using it through DNS rebinding, but any program that reaches the port can use it, so `start` warns about an address beyond loopback.

The [managed identity listener](#run-the-managed-identity-listener), when it runs, binds the address its origin names, such as `169.254.169.254` or a loopback address, whatever `--bind` names. A client must use that address, either as its fixed endpoint or through a supported client setting.

The command warns on standard error for each `--bind` or `--portal-bind` address beyond loopback. Keep the listeners on loopback unless another machine or container needs to reach them. In this run, an explicit loopback bind also changes the advertised plain-HTTP service host from `localhost` to `127.0.0.1`:

```console
$ ./target/debug/azure-double start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --bind 127.0.0.1 --output json
{"endpoints":{"authority":"http://127.0.0.1:62797/","graph":"http://127.0.0.1:62798/","keyVault":"http://127.0.0.1:62799/","portal":"http://127.0.0.1:62795/","resourceManager":"http://127.0.0.1:62796/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":62795,"scheme":"http","service":"portal"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":62796,"scheme":"http","service":"resourceManager"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":62797,"scheme":"http","service":"authority"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":62798,"scheme":"http","service":"graph"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":62799,"scheme":"http","service":"keyVault"}],"ready":true}
```

If you bind beyond loopback, a client on another machine uses a reachable address of the machine running Azure Double instead of the advertised loopback URL.

In this run, Microsoft Graph has the origin `https://localhost:18443`, so its listener binds `::1` too. The other services still advertise `localhost` over plain HTTP.

```console
$ ./target/debug/azure-double start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-origin https://localhost:18443 --key-vault-port 0 --output json
{"endpoints":{"authority":"http://localhost:49392/","graph":"https://localhost:18443/","keyVault":"http://localhost:49394/","portal":"http://127.0.0.1:49390/","resourceManager":"http://localhost:49391/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":49390,"scheme":"http","service":"portal"},{"bind":["127.0.0.1"],"host":"localhost","port":49391,"scheme":"http","service":"resourceManager"},{"bind":["127.0.0.1"],"host":"localhost","port":49392,"scheme":"http","service":"authority"},{"bind":["127.0.0.1","::1"],"host":"localhost","port":18443,"scheme":"https","service":"graph"},{"bind":["127.0.0.1"],"host":"localhost","port":49394,"scheme":"http","service":"keyVault"}],"ready":true}
```

From a second shell, export the installation root and test the Graph endpoint over IPv6 and IPv4. With no bearer token, the Graph provider returns `401` on both connections.

```bash
./target/debug/azure-double certificate export --out root.pem
curl --noproxy '*' -sS -o /dev/null -w '%{http_code}\n' --cacert root.pem -6 https://localhost:18443/v1.0/me
curl --noproxy '*' -sS -o /dev/null -w '%{http_code}\n' --cacert root.pem -4 https://localhost:18443/v1.0/me
```

These problems are usage errors, which exit with status `2`:

- A `--bind` value that isn't an IPv4 or IPv6 address, such as a host name.
- An IPv4-mapped IPv6 address, such as `::ffff:127.0.0.1`. Give its IPv4 form, `127.0.0.1`, instead.
- The same address twice, or `0.0.0.0` or `::` together with another address of the same family, which it already covers.

```text
Invalid bind address "localhost". Run 'azure-double start --help' for usage.
--bind 0.0.0.0 covers --bind 127.0.0.2, since 0.0.0.0 is every IPv4 address on this machine. Give only one of them. Run 'azure-double start --help' for usage.
```

An address that this machine doesn't have can't be bound, so the command exits with status `1`:

```console
$ ./target/debug/azure-double start --bind 192.0.2.1
The Resource Manager listener can't listen on 192.0.2.1: Cannot assign requested address (os error 99). Choose an address this machine has with --bind.
$ echo "exit $?"
exit 1
```

## Register with the Azure CLI

To [discover the local endpoints](services/arm/README.md), give the Azure CLI only the Resource Manager address, without its trailing slash. The command printed at startup instead supplies the endpoints explicitly and skips discovery. To register the running instance's cloud in the Azure CLI and Azure PowerShell in one command, and remove it again, run [`azure-double cloud register`](cli.md#register-azure-double-as-a-cloud). To print each client's settings instead, including the Azure CLI commands and SDK snippets, run [`azure-double cloud settings`](cli.md#print-client-settings).

`az cloud register` records the endpoints of a cloud in the Azure CLI's configuration, and `az cloud set` selects the cloud that later commands use. `az cloud set --name AzureCloud` switches back to public Azure. The command that `azure-double start` prints gives a value only for each endpoint that the Azure CLI uses with a service Azure Double emulates. The following table lists those options and what the Azure CLI uses each one for, as [Azure CLI 2.94.1](https://github.com/Azure/azure-cli/tree/4e50574c20036bc712cf918e63d211c2a35eb32a) defines them in [`cloud/__init__.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/__init__.py#L46-L61) and [`core/cloud.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py).

| Option | Value | What the Azure CLI uses it for |
|---|---|---|
| `--endpoint-resource-manager` | The Resource Manager listener | Every request to Azure Resource Manager |
| `--endpoint-active-directory` | The sign-in authority listener, without a trailing slash, as the Azure CLI writes the public cloud's authority | `az login` and every token request |
| `--endpoint-active-directory-resource-id` | The first Resource Manager audience of the cloud profile: `https://management.core.windows.net/` by default, and `https://management.<suffix>/` for Azure Double's own cloud, which `GET /metadata/endpoints` publishes first too and Resource Manager accepts | The audience of the tokens that the Azure CLI [requests](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L141) for Resource Manager |
| `--endpoint-microsoft-graph-resource-id` | The Microsoft Graph listener | Both the address and the token audience of the requests that [`az ad` and `az role`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L36-L44) send to Microsoft Graph |
| `--suffix-keyvault-dns` | Only for a wildcard Key Vault origin such as `https://*.vault.azure-double.localhost:7404`: the part after `*`, such as `.vault.azure-double.localhost:7404`, the suffix that `GET /metadata/endpoints` publishes. Any other Key Vault origin leaves it out | The address of a vault that a Key Vault data-plane command names with `--vault-name`, the name followed by the suffix |

When you skip discovery, `az cloud register` [requires](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/custom.py#L96-L105) only the first three endpoint options. When a cloud leaves its `management` endpoint unset, the Azure CLI [fills it in](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L685-L688) from the Resource Manager endpoint. `--skip-endpoint-discovery` keeps the Azure CLI from asking Resource Manager for the other endpoints. The startup command leaves other endpoints and suffixes unset, except `--suffix-keyvault-dns` for a wildcard Key Vault origin, as described below. Most commands that read an unset endpoint or suffix stop there with the Azure CLI's own [error](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L140-L147) that it "is not set but is used". Two kinds of command reach an address anyway, and neither reaches a service that Azure Double emulates:

- A Managed HSM data-plane command, such as `az keyvault key list --hsm-name contoso`, builds an address from `--hsm-name` and the Managed HSM suffix (through [`hsm_url_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L85-L86) or [`data_plane_hsm_name_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L93-L97)), and [leaves the suffix out](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_validators.py#L540-L548) when the cloud doesn't set one. With this cloud selected, it reaches `https://contoso`, wherever the system's resolver sends that name. The [commands that create, show, and delete](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L151-L153) a Managed HSM take `--hsm-name` as a [plain name](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L88-L91) and send it to Resource Manager. `az cloud register` has no option for the Managed HSM suffix, but `az cloud update` can add it to the registered cloud from a configuration file. A suffix under `.invalid`, which [RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.4) reserves so that it never resolves, makes the data-plane commands fail without leaving the machine:

  ```text
  az cloud update --name AzureDouble --skip-endpoint-discovery --cloud-config "@mhsm.json"
  ```

  Here `mhsm.json` contains `{"suffixes": {"mhsmDns": ".managedhsm.invalid"}}`. Under `--addressing named`, the cloud is named after the name suffix, so use it in place of `AzureDouble`, such as `--name azure-double.localhost`.
- When the cloud names no extension mirror, the Azure CLI reads extension information from its public defaults, as it does with public Azure. A command that installs or updates an extension, such as `az extension add` or the first run of `az interactive`, reads the [extension index](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/extension/_index.py#L11-L36). A command that the Azure CLI doesn't recognize, such as a misspelled one, reads the [extension command list](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/extension/dynamic_install.py#L17-L33) to find an extension that provides it, downloading the list again when its cached copy is missing or more than ten days old.

With a wildcard Key Vault origin such as `https://*.vault.azure-double.localhost:7404`, the printed registration adds `--suffix-keyvault-dns .vault.azure-double.localhost:7404`, the suffix that `GET /metadata/endpoints` publishes, so a vault named `contoso` is `contoso.vault.azure-double.localhost:7404`. Any other Key Vault origin is one address, not a suffix for vault names, so the registration leaves `--suffix-keyvault-dns` out. That suffix is where the configured vault is; vaults created through Resource Manager are always named under `vault.<suffix>`, so a wildcard origin under another name, such as `https://*.keys.azure-double.localhost:7404`, serves only the configured vault, and the provider refuses to create others. [`cloud settings`](cli.md#print-client-settings) prints the suffix created vaults are under, or that there's none. Key Vault data-plane commands also need the client to trust the installation root. See [Clients that refuse HTTP](design/values.md#clients-that-refuse-http).

`az login` needs HTTPS as well. The Azure CLI [passes](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/auth/identity.py#L80-L110) the `--endpoint-active-directory` value, followed by a tenant, to MSAL for Python as its authority. MSAL for Python 1.39.0, the version that Azure CLI 2.94.1 installs, [raises an error](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/authority.py#L260-L281) for an authority whose scheme isn't `https`, so `az login` doesn't sign in against a plain-HTTP sign-in authority listener, such as one given `--authority-port`. [Clients that refuse HTTP](design/values.md#clients-that-refuse-http) describes how released clients reach Azure Double over TLS.

A managed identity isn't part of a cloud's configuration, so the printed command doesn't register one. `az login --identity` gets its token through the managed identity client of MSAL for Python. In [version 1.39.0](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L427-L472), that client first looks for the settings of Service Fabric (`IDENTITY_ENDPOINT`, `IDENTITY_HEADER`, and `IDENTITY_SERVER_THUMBPRINT`), App Service (`IDENTITY_ENDPOINT` and `IDENTITY_HEADER`), Azure Machine Learning (`MSI_ENDPOINT` and `MSI_SECRET`), and [Azure Arc](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L385-L395) (`IDENTITY_ENDPOINT` and `IMDS_ENDPOINT`, or an installed Arc agent), and asks the endpoint the first one it finds names. Only when none is present does it [ask the Azure Instance Metadata Service](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L482-L493) at `http://169.254.169.254`, or the origin that the `AZURE_POD_IDENTITY_AUTHORITY_HOST` environment variable names.
