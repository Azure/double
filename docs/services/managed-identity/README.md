# Managed Identities for Azure Resources

A [managed identity](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview) lets code on an Azure resource get tokens without a secret of its own. Azure Double has a listener for the Azure Instance Metadata Service (IMDS) and App Service token endpoints, but it issues no tokens. The listener checks the headers of requests to those two paths, and a token request that passes returns `501 Not Implemented` with a JSON error body, because the installed `azure-double` executable includes no provider for either path.

[Run the managed identity listener](../../start-azure-double.md#run-the-managed-identity-listener) shows how to start the listener and point a client at it.

The listener's host is `managedIdentity`, the name that [fault rules](../../management.md#fault-rules) and the [request log](../../management.md#request-log) use. A [provider](../../providers.md) issues tokens through routes on `Host::ManagedIdentity`.

## Check IMDS requests

Before a provider sees an IMDS token request, the listener checks its `Metadata` header. A request without `Metadata: true`, in lowercase, gets the `400` that IMDS documents for it, `bad_request_102` ([HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)), and the request log records it as answered by `metadata-header`:

```json
{"error":"bad_request_102","error_description":"Required metadata header not specified"}
```

## Check App Service requests

The listener checks every request to `/MSI/token` before any provider sees it. A request whose `X-IDENTITY-HEADER` isn't the listener's secret gets `401`, which the request log records as answered by `identity-header`. App Service documents no error body, so the body is the managed identity token error that Microsoft documents for a malformed request, `invalid_request` ([HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)), in the OAuth 2.0 error fields ([RFC 6749, section 5.2](https://www.rfc-editor.org/rfc/rfc6749#section-5.2)):

```json
{"error":"invalid_request","error_description":"The X-IDENTITY-HEADER header doesn't match IDENTITY_HEADER."}
```

## Differences from Azure

- Azure Double issues no managed identity tokens, at `/metadata/identity/oauth2/token` or `/MSI/token`.
- The answer to an App Service request with a missing or wrong `X-IDENTITY-HEADER` is Azure Double's own choice, because App Service documents no error response. MSAL.NET 4.93.0 reads `error` and `error_description` from such a body, in [`ManagedIdentityErrorResponse.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ManagedIdentityErrorResponse.cs).
- The listener serves IMDS at `169.254.169.254` only when a local interface [already has that address](../../start-azure-double.md#serve-the-imds-address). Otherwise a client must read `AZURE_POD_IDENTITY_AUTHORITY_HOST`, which Microsoft Learn doesn't document.
- Service Fabric, Cloud Shell and Azure Arc managed identity endpoints aren't emulated.

## Evidence

The [listener tests](../../../crates/azure-double/tests/managed_identity.rs) check the `400`, `401` and `501` answers of the `azure-double` executable.

The [example provider's start tests](../../../crates/azure-double-provider-example/tests/start.rs) verify synthetic token responses for IMDS (`api-version=2018-02-01`) and App Service (`api-version=2019-08-01`) by sending HTTP requests to `azure-double-example` on loopback. Run them from the repository root with `cargo test --locked -p azure-double-provider-example --test start`. The managed identity tests in that suite launch the example executable with these arguments:

```sh
azure-double-example start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --managed-identity-origin http://127.0.0.1:0 --managed-identity-header synthetic-secret --output json
```

These are example-only HTTP tests. The separate [client endpoint probes](../../client-endpoints.md#run-the-probes) use a stand-in, not either executable, and their IMDS cases use an endpoint override rather than the fixed IMDS address.
