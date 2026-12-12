# Azure Double CLI

The `azure-double` command-line program lets people and scripts work with Azure Double from a terminal. Command groups use the form `azure-double <group> [<subgroup>] <command> [arguments]`.

Run `azure-double --help` to see the available command groups and options. Running `azure-double` without arguments shows the same help. Neither invocation starts an emulator or waits for input.

For scripts, use `azure-double --version`. It writes one line to standard output: the package name, a space, and the package version. Help and version both exit with status `0` on success.

An unknown command, unknown option, or extra argument exits with status `2`. The CLI names the unexpected argument on standard error and leaves standard output empty. Run `azure-double --help` to check the spelling and syntax.

## Build the CLI

The [Rust workspace](../CONTRIBUTING.md#build-and-check-the-rust-workspace) builds the executable. From the repository root:

1. Build the package.

   ```console
   $ cargo build --locked -p azure-double
       Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.01s
   $ echo "exit $?"
   exit 0
   ```

   The first build also prints a `Compiling` line for each crate.

2. Run the executable from `target/debug`, as the examples on this page do. To run it by name, add `target/debug` to your `PATH`.

## Show help

The help starts with a notice that Azure Double never stands in for Azure in production. `Usage` lists the options, `Commands` lists the commands that stand alone, `Command groups` lists the groups and the syntax that each one uses, `Management commands` lists the commands that read or change a running Azure Double, and `Options` describes each option.

```console
$ ./target/debug/azure-double --help
Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Commands:
  start  Run Azure Double on this machine.
  Run 'azure-double start --help' for its options.

Command groups:
  directory   Check directory configuration.
  management  Print the reference for the management commands and API.
  portal      Run the Azure Double portal on this machine.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Management commands:
  tenant import           Create a tenant from a JSON file of Microsoft Graph resources, or replace one at the version you read.
  tenant list             List the tenants, with how many resources of each kind they have.
  tenant show             Show a whole tenant as a tenant document.
  tenant delete           Delete a tenant and everything in it, at the version you read.
  tenant resource list    List the resources of one kind in a tenant.
  tenant resource show    Show one resource in a tenant.
  tenant resource set     Create a resource in a tenant, or replace one at the version you read.
  tenant resource delete  Delete a resource that nothing else refers to, at the version you read.
  fault list              List the fault rules.
  fault show              Show one fault rule and how many more requests it answers.
  fault set               Answer the next requests on a Microsoft Graph path with 429 Too Many Requests, or change such a rule at the version you read.
  fault delete            Delete a fault rule at the version you read.
  These read or change a running Azure Double.
  Run 'azure-double <command> --help' for a command's options.

Options:
  --help     Show this help.
  --version  Print the package name and version.
$ echo "exit $?"
exit 0
```

## Check a directory configuration

A directory configuration is a JSON file that groups an organization with its users, groups, and applications, using fictional test data. The tenant wrapper is specific to this file; its organization, user, group, and application objects use a supported subset of the Microsoft Graph v1.0 [organization](https://learn.microsoft.com/en-us/graph/api/resources/organization?view=graph-rest-1.0), [user](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0), [group](https://learn.microsoft.com/en-us/graph/api/resources/group?view=graph-rest-1.0), and [application](https://learn.microsoft.com/en-us/graph/api/resources/application?view=graph-rest-1.0) resource fields. The application fields also follow the [Microsoft Graph app manifest](https://learn.microsoft.com/en-us/entra/identity-platform/reference-microsoft-graph-app-manifest). `azure-double directory check <file>` checks that a file has this shape. It only reads the file: it doesn't change the file, start an emulator, or contact Azure. Run `azure-double directory --help` to list the command and its syntax.

Check a file after you write or change it, and in a script before you rely on it. The exit status says whether the file is valid, and the report names the field to fix. Use fictional data only; never put production credentials in the file.

The following table lists every field this checker accepts. It supports only the listed subset of Microsoft Graph fields; a field the table doesn't list is an error, even if Microsoft Graph supports it. Every listed field is required unless marked optional, so a misspelled name fails instead of being ignored. Directory object IDs and application IDs are GUID strings; comparisons ignore case. A GUID has the form `8-4-4-4-12`, such as `c0fd8166-d256-4c8a-9b82-d62dff44d8e5`. A string that must not be empty also can't contain only spaces.

| Object | Field | Type | Rule |
|---|---|---|---|
| Root | `tenants` | Array of tenant entries | Holds at least one entry. Each entry groups one organization with its directory objects; it is not a Microsoft Graph resource. |
| Tenant entry | `organization` | [organization](https://learn.microsoft.com/en-us/graph/api/resources/organization?view=graph-rest-1.0) object | Contains the organization's Graph properties listed below. |
| Tenant entry | `users` | Array of [user](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0) objects | Can be empty. |
| Tenant entry | `groups` | Array of [group](https://learn.microsoft.com/en-us/graph/api/resources/group?view=graph-rest-1.0) objects | Can be empty. |
| Tenant entry | `applications` | Array of [application](https://learn.microsoft.com/en-us/graph/api/resources/application?view=graph-rest-1.0) objects | Can be empty. |
| Organization | `id` | GUID string | Unique among the file's organizations. |
| Organization | `displayName` | String | Not empty. |
| Organization | `verifiedDomains` | Array of [verifiedDomain](https://learn.microsoft.com/en-us/graph/api/resources/verifieddomain?view=graph-rest-1.0) objects | Holds at least one domain. |
| verifiedDomain | `name` | String | Not empty, and unique among the file's verified domains. |
| verifiedDomain | `capabilities` | String | The domain capabilities. |
| verifiedDomain | `isDefault` | Boolean | `true` or `false`. |
| verifiedDomain | `isInitial` | Boolean | `true` or `false`. |
| verifiedDomain | `type` | String | Not empty. |
| User | `id` | GUID string | Unique among users and groups in its tenant. |
| User | `userPrincipalName` | String | Not empty. |
| User | `displayName` | String | Not empty. |
| User | `accountEnabled` | Boolean | `true` or `false`. |
| User | `mailNickname` | String | Not empty. |
| User | `passwordProfile` | [passwordProfile](https://learn.microsoft.com/en-us/graph/api/resources/passwordprofile?view=graph-rest-1.0) object | Contains the password properties listed below. |
| passwordProfile | `password` | String | Not empty. Use a fictional value. |
| passwordProfile | `forceChangePasswordNextSignIn` | Boolean | Optional; `true` or `false`. |
| passwordProfile | `forceChangePasswordNextSignInWithMfa` | Boolean | Optional; `true` or `false`. |
| Group | `id` | GUID string | Unique among users and groups in its tenant. |
| Group | `displayName` | String | Not empty. |
| Group | `mailNickname` | String | Not empty. |
| Group | `mailEnabled` | Boolean | `true` or `false`. |
| Group | `securityEnabled` | Boolean | `true` or `false`. |
| Group | `members` | Array of [directoryObject](https://learn.microsoft.com/en-us/graph/api/resources/directoryobject?view=graph-rest-1.0) references | Each entry has an `id` GUID string matching a user or group in the same tenant. Can be empty. |
| Application | `id` | GUID string | The object's identifier. |
| Application | `appId` | GUID string | Unique among the tenant's applications. |
| Application | `displayName` | String | Not empty. |
| Application | `web` | [webApplication](https://learn.microsoft.com/en-us/graph/api/resources/webapplication?view=graph-rest-1.0) object | Contains `redirectUris`. |
| web | `redirectUris` | Array of strings | Can be empty, but no string in it can be. |
| Application | `keyCredentials` | Array of [keyCredential](https://learn.microsoft.com/en-us/graph/api/resources/keycredential?view=graph-rest-1.0) objects | Can be empty. Each accepted object has `keyId`, `type`, and `usage`. |
| keyCredential | `keyId` | GUID | The credential identifier. |
| keyCredential | `type` | String | Not empty. |
| keyCredential | `usage` | String | Not empty. |
| Application | `requiredResourceAccess` | Array of [requiredResourceAccess](https://learn.microsoft.com/en-us/graph/api/resources/requiredresourceaccess?view=graph-rest-1.0) objects | Can be empty. |
| requiredResourceAccess | `resourceAppId` | String | Not empty. |
| requiredResourceAccess | `resourceAccess` | Array of [resourceAccess](https://learn.microsoft.com/en-us/graph/api/resources/resourceaccess?view=graph-rest-1.0) objects | Can be empty. |
| resourceAccess | `id` | GUID | The permission or app role identifier. |
| resourceAccess | `type` | String | `Scope` or `Role`. |

1. Save this fictional configuration as `directory.json`:

   ```json
   {
     "tenants": [
       {
         "organization": {
           "id": "784a16c7-f35a-4302-aea4-6f8c3619f42c",
           "displayName": "Home",
           "verifiedDomains": [
             {
               "capabilities": "Email, OfficeCommunicationsOnline",
               "isDefault": true,
               "isInitial": true,
               "name": "home.test",
               "type": "Managed"
             }
           ]
         },
         "users": [
           {
             "id": "e89b2e30-8b27-434e-886e-ab6c6ded30cb",
             "userPrincipalName": "member@home.test",
             "displayName": "Member",
             "accountEnabled": true,
             "mailNickname": "member",
             "passwordProfile": {
               "password": "not-a-real-password",
               "forceChangePasswordNextSignIn": true
             }
           }
         ],
         "groups": [
           {
             "id": "3b200c10-c256-4a6e-ab17-77b4b5825602",
             "displayName": "Administrators",
             "mailNickname": "administrators",
             "mailEnabled": false,
             "securityEnabled": true,
             "members": [
               {
                 "id": "e89b2e30-8b27-434e-886e-ab6c6ded30cb"
               }
             ]
           }
         ],
         "applications": [
           {
             "id": "d302a4d5-f369-4a90-97d8-43521d09c12e",
             "appId": "4011f379-f70e-4593-837d-9a40242fb760",
             "displayName": "Web app",
             "web": {
               "redirectUris": ["http://localhost:5080/signin-oidc"]
             },
             "keyCredentials": [
               {
                 "keyId": "c0fd8166-d256-4c8a-9b82-d62dff44d8e5",
                 "type": "AsymmetricX509Cert",
                 "usage": "Verify"
               }
             ],
             "requiredResourceAccess": [
               {
                 "resourceAppId": "00000003-0000-0000-c000-000000000000",
                 "resourceAccess": [
                   {
                     "id": "df021288-bdef-4463-88db-98f22de89214",
                     "type": "Role"
                   }
                 ]
               }
             ]
           }
         ]
       }
     ]
   }
   ```

2. Check the file. A valid file prints one line with the counts and exits with status `0`:

   ```console
   $ ./target/debug/azure-double directory check directory.json
   {"applications":1,"groups":1,"tenants":1,"users":1,"valid":true}
   $ echo "exit $?"
   exit 0
   ```

On success, the command writes one JSON object to standard output with `valid: true` and total `tenants`, `users`, `groups`, and `applications` counts, then exits with status `0`. If the file cannot be read, contains invalid JSON, or does not match the directory shape, it writes a JSON object with `valid: false` and an `errors` array to standard error, then exits with status `1`. The array lists each unknown field it reached, then the first rule the file breaks. Each error names the field path without echoing supplied values. Invalid JSON errors include the line and column. Unknown directory commands and missing or extra arguments exit with status `2` and show the command syntax.

In this run, `misspelled.json` is a copy of `directory.json` whose user also has a misspelled `acountEnabled` field. The report names that field and the command exits with status `1`:

```console
$ ./target/debug/azure-double directory check misspelled.json
{"errors":["tenants[0].users[0].acountEnabled: unknown field"],"valid":false}
$ echo "exit $?"
exit 1
```

In this run, the file doesn't exist, so the report on standard error names the file as the problem:

```console
$ ./target/debug/azure-double directory check missing.json
{"errors":["file: could not be read; check that it exists and is readable"],"valid":false}
$ echo "exit $?"
exit 1
```

## Start Azure Double

`azure-double start` runs Azure Double in the foreground: the portal and each emulated Azure service, each on its own listener. A *listener* is one TCP port that accepts HTTP connections. Every listener binds only to `127.0.0.1`, the loopback address that only programs on the same machine can reach, and speaks plain HTTP, so no certificate is needed. When every listener accepts connections, the command lists each endpoint and the Azure CLI commands that register those endpoints as a cloud, then waits. Press Ctrl+C, or send SIGINT or SIGTERM, to stop every listener; the command then exits with status `0`.

The following table lists the listeners. Each one uses a fixed port by default, so a cloud registered with the Azure CLI keeps working each time Azure Double starts. Set a port to `0` to let the operating system choose a free one.

| Listener | Serves | Default port | Option |
|---|---|---|---|
| Portal | The [portal](portal.md) pages and `/api/status` | 7400 | `--portal-port <port>` |
| Resource Manager | Azure Resource Manager, the control plane that creates and manages resources | 7401 | `--resource-manager-port <port>` |
| Sign-in authority | The Microsoft Entra sign-in authority, which signs users and applications in and issues their tokens | 7402 | `--authority-port <port>` |
| Microsoft Graph | Microsoft Graph, the API for directory objects such as users, groups, and applications | 7403 | `--graph-port <port>` |
| Key Vault | Azure Key Vault, which stores secrets, keys, and certificates. A client reaches each vault at its own host name, as [Register with the Azure CLI](#register-with-the-azure-cli) describes | 7404 | `--key-vault-port <port>` |

Each listener serves the routes of the [providers](providers.md) built into the executable for its service. A path that no route matches gets `501` on every listener but the portal, which serves its own pages for it, as the [provider guide](providers.md#matching-order) describes.

In this run, `timeout` sends SIGINT after two seconds, as Ctrl+C does:

```console
$ timeout --preserve-status -s INT 2 ./target/debug/azure-double start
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
$ echo "exit $?"
exit 0
```

For scripts, `--output json` writes one JSON object when every listener is ready, instead of the banner:

```console
$ ./target/debug/azure-double start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --output json
{"endpoints":{"authority":"http://127.0.0.1:53630/","graph":"http://127.0.0.1:53631/","keyVault":"http://127.0.0.1:53632/","portal":"http://127.0.0.1:53628/","resourceManager":"http://127.0.0.1:53629/"},"ready":true}
```

The command binds every listener before it prints anything. If one can't bind, it closes the listeners it already bound, writes the reason and the option that moves that listener to standard error, and exits with status `1`. In this run, another `azure-double start` already uses the default ports:

```console
$ ./target/debug/azure-double start --portal-port 0 --authority-port 0 --graph-port 0
Port 7401 is already in use, so the Resource Manager listener can't start. Stop the program that uses it, or choose another port with --resource-manager-port.
$ echo "exit $?"
exit 1
```

An unknown option, a missing value, an invalid port, two listeners given the same port other than `0`, or an output format other than `json` exits with status `2`, as other [usage errors](#usage-errors) do. Run `azure-double start --help` to list the options. The defaults count, so `--graph-port 7400` clashes with the portal:

```text
--portal-port and --graph-port both choose port "7400". Run 'azure-double start --help' for usage.
```

### Register with the Azure CLI

`az cloud register` records the endpoints of a cloud in the Azure CLI's configuration, and `az cloud set` selects the cloud that later commands use. `az cloud set --name AzureCloud` switches back to public Azure. The command that `azure-double start` prints gives a value only for each endpoint that the Azure CLI uses with a service Azure Double emulates. The following table lists those options and what the Azure CLI uses each one for, as [Azure CLI 2.94.1](https://github.com/Azure/azure-cli/tree/4e50574c20036bc712cf918e63d211c2a35eb32a) defines them in [`cloud/__init__.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/__init__.py#L46-L61) and [`core/cloud.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py).

| Option | Value | What the Azure CLI uses it for |
|---|---|---|
| `--endpoint-resource-manager` | The Resource Manager listener | Every request to Azure Resource Manager |
| `--endpoint-active-directory` | The sign-in authority listener, without a trailing slash, as the Azure CLI writes the public cloud's authority | `az login` and every token request |
| `--endpoint-active-directory-resource-id` | `https://management.core.windows.net/`, the public cloud's value, which Resource Manager accepts as a token audience | The audience of the tokens that the Azure CLI [requests](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L141) for Resource Manager |
| `--endpoint-microsoft-graph-resource-id` | The Microsoft Graph listener | Both the address and the token audience of the requests that [`az ad` and `az role`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L36-L44) send to Microsoft Graph |
| `--suffix-keyvault-dns` | `.vault.localhost:` followed by the Key Vault listener's port | The host name of each vault that the `az keyvault` commands reach |

`az cloud register` [requires](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/custom.py#L96-L105) only the first three options. When a cloud leaves its `management` endpoint unset, the Azure CLI [fills it in](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L685-L688) from the Resource Manager endpoint. `--skip-endpoint-discovery` keeps the Azure CLI from asking Resource Manager for the other endpoints. The command leaves every other endpoint and suffix unset, because the Azure CLI reads them only for services that Azure Double doesn't emulate, such as Azure Storage, Azure Data Lake, and the retired Azure AD Graph. Most commands that read an unset endpoint or suffix stop there with the Azure CLI's own [error](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L140-L147) that it "is not set but is used". Two kinds of command reach an address anyway, and neither reaches a service that Azure Double emulates:

- A Managed HSM data-plane command, such as `az keyvault key list --hsm-name contoso`, builds an address from `--hsm-name` and the Managed HSM suffix (through [`hsm_url_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L85-L86) or [`data_plane_hsm_name_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L93-L97)), and [leaves the suffix out](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_validators.py#L540-L548) when the cloud doesn't set one. With this cloud selected, it reaches `https://contoso`, wherever the system's resolver sends that name. The [commands that create, show, and delete](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L151-L153) a Managed HSM take `--hsm-name` as a [plain name](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L88-L91) and send it to Resource Manager. `az cloud register` has no option for the Managed HSM suffix, but `az cloud update` can add it to the registered cloud from a configuration file. A suffix under `.invalid`, which [RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.4) reserves so that it never resolves, makes the data-plane commands fail without leaving the machine:

  ```text
  az cloud update --name AzureDouble --skip-endpoint-discovery --cloud-config "@mhsm.json"
  ```

  Here `mhsm.json` contains `{"suffixes": {"mhsmDns": ".managedhsm.invalid"}}`.
- When the cloud names no extension mirror, the Azure CLI reads extension information from its public defaults, as it does with public Azure. A command that installs or updates an extension, such as `az extension add` or the first run of `az interactive`, reads the [extension index](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/extension/_index.py#L11-L36). A command that the Azure CLI doesn't recognize, such as a misspelled one, reads the [extension command list](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/extension/dynamic_install.py#L17-L33) to find an extension that provides it, downloading the list again when its cached copy is missing or more than ten days old.

The Azure CLI reaches a vault at `https://`, followed by the vault's name and the Key Vault suffix, as its [`_get_base_url_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_validators.py#L536-L551) function builds it. In public Azure the suffix is [`.vault.azure.net`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L388), and with the suffix above the vault `contoso` is `https://contoso.vault.localhost:7404`. Every vault shares the Key Vault listener, which tells them apart by the request's `Host` header. Before an `az keyvault` command reaches a vault, two more things must hold:

- The listener must accept HTTPS, which the Azure CLI uses for every vault. Azure Double's listeners speak plain HTTP, so an `az keyvault` command that sends a request to a vault doesn't reach the Key Vault listener, whether or not the vault's name resolves. [Clients that refuse HTTP](design/values.md#clients-that-refuse-http) describes how released clients reach Azure Double over TLS.
- The vault's host name must resolve to `127.0.0.1`. [RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.3) reserves every name under `localhost` for the loopback address, but not every resolver applies that. On Windows, the Python that the Azure CLI 2.94.1 installer bundles fails to resolve `contoso.vault.localhost`. On Azure Linux 3, the Azure CLI 2.94.1 package runs the system's Python, which asks only the hosts file and then DNS, as `hosts: files dns` in `/etc/nsswitch.conf` sets, so the name resolves only if the DNS server answers for it. Azure Double doesn't answer name lookups, so where the resolver doesn't resolve a vault's name, an `az keyvault` command fails before it reaches the listener. Azure Double asks for no hosts file entries.

`az login` needs HTTPS as well. The Azure CLI [passes](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/auth/identity.py#L80-L110) the `--endpoint-active-directory` value, followed by a tenant, to MSAL for Python as its authority. MSAL for Python 1.39.0, the version that Azure CLI 2.94.1 installs, [raises an error](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/authority.py#L260-L281) for an authority whose scheme isn't `https`, so `az login` doesn't sign in against the plain-HTTP sign-in authority listener. [Clients that refuse HTTP](design/values.md#clients-that-refuse-http) describes how released clients reach Azure Double over TLS.

A managed identity isn't part of a cloud's configuration, so the printed command doesn't register one. `az login --identity` gets its token through the managed identity client of MSAL for Python. In [version 1.39.0](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L427-L472), that client first looks for the settings of Service Fabric (`IDENTITY_ENDPOINT`, `IDENTITY_HEADER`, and `IDENTITY_SERVER_THUMBPRINT`), App Service (`IDENTITY_ENDPOINT` and `IDENTITY_HEADER`), Azure Machine Learning (`MSI_ENDPOINT` and `MSI_SECRET`), and [Azure Arc](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L385-L395) (`IDENTITY_ENDPOINT` and `IMDS_ENDPOINT`, or an installed Arc agent), and asks the endpoint the first one it finds names. Only when none is present does it [ask the Azure Instance Metadata Service](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L482-L493) at `http://169.254.169.254`, or the origin that the `AZURE_POD_IDENTITY_AUTHORITY_HOST` environment variable names.

## Start the portal

`azure-double portal start` runs only the portal listener, with no other Azure Double service. It binds only to `127.0.0.1`, chooses a free port by default, and prints its URL when the listener is ready. Open that URL in a browser. Press Ctrl+C, or send SIGINT or SIGTERM on Unix, to stop the server; the command then exits with status `0`.

The command serves the portal pages and scripts embedded in the executable. It reads no portal files at run time, contacts no CDN, and makes no outbound calls. Browser navigation stays on the loopback origin.

| Command | Behavior |
|---|---|
| `azure-double portal start` | Choose a free port and print a human-readable readiness line. |
| `azure-double portal start --port <port>` | Bind the selected local port. Use `0` to let the operating system choose one. |
| `azure-double portal start --output json` | Print one JSON readiness object containing `url` and `ready: true`. |

Direct requests to `/` and `/about` open the Overview and About pages. The live status view reads `GET /api/status`. That JSON response reports the running portal address, Azure Double package version, and available CLI capabilities. It contains no configuration values or credentials.

Requests under `/api/management` go to the management API, which [Manage Azure Double](management.md) describes. For pages and built assets, `GET` serves the content and `HEAD` returns the same status and headers without the body. Unknown paths return `404`; other methods return `405` with `Allow: GET, HEAD`. If a selected port is already in use, the command prints an actionable error to standard error and exits with status `1`. The [Portal guide](portal.md) describes the pages and status view.

In this run, the portal starts on a free port, which differs on each run:

```console
$ ./target/debug/azure-double portal start
Portal ready at http://127.0.0.1:34449/ (press Ctrl+C to stop)
```

With `--output json`, the readiness line is one JSON object:

```console
$ ./target/debug/azure-double portal start --output json
{"url":"http://127.0.0.1:39373/","ready":true}
```

In this run, a second command asks for the port that the first portal already uses. Standard output stays empty, and the error names the port:

```console
$ ./target/debug/azure-double portal start --port 34449
Port 34449 is already in use. Stop the program that uses it, or choose another port with --port.
$ echo "exit $?"
exit 1
```

## Manage a running Azure Double

The management commands, such as `azure-double tenant import` and `azure-double fault set`, read or change the data of a running Azure Double through its management API. Each one sends one HTTP request to the portal listener, at `http://127.0.0.1:7400/` unless `--portal <url>` names another loopback address, and prints the answer as text, or as the API's JSON with `--output json`. The portal sends the same requests. `azure-double management reference` prints every management command with its request and options. [Manage Azure Double](management.md) describes how to use them and how a provider declares them.

## Banner
When standard error is an interactive terminal, `azure-double` and `azure-double --help` write a small banner to standard error before the help. The banner shows the Azure Double mark, a blue cube tilted on its corner with a half-filled white circle, beside the name and a one-line description. It takes eight lines of art followed by one blank line before the help. The art is 16 columns wide, and the widest line, the one with the description, is 59 columns. The banner is written in one piece and never waits for input. Other invocations, including `--version` and usage errors, never show it, and standard output never contains the banner, color, or escape sequences.

The banner draws the cube in the 256-color palette's blue: index 32, which the standard xterm palette defines as `#0087D7`. The circle uses index 231, which that palette defines as `#FFFFFF`. The contrast ratios here assume the standard xterm palette, because a terminal theme can redefine both colors. The blue has a contrast ratio of 5.45:1 against a black terminal background, 4.32:1 against `#1E1E1E`, and 3.86:1 against white, above the 3:1 that [WCAG 2.1](https://www.w3.org/TR/WCAG21/#non-text-contrast) asks of graphics. The white circle always sits on the blue, at 3.86:1. The name and description use the terminal's own text color.

The banner and color follow where standard error goes, and the following table shows each case.

| Standard error | `NO_COLOR` | Result |
|---|---|---|
| Interactive terminal | Unset or empty | Banner in color |
| Interactive terminal | Any other value | Banner without color: the cube in the terminal's text color with the circle as a cutout, and no ANSI escape sequences |
| File, pipe, or closed | Any | Nothing on standard error |

To keep color off, set `NO_COLOR` to any non-empty value, as the [NO_COLOR convention](https://no-color.org/) describes. For example, `NO_COLOR=1 azure-double --help` shows the banner without color. The CLI doesn't read `TERM`, so it still writes 256-color escape sequences when `TERM` is `dumb` or names a 16-color terminal. On a terminal that can't show those colors, set `NO_COLOR`. To hide the banner entirely, redirect standard error, as in `azure-double --help 2>/dev/null`. The help on standard output stays the same in every case.

This screenshot shows the banner in color, because the color carries meaning there. The console block after it shows the same run without color.

![Terminal running azure-double --help with the color banner above the help, callouts 1 to 4. No user data shown.](images/cli-banner.png)

1. The help command, run on an interactive terminal.
2. The banner on standard error: the mark in 256-color blue with a white circle, beside the name and description.
3. The help on standard output, the same as without a terminal.
4. The exit status.

To see the banner without color, set `NO_COLOR`. In this run, `script` gives the CLI a terminal, and `sed` trims the spaces that pad each line of the art:

```console
$ NO_COLOR=1 script -qec './target/debug/azure-double --help' /dev/null | sed 's/ *\r*$//'
        ▄▄█▄
   ▄▄▄▀▀▀▀██▄
▄███▀  ██▄▄▀█
 ██    ▀███▄ █    Azure Double
  █     ▀██▀ ██   Local test doubles for Azure applications
   █▄    ▀▀▄███▀
   ▀██▄▄▄▄▀▀▀
    ▀█▀▀

Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Commands:
  start  Run Azure Double on this machine.
  Run 'azure-double start --help' for its options.

Command groups:
  directory   Check directory configuration.
  management  Print the reference for the management commands and API.
  portal      Run the Azure Double portal on this machine.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Management commands:
  tenant import           Create a tenant from a JSON file of Microsoft Graph resources, or replace one at the version you read.
  tenant list             List the tenants, with how many resources of each kind they have.
  tenant show             Show a whole tenant as a tenant document.
  tenant delete           Delete a tenant and everything in it, at the version you read.
  tenant resource list    List the resources of one kind in a tenant.
  tenant resource show    Show one resource in a tenant.
  tenant resource set     Create a resource in a tenant, or replace one at the version you read.
  tenant resource delete  Delete a resource that nothing else refers to, at the version you read.
  fault list              List the fault rules.
  fault show              Show one fault rule and how many more requests it answers.
  fault set               Answer the next requests on a Microsoft Graph path with 429 Too Many Requests, or change such a rule at the version you read.
  fault delete            Delete a fault rule at the version you read.
  These read or change a running Azure Double.
  Run 'azure-double <command> --help' for a command's options.

Options:
  --help     Show this help.
  --version  Print the package name and version.
$ echo "exit $?"
exit 0
```

With standard error redirected, the help starts on its first line:

```console
$ ./target/debug/azure-double --help 2>/dev/null | head -n 1
Azure Double is a test double. It never stands in for Azure in production.
$ echo "exit $?"
exit 0
```

To keep a screen reader from reading the art, run `azure-double --help 2>/dev/null`. The help is on standard output, so the screen reader reads only the help.

## Print the version

The version line has two fields separated by one space, so a script can split it.

```console
$ ./target/debug/azure-double --version
azure-double 0.1.0
$ echo "exit $?"
exit 0
```

## Usage errors

The error names the unexpected argument in double quotes. Quotes, backslashes, and control characters in the argument are escaped, as in `"a\"b"`.

```console
$ ./target/debug/azure-double --verbose
Unknown command or option "--verbose". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
$ ./target/debug/azure-double --version now
Unexpected argument "now". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
```

The message goes to standard error only. Hiding standard error leaves no output, and hiding standard output leaves the message:

```console
$ ./target/debug/azure-double serve 2>/dev/null
$ echo "exit $?"
exit 2
$ ./target/debug/azure-double serve >/dev/null
Unknown command or option "serve". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
```

## Exit status

The CLI picks its exit status like this:

```mermaid
flowchart TD
    start["azure-double [arguments]"] --> first{"First argument"}
    first -- "none or --help" --> extra{"Another argument?"}
    first -- "--version" --> extra
    first -- "start" --> startcmd["Start command<br/>see Start Azure Double"]
    first -- "directory" --> dircmd["Directory command<br/>see Check a directory configuration"]
    first -- "a management command" --> mgmtcmd["Management command<br/>see Manage a running Azure Double"]
    first -- "anything else" --> usage["Error on standard error<br/>exit 2"]
    extra -- "yes" --> usage
    extra -- "no" --> write{"Output written?"}
    write -- "yes" --> ok["exit 0"]
    write -- "no" --> fail["exit 1"]
```

| Status | Meaning |
|---|---|
| `0` | Help or version was written to standard output, `directory check` found the file valid, `start` or `portal start` stopped after Ctrl+C, or a management command succeeded. |
| `1` | `directory check` found the file unreadable or invalid, `start` or `portal start` couldn't bind a listener, or Azure Double refused a management request or didn't answer it, and the CLI reported it on standard error; or the CLI couldn't write its output and printed no message. |
| `2` | Usage error. Standard error names the problem and where to find the syntax. |

Status `1` appears when standard output can't accept the text, as with a full device:

```console
$ ./target/debug/azure-double --version >/dev/full
$ echo "exit $?"
exit 1
```

## Test the CLI

The [CLI tests](../crates/azure-double/tests/cli.rs) run the executable the way a person or script does. They check the help text, the version line, usage errors and their exit status, directory validation, and that no invocation waits for input. The [start tests](../crates/azure-double/tests/start.rs) run `azure-double start` and send HTTP requests to each listener. The `terminal` tests run the CLI on a pseudo-terminal and check when the banner and its color appear. The [management tests](../crates/azure-double/tests/management.rs) and [fault tests](../crates/azure-double/tests/fault.rs) start Azure Double, send management commands and API requests to it, and check the answers, the errors, and the versions.

```console
$ cargo test --locked -p azure-double --test cli
    Finished `test` profile [unoptimized + debuginfo] target(s) in 1.22s
     Running tests/cli.rs (target/debug/build/azure-double/4a5682befa394a00/out/cli-4a5682befa394a00)

running 30 tests
test directory_check_accepts_ids_that_differ_only_across_tenants ... ok
test directory_check_rejects_broken_membership_without_leaking_values ... ok
test directory_check_rejects_a_misspelled_field ... ok
test directory_check_reports_counts_for_valid_configuration ... ok
test directory_check_names_every_unknown_field_without_its_value ... ok
test help_lists_groups_and_notice ... ok
test help_lists_the_start_command ... ok
test directory_check_usage_errors_show_the_command_syntax ... ok
test directory_check_rejects_malformed_json_without_echoing_input ... ok
test start_help_lists_each_listener_option_and_its_default ... ok
test directory_check_rejects_each_root_rule_by_field_path ... ok
test directory_help_lists_the_check_command ... ok
test portal_help_lists_start_options ... ok
test portal_rejects_invalid_arguments_with_group_help ... ok
test start_rejects_invalid_arguments_with_its_help ... ok
test directory_check_rejects_each_application_rule_by_field_path ... ok
test version_output_is_machine_readable ... ok
test unknown_command_is_actionable ... ok
test directory_check_rejects_each_user_rule_by_field_path ... ok
test directory_check_rejects_each_group_rule_by_field_path ... ok
test closed_stdin_does_not_block ... ok
test directory_check_rejects_each_tenant_rule_by_field_path ... ok
test terminal::version_on_terminal_has_no_banner ... ok
test terminal::empty_no_color_keeps_color ... ok
test terminal::no_color_respected ... ok
test terminal::no_color_keeps_banner ... ok
test terminal::help_redirected_to_file_stays_plain ... ok
test terminal::banner_precedes_help ... ok
test terminal::banner_only_on_terminal ... ok
test terminal::usage_errors_on_terminal_show_only_the_error ... ok

test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s

$ echo "exit $?"
exit 0
```
