# Start Azure Double

`azure-double start` runs the portal and each emulated Azure service in the foreground, each on its own TCP port. Every listener binds only to `127.0.0.1`. The portal speaks plain HTTP and advertises `127.0.0.1`; by default the services speak plain HTTP and advertise `localhost`. A service speaks HTTPS only when given an [origin option](#serve-a-listener-over-https). When every listener accepts connections, the command prints each address and the Azure CLI cloud registration, then waits. Press Ctrl+C, or send SIGINT or SIGTERM, to stop every listener; the command then exits with status `0`.

## Default ports

The following table lists the listeners. Each one uses a fixed port by default, so a cloud registered with the Azure CLI keeps working each time Azure Double starts. Set a port to `0` to let the operating system choose a free one.

| Listener | Serves | Default port | Option |
|---|---|---|---|
| Portal | The [portal](portal.md) pages and `/api/status` | 7400 | `--portal-port <port>` |
| Resource Manager | Azure Resource Manager, the control plane that creates and manages resources | 7401 | `--resource-manager-port <port>` |
| Sign-in authority | The Microsoft Entra sign-in authority, which signs users and applications in and issues their tokens | 7402 | `--authority-port <port>` |
| Microsoft Graph | Microsoft Graph, the API for directory objects such as users, groups, and applications | 7403 | `--graph-port <port>` |
| Key Vault | The Azure Key Vault service listener. The printed address identifies the listener, not an individual vault. | 7404 | `--key-vault-port <port>` |

Each listener serves the routes of the [providers](providers.md) built into the executable for its service. A path that no route matches gets `501` on every listener but the portal, which serves its own pages for it, as the [provider guide](providers.md#matching-order) describes.

## Read startup output

In this run, `timeout` sends SIGINT after two seconds, as Ctrl+C does:

```console
$ timeout --preserve-status -s INT 2 ./target/debug/azure-double start
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   http://localhost:7401/
  Sign-in authority  http://localhost:7402/
  Microsoft Graph    http://localhost:7403/
  Key Vault          http://localhost:7404/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name AzureDouble --endpoint-resource-manager http://localhost:7401/ --endpoint-active-directory http://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id http://localhost:7403/ --skip-endpoint-discovery
  az cloud set --name AzureDouble

Press Ctrl+C to stop.
$ echo "exit $?"
exit 0
```

For scripts, `--output json` writes one JSON object when every listener is ready, instead of the banner:

```console
$ ./target/debug/azure-double start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --output json
{"endpoints":{"authority":"http://localhost:53630/","graph":"http://localhost:53631/","keyVault":"http://localhost:53632/","portal":"http://127.0.0.1:53628/","resourceManager":"http://localhost:53629/"},"ready":true}
```

## Fix startup errors

The command binds every listener before it prints anything. If one can't bind, it closes the listeners it already bound, writes the reason and the option that moves that listener to standard error, and exits with status `1`. In this run, another `azure-double start` already uses the default ports:

```console
$ ./target/debug/azure-double start --portal-port 0 --authority-port 0 --graph-port 0
Port 7401 is already in use, so the Resource Manager listener can't start. Stop the program that uses it, or choose another port with --resource-manager-port.
$ echo "exit $?"
exit 1
```

An unknown option, a missing value, an invalid port, two listeners given the same port other than `0`, or an output format other than `json` exits with status `2`, as other [usage errors](cli.md#usage-errors) do. Run `azure-double start --help` to list the options. The defaults count, so `--graph-port 7400` clashes with the portal:

```text
--portal-port and --graph-port both choose port "7400". Run 'azure-double start --help' for usage.
```

## Serve a listener over HTTPS

Some released clients ask for sign-in metadata, keys, and tokens only over HTTPS. The Microsoft Graph .NET client takes a base address from the application ([`GraphServiceClient` constructors at 5.99.0](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/5.99.0/src/Microsoft.Graph/GraphServiceClient.cs#L30-L93)), but when the application passes none, it calls `https://graph.microsoft.com/v1.0` ([`BaseGraphServiceClient.cs`](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/5.99.0/src/Microsoft.Graph/Generated/BaseGraphServiceClient.cs#L477-L480)). Such an application reaches Azure Double only through a listener serving `graph.microsoft.com` with a certificate for that name. See [Clients that refuse HTTP](design/values.md#clients-that-refuse-http).

Give a service one of the following options in place of its port option. The [management commands](cli.md#manage-a-running-azure-double) reach the portal only over plain HTTP, so the portal has no origin option.

| Listener | Option |
|---|---|
| Resource Manager | `--resource-manager-origin <origin>` |
| Sign-in authority | `--authority-origin <origin>` |
| Microsoft Graph | `--graph-origin <origin>` |
| Key Vault | `--key-vault-origin <origin>` |

An origin is `https://<host>` or `https://<host>:<port>`. The port defaults to 443. A port of `0` lets the operating system choose a free port; the banner and `--output json` report the chosen port and HTTPS origin. The socket still binds to `127.0.0.1`; use a hosts entry or `curl --resolve` to send another name there. Binding port 443 may require privileges.

During the TLS handshake, the listener presents the operator's certificate for the requested host, when supplied. Repeat `--host-certificate <name>=<certificate>,<key>` to supply PEM certificates and keys for multiple names. Every HTTPS listener presents every supplied certificate and continues to serve only its own service's routes. See the [host certificate checks](design/certificates.md#host-certificates).

Otherwise, the listener presents a fresh leaf from the installation root for `localhost`, one label below `vault.localhost`, `127.0.0.1`, or `::1`. HTTPS startup creates the root if needed; HTTP-only startup does not. Trust the root for the client process with [`certificate env` or `certificate export`](cli.md#manage-the-installation-root). Azure Double never issues a certificate for other names, including Microsoft names; use a certificate issued by a root that the client trusts for those names.

The following curl requests validate certificates against the issuing roots without changing the system's trust store. Run them in the same network namespace as Azure Double. On an executable without providers, a successful handshake still gets an HTTP `501` for an unrouted path.

```console
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert root.pem --resolve contoso.vault.localhost:18444:127.0.0.1 https://contoso.vault.localhost:18444/
501
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert run-root.pem --resolve graph.microsoft.com:443:127.0.0.1 https://graph.microsoft.com/v1.0/me
501
```

An invalid origin, a port and origin for the same listener, an unsupported host without its own certificate, or a host certificate without an HTTPS listener is a usage error (exit `2`). Origins take DNS names or IPv4 addresses, not IPv6 literals. If the root or a certificate cannot be loaded, startup fails before binding any listener (exit `1`).

## Register with the Azure CLI

`az cloud register` records the endpoints of a cloud in the Azure CLI's configuration, and `az cloud set` selects the cloud that later commands use. `az cloud set --name AzureCloud` switches back to public Azure. The command that `azure-double start` prints gives a value only for each endpoint that the Azure CLI uses with a service Azure Double emulates. The following table lists those options and what the Azure CLI uses each one for, as [Azure CLI 2.94.1](https://github.com/Azure/azure-cli/tree/4e50574c20036bc712cf918e63d211c2a35eb32a) defines them in [`cloud/__init__.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/__init__.py#L46-L61) and [`core/cloud.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py).

| Option | Value | What the Azure CLI uses it for |
|---|---|---|
| `--endpoint-resource-manager` | The Resource Manager listener | Every request to Azure Resource Manager |
| `--endpoint-active-directory` | The sign-in authority listener, without a trailing slash, as the Azure CLI writes the public cloud's authority | `az login` and every token request |
| `--endpoint-active-directory-resource-id` | `https://management.core.windows.net/`, the public cloud's value, which Resource Manager accepts as a token audience | The audience of the tokens that the Azure CLI [requests](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L141) for Resource Manager |
| `--endpoint-microsoft-graph-resource-id` | The Microsoft Graph listener | Both the address and the token audience of the requests that [`az ad` and `az role`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L36-L44) send to Microsoft Graph |

`az cloud register` [requires](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/custom.py#L96-L105) only the first three options. When a cloud leaves its `management` endpoint unset, the Azure CLI [fills it in](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L685-L688) from the Resource Manager endpoint. `--skip-endpoint-discovery` keeps the Azure CLI from asking Resource Manager for the other endpoints. The command leaves other endpoints and suffixes unset. Most commands that read an unset endpoint or suffix stop there with the Azure CLI's own [error](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L140-L147) that it "is not set but is used". Two kinds of command reach an address anyway, and neither reaches a service that Azure Double emulates:

- A Managed HSM data-plane command, such as `az keyvault key list --hsm-name contoso`, builds an address from `--hsm-name` and the Managed HSM suffix (through [`hsm_url_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L85-L86) or [`data_plane_hsm_name_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L93-L97)), and [leaves the suffix out](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_validators.py#L540-L548) when the cloud doesn't set one. With this cloud selected, it reaches `https://contoso`, wherever the system's resolver sends that name. The [commands that create, show, and delete](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L151-L153) a Managed HSM take `--hsm-name` as a [plain name](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L88-L91) and send it to Resource Manager. `az cloud register` has no option for the Managed HSM suffix, but `az cloud update` can add it to the registered cloud from a configuration file. A suffix under `.invalid`, which [RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.4) reserves so that it never resolves, makes the data-plane commands fail without leaving the machine:

  ```text
  az cloud update --name AzureDouble --skip-endpoint-discovery --cloud-config "@mhsm.json"
  ```

  Here `mhsm.json` contains `{"suffixes": {"mhsmDns": ".managedhsm.invalid"}}`.
- When the cloud names no extension mirror, the Azure CLI reads extension information from its public defaults, as it does with public Azure. A command that installs or updates an extension, such as `az extension add` or the first run of `az interactive`, reads the [extension index](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/extension/_index.py#L11-L36). A command that the Azure CLI doesn't recognize, such as a misspelled one, reads the [extension command list](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/extension/dynamic_install.py#L17-L33) to find an extension that provides it, downloading the list again when its cached copy is missing or more than ten days old.

The printed registration leaves out `--suffix-keyvault-dns`. A Key Vault HTTPS listener can serve names like `contoso.vault.localhost` when clients use the configured listener port and trust the installation root; the registration by itself does not configure Key Vault data-plane commands. See [Clients that refuse HTTP](design/values.md#clients-that-refuse-http).

`az login` needs HTTPS as well. The Azure CLI [passes](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/auth/identity.py#L80-L110) the `--endpoint-active-directory` value, followed by a tenant, to MSAL for Python as its authority. MSAL for Python 1.39.0, the version that Azure CLI 2.94.1 installs, [raises an error](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/authority.py#L260-L281) for an authority whose scheme isn't `https`, so `az login` doesn't sign in against the plain-HTTP sign-in authority listener. [Clients that refuse HTTP](design/values.md#clients-that-refuse-http) describes how released clients reach Azure Double over TLS.

A managed identity isn't part of a cloud's configuration, so the printed command doesn't register one. `az login --identity` gets its token through the managed identity client of MSAL for Python. In [version 1.39.0](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L427-L472), that client first looks for the settings of Service Fabric (`IDENTITY_ENDPOINT`, `IDENTITY_HEADER`, and `IDENTITY_SERVER_THUMBPRINT`), App Service (`IDENTITY_ENDPOINT` and `IDENTITY_HEADER`), Azure Machine Learning (`MSI_ENDPOINT` and `MSI_SECRET`), and [Azure Arc](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L385-L395) (`IDENTITY_ENDPOINT` and `IMDS_ENDPOINT`, or an installed Arc agent), and asks the endpoint the first one it finds names. Only when none is present does it [ask the Azure Instance Metadata Service](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L482-L493) at `http://169.254.169.254`, or the origin that the `AZURE_POD_IDENTITY_AUTHORITY_HOST` environment variable names.
