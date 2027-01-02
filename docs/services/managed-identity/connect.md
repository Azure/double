# Connect a client

[Managed Identities for Azure Resources](README.md) / Connect a client

Start the managed identity listener and point a released managed identity credential at it.

## Shared setup

The listener is off by default. Start Azure Double with the listener's plain HTTP origin and a fictional App Service secret of your choice:

```sh
azure-double start --managed-identity-origin http://127.0.0.1:7498 --managed-identity-header synthetic-secret
```

[Run the managed identity listener](../../start-azure-double.md#run-the-managed-identity-listener) describes both options. The [Settings](operations.md#settings) table gives their defaults and accepted values.

- For App Service, the readiness JSON of `--output json` gives `managedIdentity.appService.IDENTITY_ENDPOINT` and `managedIdentity.appService.IDENTITY_HEADER`, and the startup banner prints the same values.
- For IMDS on loopback, set `AZURE_POD_IDENTITY_AUTHORITY_HOST` to the listener's origin, as [Use a loopback IMDS endpoint](../../start-azure-double.md#use-a-loopback-imds-endpoint) shows.
- For a client that uses the fixed IMDS address, [serve that address](../../start-azure-double.md#serve-the-imds-address) instead.
- Leave `IDENTITY_SERVER_THUMBPRINT`, `MSI_ENDPOINT`, `MSI_SECRET`, and `IMDS_ENDPOINT` unset, so the client selects App Service or IMDS.

The installed `azure-double` executable answers a valid token request with `501`, so these settings reach the listener but get no token. The [client endpoint probes](../../client-endpoints.md) got tokens from a stand-in with the same settings. The [client table](../../start-azure-double.md#use-app-service-managed-identity) links the client source that reads each variable.

## Connect a released client

The samples are the tests of the [acceptance suite](../../../tests/acceptance/managed-identity/README.md). They need a product that issues tokens and serves `PUT /api/management/managed-identity/configuration`, so against the installed executable each test's setup gets `404` before a client requests a token. [Tested clients](clients.md) gives their runs against Azure.

### .NET

**Sample:** [`test_app_service_wrong_header`](../../../tests/acceptance/managed-identity/dotnet/Program.cs#L169), run with [`cargo xtask acceptance-suite managed-identity`](../../xtask.md#cargo-xtask-acceptance-suite).

**Configure the client**

- Use [`ManagedIdentityCredential`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.managedidentitycredential) from Azure.Identity 1.21.0, which calls the Microsoft Authentication Library (MSAL) for .NET 4.93.0.
- For App Service, set `IDENTITY_ENDPOINT` to `http://127.0.0.1:7498/MSI/token` and `IDENTITY_HEADER` to `synthetic-secret`.
- For IMDS, set only `AZURE_POD_IDENTITY_AUTHORITY_HOST` to `http://127.0.0.1:7498`.

**What the sample does**

1. It prepares the host with a system-assigned identity.
2. It runs the credential with a wrong `IDENTITY_HEADER` and checks that it gets no token and fails with `AuthenticationFailedException` or `CredentialUnavailableException`.
3. It reads the [request log](../../management.md#request-log) and checks that the `/MSI/token` request got `403`, answered by `identity-header`.
4. It runs the credential again with the right secret and validates the token it gets.

### Python

**Sample:** [`test_python_app_service_wrong_header`](../../../tests/acceptance/managed-identity/python/run.py#L323), run with [`cargo xtask acceptance-suite managed-identity`](../../xtask.md#cargo-xtask-acceptance-suite).

**Configure the client**

- Use [`ManagedIdentityCredential`](https://learn.microsoft.com/en-us/python/api/azure-identity/azure.identity.managedidentitycredential) from azure-identity 1.27.1, which calls MSAL Python 1.40.0, with the same variables as .NET.
- With MSAL Python 1.40.0 alone, set the same variables and use [`ManagedIdentityClient`](https://learn.microsoft.com/en-us/python/api/msal/msal.managed_identity.managedidentityclient).

**What the sample does**

1. It prepares the host with a system-assigned identity.
2. It runs the credential with a wrong `IDENTITY_HEADER` and checks that it gets no token. MSAL Python reads the empty `403` body as JSON, so the credential raises `JSONDecodeError`.
3. It checks that the request log shows `403`, answered by `identity-header`.
4. It runs the credential again with the right secret and validates the token it gets.
