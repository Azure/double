# Managed Identities for Azure Resources

A [managed identity](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview) lets code on an Azure resource get tokens without a secret of its own. Azure Double has a listener for the Azure Instance Metadata Service (IMDS) and App Service token endpoints, but it issues no tokens.

The listener's host is `managedIdentity`, the name that [fault rules](../../management.md#fault-rules) and the [request log](../../management.md#request-log) use. A [provider](../../providers.md) issues tokens through routes on `Host::ManagedIdentity`.

## What it emulates

The listener checks the headers of requests to `/metadata/identity/oauth2/token` and `/MSI/token`. A token request that passes returns `501 Not Implemented` with a JSON error body, because the installed `azure-double` executable includes no provider for either path.

### Check IMDS requests

Before a provider sees an IMDS token request, the listener checks its `Metadata` header. A request without `Metadata: true`, in lowercase, gets the `400` that IMDS documents for it, `bad_request_102` ([HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)), and the request log records it as answered by `metadata-header`:

```json
{"error":"bad_request_102","error_description":"Required metadata header not specified"}
```

### Check App Service requests

The listener checks every request to `/MSI/token` before any provider sees it. A request whose `X-IDENTITY-HEADER` isn't the listener's secret gets `403` with an empty body, which the request log records as answered by `identity-header`. The [REST endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) gives no error response. In a test in West US 3, App Service on Linux answered `403` with an empty body.

## Full Managed identities for Azure resources Operation Reference

<!-- operations:start -->
Azure Double implements 0 of 14 operations of Managed identities, from [azure-rest-api-specs at d3bcbfa](https://github.com/Azure/azure-rest-api-specs/tree/d3bcbfaa6d922b52f8e7a49268b234e3930c628b): 0 of 2 operations of `imds.json` at 2018-02-01 on the data plane and 0 of 12 operations of `ManagedIdentity.json` at 2024-11-30 through the Resource Manager. `imds.json` at the newer stable version 2023-07-01 isn't pinned. Only the operations of `imds.json` under `/identity` are counted. More APIs have no pinned specification and aren't counted: App Service token endpoint, Azure Machine Learning token endpoint, Service Fabric token endpoint, Cloud Shell token endpoint, Azure Arc token endpoint.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

0 of 2 implemented.

|  | Operation |
|---|---|
| ❌ | [Identity_GetToken](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/imds/data-plane/InstanceMetadataService/stable/2018-02-01/imds.json#L119)<br>`GET /identity/oauth2/token` |
| ❌ | [Identity_GetInfo](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/imds/data-plane/InstanceMetadataService/stable/2018-02-01/imds.json#L237)<br>`GET /identity/info` |

### In a Resource Group

0 of 9 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity
```

|  | Operation |
|---|---|
| ❌ | [UserAssignedIdentities_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L174)<br>`GET .../userAssignedIdentities` |
| ❌ | [UserAssignedIdentities_Get](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L216)<br>`GET .../userAssignedIdentities/{resourceName}` |
| ❌ | [UserAssignedIdentities_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L260)<br>`PUT .../userAssignedIdentities/{resourceName}` |
| ❌ | [UserAssignedIdentities_Update](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L319)<br>`PATCH .../userAssignedIdentities/{resourceName}` |
| ❌ | [UserAssignedIdentities_Delete](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L372)<br>`DELETE .../userAssignedIdentities/{resourceName}` |
| ❌ | [FederatedIdentityCredentials_List](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L418)<br>`GET .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials` |
| ❌ | [FederatedIdentityCredentials_Get](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L483)<br>`GET .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |
| ❌ | [FederatedIdentityCredentials_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L535)<br>`PUT .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |
| ❌ | [FederatedIdentityCredentials_Delete](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L602)<br>`DELETE .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |

### Other Resource Manager Operations

0 of 3 implemented.

|  | Operation |
|---|---|
| ❌ | [SystemAssignedIdentities_GetByScope](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L58)<br>`GET /{scope}/providers/Microsoft.ManagedIdentity/identities/default` |
| ❌ | [Operations_List](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L99)<br>`GET /providers/Microsoft.ManagedIdentity/operations` |
| ❌ | [UserAssignedIdentities_ListBySubscription](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L135)<br>`GET /subscriptions/{subscriptionId}/providers/Microsoft.ManagedIdentity`<br>`/userAssignedIdentities` |
<!-- operations:end -->

## Point a client at the emulator

The listener is off by default. Start Azure Double with `azure-double start --managed-identity-origin http://127.0.0.1:7498 --managed-identity-header synthetic-secret`, where the secret is a fictional value of your choice. [Run the managed identity listener](../../start-azure-double.md#run-the-managed-identity-listener) describes both options and the variables to leave unset. The installed executable answers a valid token request with `501`, so these settings reach the listener but get no token:

- Azure.Identity 1.21.0 for .NET, through MSAL.NET 4.93.0: for App Service, set `IDENTITY_ENDPOINT` to `http://127.0.0.1:7498/MSI/token` and `IDENTITY_HEADER` to `synthetic-secret`, then create a [`ManagedIdentityCredential`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.managedidentitycredential). For IMDS, set only `AZURE_POD_IDENTITY_AUTHORITY_HOST` to `http://127.0.0.1:7498`.
- azure-identity 1.27.1 for Python, through MSAL Python 1.40.0: set the same variables, then create a [`ManagedIdentityCredential`](https://learn.microsoft.com/en-us/python/api/azure-identity/azure.identity.managedidentitycredential).
- MSAL Python 1.40.0: set the same variables, then create a [`ManagedIdentityClient`](https://learn.microsoft.com/en-us/python/api/msal/msal.managed_identity.managedidentityclient).

The [client endpoint probes](../../client-endpoints.md) got tokens from a stand-in with these settings. The [client table](../../start-azure-double.md#use-app-service-managed-identity) links the client source that reads each variable. To test a client that uses the fixed IMDS address, [serve that address](../../start-azure-double.md#serve-the-imds-address).

## Coverage

The [full operation reference](#full-managed-identities-for-azure-resources-operation-reference) shows no implemented operation, because the listener only checks headers.

The [listener tests](../../../crates/azure-double/tests/managed_identity.rs) check the `400`, `403` and `501` answers of the `azure-double` executable with direct HTTP requests, including an App Service request without `X-IDENTITY-HEADER`. In App Service, Azure.Identity 1.21.0 with MSAL.NET 4.93.0 and azure-identity 1.27.1 with MSAL Python 1.40.0 got the `403` answer to a wrong header.

The [example provider's start tests](../../../crates/azure-double-provider-example/tests/start.rs) verify synthetic token responses for IMDS (`api-version=2018-02-01`) and App Service (`api-version=2019-08-01`) by sending HTTP requests to `azure-double-example` on loopback. Run them from the repository root with `cargo test --locked -p azure-double-provider-example --test start`. The managed identity tests in that suite launch the example executable with these arguments:

```sh
azure-double-example start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --managed-identity-origin http://127.0.0.1:0 --managed-identity-header synthetic-secret --output json
```

These are example-only HTTP tests. The separate [client endpoint probes](../../client-endpoints.md#run-the-probes) use a stand-in, not either executable, and their IMDS cases use an endpoint override rather than the fixed IMDS address.

The [acceptance suite](../../../tests/acceptance/managed-identity/README.md) describes token scenarios for the same client versions. It needs a product that issues tokens, so it can't pass against this executable.

## Seed and inspect data

The service has no identities or tokens to seed. A test can choose the listener's next error with a [fault rule](../../management.md#fault-rules) and read its requests from the [request log](../../management.md#request-log). Start a fresh instance with the command in [Point a client at the emulator](#point-a-client-at-the-emulator), then run these commands in one Bash session:

```text
export MI=http://127.0.0.1:7498
```

Make the next IMDS token request fail with `410`, which IMDS returns while it [goes through updates](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#retry-guidance). The body is made up. The command sends `PUT /api/management/faults/imds-updating`.

```console
$ azure-double fault set --name imds-updating --host managedIdentity --method GET --path /metadata/identity/oauth2/token --status 410 --body '{"error":"gone"}' --count 1 --output json | python3 -c 'import json,sys; f=json.load(sys.stdin); print(f["name"],f["status"],f["remaining"])'
imds-updating 410 1
```

Request a token as a client does. The rule answers once.

```console
$ curl -sS -X GET "$MI/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https://vault.azure.net" -H 'Metadata: true' -w '\nHTTP %{http_code}\n'
{"error":"gone"}
HTTP 410
```

Send the request again. It passes the header check and reaches no provider.

```console
$ curl -sS -X GET "$MI/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https://vault.azure.net" -H 'Metadata: true' -w '\nHTTP %{http_code}\n'
{"error":{"code":"NotImplemented","message":"Azure Double doesn't emulate GET /metadata/identity/oauth2/token."}}
HTTP 501
```

Send an App Service request with the wrong secret. The `403` has no body.

```console
$ curl -sS -X GET "$MI/MSI/token?api-version=2019-08-01&resource=https://vault.azure.net" -H 'X-IDENTITY-HEADER: wrong' -w 'HTTP %{http_code}\n'
HTTP 403
```

Read the requests back, with what answered each one.

```console
$ azure-double request list --host managedIdentity --output json | python3 -c 'import json,sys; [print(r["path"],r["status"],r["answeredBy"]) for r in json.load(sys.stdin)]'
/metadata/identity/oauth2/token 410 fault:imds-updating
/metadata/identity/oauth2/token 501 unrouted
/MSI/token 403 identity-header
```

In the portal, open [Management](../../portal.md#management). Find `azure-double request list`, enter `managedIdentity` in **host** and choose **Run** to see the same requests.

## Differences from Azure

- Azure Double issues no managed identity tokens, at `/metadata/identity/oauth2/token` or `/MSI/token`.
- The listener serves IMDS at `169.254.169.254` only when a local interface [already has that address](../../start-azure-double.md#serve-the-imds-address). Otherwise a client must read `AZURE_POD_IDENTITY_AUTHORITY_HOST`, which Microsoft Learn doesn't document.
- Azure Machine Learning, Service Fabric, Cloud Shell and Azure Arc managed identity endpoints aren't emulated.
