# Connect a client

[Microsoft Entra ID authority](README.md) / Connect a client

Start the local authority, import a tenant, and point a released client at it with certificate, issuer, and authority validation left on.

## Start the authority

1. Start Azure Double with an HTTPS authority, such as `azure-double start --authority-origin https://localhost:18443 --output json`. If you limit the services with `--service`, include `authority`.
2. Read `endpoints.authority` and `endpoints.portal` from the [startup output](../../start-azure-double.md#read-startup-output). Every address in the authority's metadata starts with that origin, with its port.
3. Export the installation root with `azure-double certificate export`, and make the client process accept it, as [Manage the installation root](../../cli.md#manage-the-installation-root) describes. Keep certificate, token signature, issuer, audience, lifetime, state, and nonce validation on.
4. [Seed test data](seed.md): import a tenant with the application, its callback, and its consent, or pass the tenant document to `start`.

Set the client's instance or authority to the local HTTPS origin and the tenant ID. Setting only `Authority` may not override `Instance` and `TenantId` in a client that reads all three. This isn't a recipe for a client that requires a public discovery endpoint.

## Connect a released client

The steps above apply to every client. Each client below starts with a working sample and the command that runs it, then explains the configuration and what the sample does.

### .NET

**Sample:** [`Picking_an_account_signs_in_Adele`](../../../samples/contoso-dotnet/tests/ContosoExpenses.Tests/ContosoExpensesTests.cs#L84) signs a user in to an ASP.NET Core application with [Microsoft.Identity.Web](https://learn.microsoft.com/en-us/entra/msal/dotnet/microsoft-identity-web/) 4.18.0. Run it with `dotnet test tests/ContosoExpenses.Tests` in the sample's folder, as [Run the tests](../../samples/contoso-dotnet.md#run-the-tests) describes.

**Configure the client.** Set `AzureAd:Authority` to the tenant's v2.0 issuer, such as `https://localhost:7402/<tenant-id>/v2.0`, as the sample's [appsettings.json](../../../samples/contoso-dotnet/app/appsettings.json) does. Add the application's `ClientId`, a client secret, and `CallbackPath` `/signin-oidc`. The application reads the metadata and signing keys from the authority.

Give the application's HTTP clients, including its OpenID Connect backchannel, a handler that accepts the installation root. Microsoft.Identity.Web's issuer validator builds an HTTP client that the handler can't reach, so the sample sets the one issuer that the tenant's tokens carry.

For application tokens with a certificate, [Sign in with a certificate](certificate-credentials.md) gives the `ClientCertificateCredential` settings.

**What the sample does:**

1. Starts Azure Double with its authority at `https://localhost:7402` and waits until it's ready.
2. Imports the sample's tenant with a new test password and client secret, and registers the callback of the application it hosts.
3. Sends the application to sign-in, which redirects to the authority's authorize page. The page holds two forms: pick an account, or type a test password.
4. Posts the account picker form with Adele's user name. The authority answers with a form that posts the code to the application's `/signin-oidc` callback.
5. Posts that form to the application, which redeems the code.
6. Reads `/account`, which shows the name `Adele Vance`, her user name, and the tenant ID.

[Tested clients](clients.md#languages) lists the other .NET tests and the versions they cover.

### Python

**Sample:** [`instance_discovery`](../../../tests/acceptance/entra/instance_discovery.py#L146) gets an application token with [MSAL for Python](https://learn.microsoft.com/en-us/entra/msal/python/) 1.40.0 and authority validation on. Run it with [`cargo xtask acceptance-suite entra`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman.

**Configure the client.** MSAL for Python 1.40.0 validates an authority whose host isn't on its [list of well-known hosts](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L21-L35) with an instance discovery request ([`Authority._initialize_entra_authority`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L150-L195)). By default that request goes to `https://login.microsoftonline.com/common/discovery/instance`, never to Azure Double, so validation can't complete on the machine.

MSAL sends the request to the address in `instance_discovery` when that option is a string. Set it to the authority's own discovery address, and MSAL asks Azure Double instead and keeps validation on. Pass the exported root as `verify`:

```python
app = msal.ConfidentialClientApplication(
    "<client-id>", client_credential="<client-secret>",
    authority="https://localhost:7402/<tenant-id>",
    instance_discovery="https://localhost:7402/common/discovery/instance",
    verify="azure-double-root.pem",
)
```

This option is set in code, but it keeps a security check on rather than turning one off. MSAL documents `instance_discovery` only as a boolean, so the string form is a reviewed exception, as [Differences from Azure](differences.md#client-validation) describes.

MSAL builds the request's `authorization_endpoint` from the host name alone ([lines 171-177](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L171-L177)), so the address it sends, such as `https://localhost/{tenant}/oauth2/v2.0/authorize`, has no port. Azure Double answers for its own host with or without the port.

**What the sample does:**

1. Imports a tenant with an application that has a client secret, and the service principal of Azure Resource Manager.
2. Creates a `ConfidentialClientApplication` with `instance_discovery` set to `<origin>/common/discovery/instance`, and calls `acquire_token_for_client` for `https://management.core.windows.net//.default`. The authority answers the discovery request, the metadata, and the token request with `200`, and the client connects only to `localhost`.
3. Creates a client for an authority on another host with the same discovery address. The authority answers `invalid_instance`, and MSAL raises it.
4. Creates a client with the default instance discovery. MSAL tries only `login.microsoftonline.com` and raises a connection error, and the authority gets no request.
5. Requests a token with a wrong client secret. The authority answers `401`, and MSAL then looks up aliases at `login.microsoftonline.com` and raises a connection error.

[`own_cloud_sign_in`](../../../tests/acceptance/entra/own_cloud_sign_in.py#L144) shows a user sign-in and refresh with the same settings. [Tested clients](clients.md#languages) lists the other Python tests.

### Azure CLI

**Sample:** [`registered_clients_sign_in_through_the_cloud_and_unregister_restores_them`](../../../crates/azure-double/tests/cloud_register.rs#L443) signs Azure CLI 2.94.1 in at the local authority and reads a subscription. It builds with the `engine` feature and runs outside `cargo xtask ci`: `cargo test --locked -p azure-double --features engine --test cloud_register -- --test-threads=1`.

**Configure the client.** The Azure CLI has no setting for a discovery address. It reaches the local authority only with instance discovery off, set in the test environment with `AZURE_CORE_INSTANCE_DISCOVERY=false` or `az config set core.instance_discovery=false`.

**Turning instance discovery off also turns off authority validation**: the Azure CLI then uses the authority it's given without checking it. The Azure CLI reads the setting as a boolean and passes it to MSAL for Python ([`_profile.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L983-L991)).

The setting stays in the test environment, outside the application's code, so [Work with the clients customers ship](../../design/principles.md#p4-work-with-the-clients-customers-ship) accepts it; [#389](https://github.com/Azure/double/issues/389) reviews that decision. Azure CLI 2.94.1 uses MSAL for Python 1.39.0, which builds the discovery address without a port, as MSAL for Python 1.40.0 does.

**What the sample does:**

1. Starts Azure Double and registers its cloud in the Azure CLI with `azure-double cloud register`.
2. Sets `REQUESTS_CA_BUNDLE` to the installation root and `AZURE_CORE_INSTANCE_DISCOVERY=false` in the Azure CLI's environment.
3. Signs in with `az login --service-principal` and the application's ID, secret, and tenant.
4. Reads the subscription from the registered Resource Manager with a token for the registered audience.

## Clients that can't validate the authority

Azure Identity for Python 1.27.1, for JavaScript 4.14.1, and for .NET 1.21.0, MSAL.NET 4.93.0, and MSAL for Python with its documented options ask `login.microsoftonline.com` about the authority. Each one's only switch around that lookup is set in code and turns off authority validation too.

Azure Double never asks for code that turns off a security check, so each client is a gap:

| Client | Switch in code |
|---|---|
| Azure Identity for Python 1.27.1 | `disable_instance_discovery=True` on the credential ([`client_secret.py`](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_credentials/client_secret.py#L22-L28)) |
| Azure Identity for JavaScript 4.14.1 | A [credential option](https://learn.microsoft.com/en-us/javascript/api/@azure/identity/clientsecretcredentialoptions) |
| Azure Identity for .NET | [`DisableInstanceDiscovery`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.clientsecretcredentialoptions.disableinstancediscovery?view=azure-dotnet) set to `true` |
| MSAL.NET 4.93.0 | `.WithInstanceDiscovery(false)` on the builder ([`AbstractApplicationBuilder.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/AppConfig/AbstractApplicationBuilder.cs#L384-L399)) |
| MSAL for Python 1.40.0 | `instance_discovery=False` ([description of `instance_discovery`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/application.py#L769-L795)) |

[Differences from Azure](differences.md#client-validation) quotes each switch's description and gives what each client does offline.
