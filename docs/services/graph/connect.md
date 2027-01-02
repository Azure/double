# Connect a client

[Microsoft Graph](README.md) / Connect a client

Point a released Microsoft Graph client at the local listener with a token it accepts, and read the directory.

## Start the listener and get a token

Start Azure Double with a Graph HTTPS listener at `localhost`, as [Serve a listener over HTTPS](../../cli.md#serve-a-listener-over-https) describes, for example with `--graph-origin https://localhost:7403`. `azure-double start` reports the listener as `graph`. Append `/v1.0` to that URL, including its port, for the client's base URL.

The client trusts the installation root that `azure-double certificate export` writes, without changing system trust or turning off certificate validation. [Manage the installation root](../../cli.md#manage-the-installation-root) describes the root.

Get a token from the [Microsoft Entra ID](../entra/README.md) authority listener and send it to Graph as a bearer token. Graph validates it against that authority by default. The [group-membership walkthrough](../../building.md#try-it-check-a-group-membership) gets an application token with `client_credentials` and calls `checkMemberGroups`. An application token can't call `/me`.

To control token claims and signatures yourself, as the acceptance suites do, run your own issuer that serves discovery and signing keys over HTTPS. Set `AZURE_DOUBLE_GRAPH_AUTHORITY` to its origin and give Azure Double its root with `--trust-root <issuer-root.pem>`.

The client still trusts the installation root for Graph; in external suite mode, `GRAPH_PRODUCT_ROOT` names that root file. [Local authentication](operations.md#local-authentication) lists the claims Graph checks.

## Connect a released client

The setup above applies to every client. Each client below starts with a working sample and the command that runs it, then explains the configuration and what the sample does. The packages and the Graph setting each one takes:

| Package | Version | Graph setting |
|---|---|---|
| `Microsoft.Graph` | 5.99.0 | Takes the configured `HttpClient` and the local base URL. |
| `Microsoft.Kiota.Abstractions` | 1.17.1 | None of its own. It builds `Microsoft.Graph` requests. |
| `Microsoft.Kiota.Http.HttpClientLibrary` | 1.17.1 | None of its own. It sends over the same `HttpClient`. |
| `Microsoft.Identity.Client` | 4.90.0<br>4.90.1 | None. Tokens come from the Microsoft Entra authority. |
| `Azure.Identity` | 1.17.2<br>1.21.0 | None, for the same reason. |
| `Microsoft.Identity.Web` | 4.16.1 | None, for the same reason. |
| `Microsoft.Identity.Web.TokenCache` | 4.16.1 | None. It caches issued tokens. |
| `Microsoft.AspNetCore.Authentication.OpenIdConnect` | 10.0.0 | None. It signs users in through an authority. |
| `msgraph-sdk` | 1.68.0 | The adapter takes an `httpx.AsyncClient` with the local base URL. |

### .NET

**Sample:** [`test_read_directory_resources`](../../../tests/acceptance/graph/Program.cs#L61) lists and reads users, groups, and directory objects with `Microsoft.Graph` 5.99.0. Run it with [`cargo xtask acceptance-suite graph`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman.

**Configure the client.** Pass an `HttpClient`, an authentication provider, and the base URL to the `GraphServiceClient` constructor. The [fixture](../../../tests/acceptance/graph/Fixture.cs#L267) passes an `AnonymousAuthenticationProvider` and adds the `Authorization: Bearer` header to each request itself.

Build the `HttpClient` on a `SocketsHttpHandler` whose `SslOptions.CertificateChainPolicy` uses `CustomRootTrust` with the installation root. The fixture also turns off the proxy and redirects. `Microsoft.Kiota.Http.HttpClientLibrary` 1.17.1 has no settings of its own. Add its `RetryHandler` to the `HttpClient` to retry throttled requests.

**What the sample does:**

1. Lists users and groups with `$select=id,displayName`, and gets every loaded user and group.
2. Reads each user by ID, then reads the same ID through `DirectoryObjects`, which returns a `User` with the same name.
3. Does the same for each group, and `DirectoryObjects` returns a `Group`.

[Tested clients](clients.md) lists the other .NET cases and the versions they cover.

### Python

**Sample:** [`test_follow_group_continuation`](../../../tests/acceptance/graph/python/run.py#L180) follows a continuation link on a filtered group list with `msgraph-sdk` 1.68.0. Run it with [`cargo xtask acceptance-suite graph/python`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman.

**Configure the client.**

1. Create an `httpx.AsyncClient` with `base_url` set to the Graph URL with `/v1.0`, and `verify` set to an SSL context that trusts the installation root. Add the SDK's middleware with `GraphClientFactory.create_with_default_middleware`.
2. Create a `BaseBearerTokenAuthenticationProvider` whose token provider returns the access token and allows the host `localhost`.
3. Pass the provider and the client to `GraphRequestAdapter`, and the adapter to `GraphServiceClient`, as [`graph_client`](../../../tests/acceptance/graph/python/run.py#L145) does.

The sample's token comes from a test issuer that Graph trusts through `AZURE_DOUBLE_GRAPH_AUTHORITY`. Sign-in with Azure Identity isn't covered: [#389](https://github.com/Azure/double/issues/389) reviews the decision about clients that sign in only with instance discovery off.

**What the sample does:**

1. Lists groups with a filter that names all 3 loaded groups, joined by `or`, and `top=2`.
2. Gets 2 groups and a continuation link on the Graph origin.
3. Follows the link with `with_url` and gets the last group and no link.

### Azure CLI

**Sample:** [`released_client_lists_the_seeds_directory_and_checks_its_group`](../../../crates/azure-double/tests/client.rs#L480) runs `az ad` user and group commands of the [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli) 2.94.1. It runs with the Rust tests of the `azure-double` crate, through `azure-double client run azure-cli`.

**Configure the client.** The Azure CLI uses a registered cloud's `--endpoint-microsoft-graph-resource-id` as both the Graph address and the token resource. Its [`GraphClient`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L34-L44) asks for the scope `<endpoint>/.default` and sends requests to the endpoint without its final `/`.

With the `az cloud register` command that `azure-double start` prints, that endpoint is the Graph listener's origin, such as `https://localhost:7403/`, so Graph accepts a token whose `aud` is that origin, with or without its final `/`.

Each Microsoft Graph [national cloud deployment](https://learn.microsoft.com/en-us/graph/deployments) serves Graph at its own endpoint, which clients request tokens for. Real Microsoft Graph has no local origin, so only Azure Double has this rule.

For the authority to issue that token, the tenant's Microsoft Graph service principal lists the Graph listener's origin in `servicePrincipalNames`, with and without its final `/`, besides `https://graph.microsoft.com` and `00000003-0000-0000-c000-000000000000`. A token request for `https://localhost:7403//.default` then returns `200` with a token whose `aud` is `https://localhost:7403/`.

Without that entry, the token request fails with `invalid_scope`. The seed that [`azure-double init`](../../cli.md#create-a-seed-for-the-azure-cli) writes has this service principal, named for the default Graph address. [Sign in with the Azure CLI](../../clients/azure-cli.md#sign-in) gives the whole sign-in.

**What the sample does:**

1. Writes a seed with `azure-double init`, changes its Graph address to the test's listener, and starts Azure Double.
2. Runs `az ad user list` and `az ad group list`, and gets the seed's 2 users and its `Operators` group.
3. For each user, runs `az ad user show` to get the ID, then `az ad group member check --group Operators`, which reports that Alex is a member and Blake isn't.
