# Get started with Azure Double

<!-- cargo xtask guide-check runs every runnable block on this page and compares its output with the lines shown. docs/xtask.md#cargo-xtask-guide-check describes the words after each block's language. -->

Azure Double runs local fakes of Azure services on one machine, so an application's tests can call them in place of Azure. This guide takes you from the source to a running Azure Double with a test tenant in it, and registers it as a cloud in the Azure CLI. Each step shows the commands to run and what they print, so you can check that each step worked before you go on.

You need:

- An Azure Linux 4 machine on x86-64 to run Azure Double. Every listener accepts connections only from programs on that machine.
- The Rust toolchain on the machine that builds the release, as the [contribution guide](../CONTRIBUTING.md#build-and-check-the-rust-workspace) describes.
- The .NET 10 SDK if you build and run .NET clients.
- [curl](https://curl.se/) for the requests in this guide, and the [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/install-azure-cli-linux) to register Azure Double as a cloud.

In the runs shown here, Azure Double runs as an account named `dev`, whose home directory is `/home/dev`.

## 1. Build and install the release

From the root of the repository, `cargo xtask package` builds the release for Linux on x86-64 and writes its three files to `target/package`: an installer, a `tar.gz` archive of the files it installs, and `SHA256SUMS`, which holds their checksums. [cargo xtask package](xtask.md#cargo-xtask-package) describes the task and its output:

```console runnable build copy=target/package
$ cargo xtask package
...
```

Copy the three files to the machine that runs Azure Double. In the directory that holds them, check the files and run the installer with `sh`. After it installs `azure-double`, the installer can point Azure's built-in host names, such as `graph.microsoft.com`, at Azure Double on this machine. This guide reaches Azure Double at its own addresses on `127.0.0.1`, so `--name-resolution no` declines that change without a question, and the installer prints the command that makes it later. That command starts with `sudo` when the machine has `sudo`, so `[..]` stands for the words that differ:

```console runnable
$ sha256sum --check SHA256SUMS
azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh: OK
azure-double-0.1.0-x86_64-unknown-linux-gnu.tar.gz: OK
$ sh azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh --name-resolution no
Installed azure-double 0.1.0 in /home/dev/.local/bin/azure-double.
To point Azure's host names at Azure Double later, run[..] '/home/dev/.local/bin/azure-double' hosts apply
$ azure-double --version
azure-double 0.1.0
```

[Install the CLI](cli.md#install-the-cli) describes where the installer puts `azure-double`, what it does when that directory isn't on `PATH`, what it asks on a terminal, and how to uninstall it.

## 2. Start Azure Double

`azure-double start` runs the portal and each emulated service in the foreground, each on its own port of `127.0.0.1`. When every listener accepts connections, it prints each endpoint and the Azure CLI commands that register them:

```console runnable background
$ azure-double start
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   http://127.0.0.1:7401/
  Sign-in authority  http://127.0.0.1:7402/
  Microsoft Graph    http://127.0.0.1:7403/
  Key Vault          http://127.0.0.1:7404/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name AzureDouble --endpoint-resource-manager http://127.0.0.1:7401/ --endpoint-active-directory http://127.0.0.1:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id http://127.0.0.1:7403/ --suffix-keyvault-dns .vault.localhost:7404 --skip-endpoint-discovery
  az cloud set --name AzureDouble

Press Ctrl+C to stop.
```

From a second terminal on the same machine, ask the portal for its status:

```console runnable
$ curl -sS http://127.0.0.1:7400/api/status
{"status":"ready","version":"0.1.0","portal":{"status":"running","address":"http://127.0.0.1:7400/"},"capabilities":["directory check"]}
```

Every listener speaks plain HTTP by default. [Start Azure Double](cli.md#start-azure-double) lists the listeners and the options that change their ports. Press Ctrl+C in the first terminal to stop Azure Double.

### Serve HTTPS

Some released clients refuse plain HTTP: they ask for sign-in metadata, keys, and tokens only over HTTPS, as [Clients that refuse HTTP](design/values.md#clients-that-refuse-http) describes. For them, give each listener an *origin*, the scheme, host, and port that clients use to reach it. A listener with an origin speaks HTTPS, and presents a certificate from the *installation root*, a certificate authority that Azure Double creates for this account the first time it needs one. Start Azure Double again with an HTTPS origin for every service listener:

```console runnable background
$ azure-double start --resource-manager-origin https://localhost:7401 --authority-origin https://localhost:7402 --graph-origin https://localhost:7403 --key-vault-origin https://localhost:7404
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   https://localhost:7401/
  Sign-in authority  https://localhost:7402/
  Microsoft Graph    https://localhost:7403/
  Key Vault          https://localhost:7404/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --suffix-keyvault-dns .vault.localhost:7404 --skip-endpoint-discovery
  az cloud set --name AzureDouble

Press Ctrl+C to stop.
```

Leave it running for the rest of this guide. A client accepts these certificates only when it trusts the installation root. `azure-double certificate export` writes the root certificate for a program that takes a certificate file, such as `curl --cacert`. The [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) listener answers `501`, because no route matches the path `/`:

```console runnable
$ azure-double certificate export > root.pem
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert root.pem https://localhost:7403/
501
```

`azure-double certificate env` prints the settings that make every program started from one shell trust the root, without changing the system's trust store. [Trust the root in one shell](cli.md#trust-the-root-in-one-shell) describes each setting. Apply them with `eval`, and curl then trusts the root without `--cacert`:

```console runnable
$ azure-double certificate env
export SSL_CERT_DIR='/home/dev/.local/state/azure-double/certificates'
export NODE_EXTRA_CA_CERTS='/home/dev/.local/state/azure-double/installation-root-certificate.pem'
$ eval "$(azure-double certificate env)"
$ curl -sS -o /dev/null -w '%{http_code}\n' https://localhost:7403/
501
```

[Serve a listener over HTTPS](cli.md#serve-a-listener-over-https) describes origins with other host names, and [Manage the installation root](cli.md#manage-the-installation-root) describes the other ways to trust the root, including the system trust store.

## 3. Seed a tenant

A tenant is one [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) directory: its organization and the users, groups, applications, and service principals in it. A *tenant document* describes a tenant as a JSON object, with each resource in the shape that Microsoft Graph v1.0 publishes for it and with the IDs you choose. Save this document as `seed.json`. It holds the fictional Contoso organization with one user, one group that contains the user, and one application with its service principal:

```json file=seed.json
{
  "organization": {
    "id": "975b7a10-c962-476d-89ce-5bbafa8c8941",
    "displayName": "Contoso",
    "verifiedDomains": [
      { "name": "contoso.example", "isDefault": true, "isInitial": true, "type": "Managed" }
    ]
  },
  "users": [
    {
      "id": "6c59d957-25f0-4222-b959-c738fcc2598e",
      "accountEnabled": true,
      "displayName": "Avery Fox",
      "mailNickname": "avery",
      "userPrincipalName": "avery@contoso.example",
      "userType": "Member",
      "passwordProfile": { "password": "Example-Pass-1!", "forceChangePasswordNextSignIn": false }
    }
  ],
  "groups": [
    {
      "id": "902b6599-9375-4980-b410-a52ae1d34de9",
      "displayName": "Testers",
      "groupTypes": [],
      "mailEnabled": false,
      "mailNickname": "testers",
      "securityEnabled": true,
      "members@odata.bind": [
        "https://graph.microsoft.com/v1.0/directoryObjects/6c59d957-25f0-4222-b959-c738fcc2598e"
      ]
    }
  ],
  "applications": [
    {
      "id": "61918f1d-5e2d-4ad8-8774-31752eff11cf",
      "appId": "4c1db1eb-f63a-40ad-967f-97d71871ef19",
      "displayName": "Contoso Test Client",
      "signInAudience": "AzureADMyOrg",
      "web": { "redirectUris": ["http://localhost:5381/signin-oidc"] }
    }
  ],
  "servicePrincipals": [
    {
      "id": "bf0d0b8c-bf68-4c9f-a883-e32af0b81ef6",
      "appId": "4c1db1eb-f63a-40ad-967f-97d71871ef19",
      "displayName": "Contoso Test Client",
      "accountEnabled": true,
      "servicePrincipalNames": ["4c1db1eb-f63a-40ad-967f-97d71871ef19"]
    }
  ]
}
```

The `organization`'s `id` is the tenant ID, and its verified domain is the domain that users sign in with. The user's `passwordProfile.password` and the group's `members@odata.bind`, the list of the group's members, are values that Microsoft Graph accepts when it creates a resource but never returns. Azure Double keeps them in the tenant. Use test credentials only. Import the document into the running Azure Double:

```console runnable
$ azure-double tenant import --document seed.json
tenant                  975b7a10-c962-476d-89ce-5bbafa8c8941
displayName             Contoso
users                   1
groups                  1
applications            1
servicePrincipals       1
appRoleAssignments      0
oauth2PermissionGrants  0
subscriptions           0
etag                    "1"

changes:
  {
    "groups[0].members@odata.bind[0]": "changed"
  }
```

The import stores the member's address as `directoryObjects/<id>`, a reference that holds no address in the cloud, and `changes` lists each field it stored in another form, as [Tenants](management.md#tenants) describes.

The command sends one request to the *management API*, the HTTP routes under `/api/management` on the portal listener that read and change Azure Double's data. A script can send the same request with any HTTP client. The body is `{"document": ...}` with the tenant document in it. This request creates a second tenant, Fabrikam, with only its organization:

```console runnable
$ curl -sS -X POST http://127.0.0.1:7400/api/management/tenants \
  -H 'Content-Type: application/json' \
  -d '{"document":{"organization":{"id":"2b2134c0-3c61-489c-b772-e4b148903e1c","displayName":"Fabrikam","verifiedDomains":[{"name":"fabrikam.example","isDefault":true,"isInitial":true,"type":"Managed"}]}}}'
{"appRoleAssignments":0,"applications":0,"changes":{},"displayName":"Fabrikam","etag":"\"2\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":0,"subscriptions":0,"tenant":"2b2134c0-3c61-489c-b772-e4b148903e1c","users":0}
```

The `etag` is the tenant's version. To replace a tenant, send the version you read, as [Versions and If-Match](management.md#versions-and-if-match) describes. [Tenants](management.md#tenants) lists every key a tenant document can hold.

## 4. Point clients at Azure Double

A released Azure client finds Azure Double through its own settings, such as the endpoints of a cloud. This version serves one service, Microsoft Graph's directory reads, and only for access tokens that a test issuer signs, because no Azure Double listener issues tokens yet. [Microsoft Graph](services/graph.md) lists the reads and shows the setup. A request that reaches the [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview), sign-in authority, or [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) listener gets `501`, and the [request log](#5-inspect-and-manage-azure-double) shows it as `unrouted`. A request to the Microsoft Graph listener without a valid token gets `401`:

```console runnable
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert root.pem https://localhost:7403/v1.0/users
401
```

The other thing that works now is registering Azure Double as a cloud in the Azure CLI.

### Register Azure Double with the Azure CLI

The Azure CLI keeps the endpoints of each cloud it knows. Run the commands that `azure-double start` printed to register Azure Double as a cloud named `AzureDouble` and select it:

```console runnable azure-cli
$ az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --suffix-keyvault-dns .vault.localhost:7404 --skip-endpoint-discovery
$ az cloud set --name AzureDouble
WARNING: Switched active cloud to 'AzureDouble'.
WARNING: Use 'az login' to log in to this cloud.
WARNING: Use 'az account set' to set the active subscription.
$ az cloud show --query endpoints.resourceManager --output tsv
https://localhost:7401/
```

The Azure CLI suggests `az login`, but registration is the only step that works at this version. `az login` and the commands that call Azure don't work with Azure Double yet. `az cloud set --name AzureCloud` switches back to public Azure. [Register with the Azure CLI](cli.md#register-with-the-azure-cli) describes what the Azure CLI uses each endpoint for.

### Not yet available

- Sign-in and commands that call Azure with the Azure CLI, such as `az login`: not yet available.
- Sign-in with the [Microsoft Authentication Library (MSAL)](https://learn.microsoft.com/en-us/entra/identity-platform/msal-overview) or [Azure Identity](https://learn.microsoft.com/en-us/dotnet/api/overview/azure/identity-readme): not yet available.
- Microsoft Graph with the [Microsoft Graph SDKs](https://learn.microsoft.com/en-us/graph/sdks/sdks-overview) and a token from a sign-in: not yet available. Microsoft.Graph 5.99.0 for .NET works with tokens from a test issuer, as [Microsoft Graph](services/graph.md#point-a-client-at-the-emulator) describes, for the reads it lists.
- Azure Key Vault with the Azure Key Vault client libraries: not yet available.
- Azure Resource Manager with the Azure management libraries: not yet available.

## 5. Inspect and manage Azure Double

Open the portal at `http://127.0.0.1:7400/` in a browser on the same machine. Its Overview and About pages each show the live status of the running Azure Double. The [portal guide](portal.md) describes the pages.

Each management command reads or changes the running Azure Double through the management API, which the portal's origin serves under `/api/management`. `azure-double tenant list` lists the tenants, with how many resources of each kind they hold:

```console runnable
$ azure-double tenant list
TENANT                                DISPLAY-NAME  USERS  GROUPS  APPLICATIONS  SERVICE-PRINCIPALS  APP-ROLE-ASSIGNMENTS  OAUTH2-PERMISSION-GRANTS  SUBSCRIPTIONS  ETAG
2b2134c0-3c61-489c-b772-e4b148903e1c  Fabrikam      0      0       0             0                   0                     0                         0              "2"
975b7a10-c962-476d-89ce-5bbafa8c8941  Contoso       1      1       1             1                   0                     0                         0              "1"
```

`azure-double tenant resource list` lists one kind of resource in a tenant, and `azure-double tenant show` prints a whole tenant as a tenant document, shortened here:

```console runnable
$ azure-double tenant resource list --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941 --collection users
ID                                    DISPLAY-NAME  ETAG
6c59d957-25f0-4222-b959-c738fcc2598e  Avery Fox     "2"
$ azure-double tenant show --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941
tenant       975b7a10-c962-476d-89ce-5bbafa8c8941
displayName  Contoso
etag         "1"

document:
  {
...
```

`azure-double --help` lists every management command, and `azure-double management reference` prints each one with its HTTP request and options. [Manage Azure Double](management.md) describes how to read and change tenants and fault rules from a script.

Every listener records each request it answers. When a client fails against Azure Double, `azure-double request list` shows which of its requests arrived and what answered each one. `--host graph` keeps the requests to the Microsoft Graph listener: the two that curl sent to `/` in step 2 and the one it sent to `/v1.0/users` in step 4. No route serves the path `/`, so the first two read `unrouted`, with status `501`. The users route answered the third with `401`, because it carried no token. Times and durations differ on every run, so `[..]` stands for them here:

```console runnable
$ azure-double request list --host graph
TIME                      HOST   METHOD  PATH         QUERY  STATUS  DURATION-MS  ANSWERED-BY
[..]  graph  GET     /                   501     [..]  unrouted
[..]  graph  GET     /                   501     [..]  unrouted
[..]  graph  GET     /v1.0/users         401     [..]  route:users
```

The log never records headers, bodies, or tokens, and it keeps only the `api-version` value of a query. [Request log](management.md#request-log) describes the other filters, how to keep the log in a file, and how to troubleshoot a failing client.

When you're done, press Ctrl+C in the terminal that runs `azure-double start`.
