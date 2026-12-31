# Managed Identities for Azure Resources

Use local [managed identities for Azure resources](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview-for-developers) token endpoints to test applications without an Azure host. Azure Double supplies host assignment data and signed access tokens for the client cases below. Use it for development and testing only, never in production.

## What it emulates

The managed identity listener serves the [Azure Instance Metadata Service (IMDS)](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token) token path at `api-version=2018-02-01` and the [Azure App Service and Azure Functions identity endpoint](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) at `api-version=2019-08-01`. The accepted cases acquire a system-assigned token on either path, or select a user-assigned identity by client ID on IMDS. The listener also takes the other selectors each endpoint documents: `object_id` and `msi_res_id` on IMDS, and `client_id`, `principal_id` (or its alias `object_id`) and `mi_res_id` on App Service. Rust integration tests check those forms over HTTP; no accepted released-client case covers them. Both paths use the configured tenant's local authority.

The host configuration routes are Azure Double management operations, not Azure APIs, and take no API version. OpenID Connect discovery and signing keys come from Microsoft Entra ID's local authority. Azure Key Vault supplies the secret operations, at API version `2026-04-01` in the accepted case.

| Operation | Request | Reference |
|---|---|---|
| IMDS identity token | `GET /metadata/identity/oauth2/token` | [Get a token using HTTP](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http) |
| App Service and Functions identity token | `GET /MSI/token` | [REST endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) |
| Replace managed identity host configuration | `PUT /api/management/managed-identity/configuration` | [Configure](../../management-reference.md#azure-double-managed-identity-configure); Azure behavior represented: [managed identity developer overview](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview-for-developers) |
| Read managed identity host configuration | `GET /api/management/managed-identity/configuration` | [Show](../../management-reference.md#azure-double-managed-identity-show); Azure behavior represented: [managed identity developer overview](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview-for-developers) |
| OpenID provider configuration | `GET /{tenant}/.well-known/openid-configuration` | [Access token validation](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens) |
| OpenID signing keys | `GET /{tenant}/discovery/keys` | [Access token validation](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens) |
| SetSecret | `PUT /secrets/{secret-name}` | [Set Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/set-secret/set-secret) |
| GetSecret | `GET /secrets/{secret-name}/{secret-version}` | [Get Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/get-secret/get-secret) |

The listener's host is `managedIdentity`, the name that [fault rules](../../management.md#fault-rules) and the [request log](../../management.md#request-log) use.

## Full Managed identities for Azure resources Operation Reference

<!-- operations:start -->
Azure Double implements 1 of 14 operations of Managed identities, from [azure-rest-api-specs at d3bcbfa](https://github.com/Azure/azure-rest-api-specs/tree/d3bcbfaa6d922b52f8e7a49268b234e3930c628b): 1 of 2 operations of `imds.json` at 2018-02-01 on the data plane and 0 of 12 operations of `ManagedIdentity.json` at 2024-11-30 through the Resource Manager. `imds.json` at the newer stable version 2023-07-01 isn't pinned. Only the operations of `imds.json` under `/identity` are counted. More APIs have no pinned specification and aren't counted: App Service token endpoint, Azure Machine Learning token endpoint, Service Fabric token endpoint, Cloud Shell token endpoint, Azure Arc token endpoint.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

1 of 2 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/managed_identity.rs "each_documented_selector_picks_the_user_assigned_identity_it_names") | [Identity_GetToken](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/imds/data-plane/InstanceMetadataService/stable/2018-02-01/imds.json#L119)<br>`GET /identity/oauth2/token` |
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

## Check IMDS requests

Before the provider sees an IMDS token request, the listener checks its `Metadata` header. A request without `Metadata: true`, in lowercase, gets the `400` that IMDS documents for it, `bad_request_102` ([HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)), and the request log records it as answered by `metadata-header`:

```json
{"error":"bad_request_102","error_description":"Required metadata header not specified"}
```

## Check App Service requests

The listener checks every request to `/MSI/token` before any provider sees it. A request whose `X-IDENTITY-HEADER` isn't the listener's secret gets `403` with an empty body, which the request log records as answered by `identity-header`. The [REST endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) gives no error response. In a test in West US 3, App Service on Linux answered `403` with an empty body.

## Point a client at the emulator

Start the [managed identity listener](../../start-azure-double.md#run-the-managed-identity-listener) in an isolated test network. For IMDS, make `http://169.254.169.254` reach that listener, as [Serve the IMDS address](../../start-azure-double.md#serve-the-imds-address) describes, or use a loopback origin. Microsoft Learn documents no IMDS endpoint override, but Azure Double's start guide does: the selected .NET and Python clients read `AZURE_POD_IDENTITY_AUTHORITY_HOST`, as [Use a loopback IMDS endpoint](../../start-azure-double.md#use-a-loopback-imds-endpoint) describes. The accepted cases leave that variable unset and use the fixed address. Changing an authority URL does not redirect their host token requests. Do not send these requests to an Azure host.

For .NET, **Azure.Identity 1.21.0** uses `ManagedIdentityCredential`, with **Azure.Core 1.64.0** forwarding acquisition to **Microsoft.Identity.Client 4.93.0** (MSAL.NET). The [App Service endpoint settings](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) are `IDENTITY_ENDPOINT` and `IDENTITY_HEADER`: set the endpoint to the local listener's `/MSI/token` URL and use the listener's configured header value. For IMDS, use the fixed link-local address and the [managed identity client workflow](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-the-azure-identity-client-library), with other hosting environment settings absent. The accepted forms are system-assigned and IMDS client-ID selection.

For Python, **azure-identity 1.27.1** uses `ManagedIdentityCredential` with **msal 1.40.0**. Set `IDENTITY_ENDPOINT` to the local `/MSI/token` URL and `IDENTITY_HEADER` to the listener's configured value, following the [App Service endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference). For IMDS, use the [host-local token endpoint](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token) with competing hosting settings absent; the selected cases do not override it. The accepted forms match the .NET cases.

For **Azure.Security.KeyVault.Secrets 4.12.0**, supply the local vault's named HTTPS endpoint to `SecretClient` and use the managed identity credential, following the [managed identity client workflow](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-the-azure-identity-client-library). Keep certificate and challenge-resource verification enabled; [Key Vault client configuration](../key-vault/configure.md#client-settings) describes the local endpoint and certificate setup.

For **Microsoft.IdentityModel.JsonWebTokens 8.23.0**, validation consumes the application's issuer, audience and signing keys, as described in [access token validation](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens). It has no endpoint setting on this path. The accepted application fetches local metadata and its `jwks_uri`, then validates signature, issuer, audience and lifetime; the validator itself makes neither HTTP request.

For **PyJWT 2.15.1**, the accepted application supplies local signing keys, issuer and audience to `jwt.decode`, following its [validation documentation](https://github.com/jpadilla/pyjwt/blob/7d5ef55e42ce42221f58dc49943e92ccad1fa66a/docs/usage.rst). **cryptography 51.0.1** supplies its in-process [verification backend](https://github.com/pyca/cryptography/blob/0221b028c126b682abadbc37f56f6ca2a2a453f3/docs/hazmat/primitives/asymmetric/rsa.rst). Neither selected path has an endpoint setting. Keep signature, issuer, audience and lifetime checks enabled. The service clock does not change a client's or validator's clock; keep them aligned for lifetime checks.

## Coverage

Supported rows record offline acceptance with the pinned clients, not a comparison with a live Azure host. A Not implemented row describes a scenario without established end-to-end coverage; it does not imply that every underlying route is absent.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `imds-system-assigned` | Supported | Required. Acceptance: passed with Azure.Identity 1.21.0 on runner dotnet-identity; suite dependencies: Azure.Security.KeyVault.Secrets 4.12.0, Microsoft.Identity.Client 4.93.0. |
| `imds-user-assigned-client-id` | Supported | Required. Acceptance: passed with Azure.Identity 1.21.0 on runner dotnet-identity; suite dependencies: Azure.Security.KeyVault.Secrets 4.12.0, Microsoft.Identity.Client 4.93.0. |
| `app-service-system-assigned` | Supported | Required. Acceptance: passed with Azure.Identity 1.21.0 on runner dotnet-identity; suite dependencies: Azure.Security.KeyVault.Secrets 4.12.0, Microsoft.Identity.Client 4.93.0. |
| `app-service-wrong-header` | Supported | Required. Acceptance: passed with Azure.Identity 1.21.0 on runner dotnet-identity; suite dependencies: Azure.Security.KeyVault.Secrets 4.12.0, Microsoft.Identity.Client 4.93.0. |
| `imds-token-accepted-by-key-vault` | Supported | Required. Acceptance: passed with Azure.Identity 1.21.0 on runner dotnet-identity; suite dependencies: Azure.Security.KeyVault.Secrets 4.12.0, Microsoft.Identity.Client 4.93.0. |
| `python-imds-system-assigned` | Supported | Required. Acceptance: passed with azure-identity 1.27.1 on runner python-identity; suite dependencies: msal 1.40.0. |
| `python-imds-user-assigned-client-id` | Supported | Required. Acceptance: passed with azure-identity 1.27.1 on runner python-identity; suite dependencies: msal 1.40.0. |
| `python-app-service-system-assigned` | Supported | Required. Acceptance: passed with azure-identity 1.27.1 on runner python-identity; suite dependencies: msal 1.40.0. |
| `python-app-service-wrong-header` | Supported | Required. Acceptance: passed with azure-identity 1.27.1 on runner python-identity; suite dependencies: msal 1.40.0. |
| `assignment-replacement-validation-and-concurrency` | Not implemented | The scenario remains open. The fixed client programs do not check assignment readback, invalid documents or stale If-Match rejection, and discovery identifies no selected released-client sender for these management operations. |
| `imds-wire-response-and-time-fields` | Not implemented | The scenario remains open. Discovery leaves the complete wire-field requirements and timing equalities unsettled; the fixed suite does not assert them. |
| `imds-without-assignment` | Not implemented | The scenario remains open and has no fixed released-client case. The requested local HTTP 400 response is restored and checked by Rust integration tests; that does not establish this scenario's Azure parity or released-client coverage. |
| `imds-unmatched-client-id` | Not implemented | The scenario remains open. Discovery does not settle exact Azure responses across unmatched assignment conditions, and no fixed client test asserts this negative case. |
| `app-service-exact-header-rejection` | Not implemented | The scenario asks for exactly HTTP 401. It doesn't hold: the listener and the fixed clients expect 403, as App Service on Linux answered in West US 3. |
| `dotnet-imds-object-id` | Not implemented | The scenario remains open because the unchanged fixed suite cannot send this selector form. |
| `dotnet-imds-resource-id` | Not implemented | The scenario remains open. Discovery does not establish the requested alternativeNames matching rule, and the fixed suite cannot send this form. |
| `dotnet-app-service-client-id` | Not implemented | The scenario remains open because no permitted fixed test sends the App Service client-ID form. |
| `dotnet-app-service-object-id` | Not implemented | The scenario remains open because the unchanged fixed programs cannot send this selector form. |
| `dotnet-app-service-resource-id` | Not implemented | The scenario remains open. Discovery establishes mi_res_id serialization but not the requested matching rule, and no fixed test covers the form. |
| `python-imds-object-id` | Not implemented | The scenario remains open because no permitted fixed test sends this selector form. |
| `python-imds-resource-id` | Not implemented | The scenario remains open. The requested matching rule lacks evidence, and no permitted fixed test sends this form. |
| `python-app-service-client-id` | Not implemented | The scenario remains open because the unchanged fixed suite cannot send this App Service form. |
| `python-app-service-object-id` | Not implemented | The scenario remains open because no permitted fixed test sends this selector form. |
| `python-app-service-resource-id` | Not implemented | The scenario remains open. Discovery establishes mi_res_id serialization but leaves the matching algorithm unproven, and no fixed test covers the form. |
| record-graph-gap | Unsupported | The reporting gap remains: Graph acceptance of a managed identity token: Unknown; the released Graph client needs application code to allow a local host, which [Work with the clients customers ship](../../design/principles.md#p4-work-with-the-clients-customers-ship) rules out. This reporting requirement has no executable case in the fixed suite. Sources: docs/client-endpoints.md; docs/design/principles.md#p4-work-with-the-clients-customers-ship; tests/acceptance/managed-identity/tests.json |
| graph-acceptance-unknown | Unsupported | Graph acceptance of a managed identity token remains Unknown. The prepared Graph clients are not selected acceptance clients, and no fixed Graph test exists. No acceptance claim is inferred from implementation source. Sources: docs/client-endpoints.md; docs/design/principles.md#p4-work-with-the-clients-customers-ship; tests/acceptance/managed-identity/tests.json |
| no-graph-host-check-relaxation | Unsupported | No case supplies allowed hosts or application code that relaxes the client's host check. The principle [Work with the clients customers ship](../../design/principles.md#p4-work-with-the-clients-customers-ship) remains enforced, and the prepared Graph gap remains open. Sources: docs/client-endpoints.md; docs/design/principles.md#p4-work-with-the-clients-customers-ship; tests/acceptance/managed-identity/tests.json |
| Microsoft Graph accepts a managed identity token and restricts an identity without application roles to its own service principal. | Unsupported | This experience is prepared, not required, and no fixed test implements it. [Work with the clients customers ship](../../design/principles.md#p4-work-with-the-clients-customers-ship): do not add application code that relaxes the Graph client's allowed-host check. [Evidence decides](../../design/principles.md#p13-evidence-decides): acceptance remains Unknown rather than being inferred from the Graph double's source. Sources: https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/318b019e7b6382d6b8e98a6e73ee5660ae271e38/src/Microsoft.Graph/GraphServiceClient.cs; https://github.com/microsoftgraph/msgraph-sdk-dotnet-core/blob/b68cd878daf44528f2bc34af61ee4e885e678170/src/Microsoft.Graph.Core/Authentication/AzureIdentityAccessTokenProvider.cs; https://github.com/microsoft/kiota-dotnet/blob/9d99bb1efdf7fb98b6c37dfc9a78ced5b13e321c/src/authentication/azure/AzureIdentityAccessTokenProvider.cs; docs/client-endpoints.md |
| `OpenID provider configuration` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `OpenID signing keys` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `SetSecret` | Provided by [Azure Key Vault](../key-vault/README.md) | Azure Key Vault serves this operation; this service's build doesn't implement it. |
| `GetSecret` | Provided by [Azure Key Vault](../key-vault/README.md) | Azure Key Vault serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

## Seed and inspect data

Run these commands in Bash against a fresh instance whose managed identity listener serves the fixed IMDS address, as [Serve the IMDS address](../../start-azure-double.md#serve-the-imds-address) describes. The example uses the acceptance network's management address and that IMDS origin; replace each with the one your instance reports. For a [loopback IMDS endpoint](../../start-azure-double.md#use-a-loopback-imds-endpoint), set `IMDS` to the `endpoints.managedIdentity` origin without the trailing slash. Set the variables before running the demonstrations:

```text
export ENDPOINT=http://127.0.0.1:7400
export IMDS=http://169.254.169.254
```

Import a fictional tenant through the [tenant management API](../../management.md#tenants). It holds two managed identity service principals and the service principals of the resources the token requests below ask for: Azure Resource Manager (`https://management.azure.com/`) and Azure Key Vault (`https://vault.azure.net`). A token request identifies its resource by one of a service principal's `servicePrincipalNames`, so a tenant without that service principal gives the request HTTP 400 and no token. The command prints the HTTP status rather than the import response.

```console
$ curl -s -X POST "$ENDPOINT/api/management/tenants" -H 'Content-Type: application/json' -d '{"document":{"organization":{"id":"11111111-1111-4111-8111-111111111111","displayName":"Fictional identity tenant","verifiedDomains":[{"name":"fictional.example","isDefault":true}]},"servicePrincipals":[{"id":"22222222-2222-4222-8222-222222222222","appId":"33333333-3333-4333-8333-333333333333","displayName":"fictional-vm","servicePrincipalType":"ManagedIdentity","alternativeNames":["isExplicit=False","/subscriptions/44444444-4444-4444-8444-444444444444/resourceGroups/demo/providers/Microsoft.Compute/virtualMachines/fictional-vm"]},{"id":"55555555-5555-4555-8555-555555555555","appId":"66666666-6666-4666-8666-666666666666","displayName":"fictional-identity","servicePrincipalType":"ManagedIdentity","alternativeNames":["isExplicit=True","/subscriptions/44444444-4444-4444-8444-444444444444/resourceGroups/demo/providers/Microsoft.ManagedIdentity/userAssignedIdentities/fictional-identity"]},{"id":"77777777-7777-4777-8777-777777777777","appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013","displayName":"Windows Azure Service Management API","servicePrincipalNames":["https://management.azure.com/","https://management.core.windows.net/","797f4846-ba00-4fd7-ba43-dac1f8f63013"]},{"id":"88888888-8888-4888-8888-888888888888","appId":"cfa8b339-82a2-471a-a3c9-0fc0be7a4093","displayName":"Azure Key Vault","servicePrincipalNames":["https://vault.azure.net","cfa8b339-82a2-471a-a3c9-0fc0be7a4093"]}]}}' -o /dev/null -w '%{http_code}\n'
200
```

Assign the fictional VM's system identity and the user-assigned identity to this host. These are the service principals' object IDs (`id`), which differ from their client IDs (`appId`). The response and readback show the configuration's version in `etag`: the first assignment on a fresh instance is version `"1"`.

```console
$ curl -s -X PUT "$ENDPOINT/api/management/managed-identity/configuration" -H 'Content-Type: application/json' -d '{"document":{"tenant":"11111111-1111-4111-8111-111111111111","systemAssigned":"22222222-2222-4222-8222-222222222222","userAssigned":["55555555-5555-4555-8555-555555555555"]}}'
{"document":{"systemAssigned":"22222222-2222-4222-8222-222222222222","tenant":"11111111-1111-4111-8111-111111111111","userAssigned":["55555555-5555-4555-8555-555555555555"]},"etag":"\"1\""}
```

Read back the assigned tenant and object IDs. For a replacement, read the current version and send it in `If-Match` as described in [Versions and If-Match](../../management.md#versions-and-if-match); a create on an empty instance sends no version.

```console
$ curl -s -X GET "$ENDPOINT/api/management/managed-identity/configuration"
{"document":{"systemAssigned":"22222222-2222-4222-8222-222222222222","tenant":"11111111-1111-4111-8111-111111111111","userAssigned":["55555555-5555-4555-8555-555555555555"]},"etag":"\"1\""}
```

Request tokens from the IMDS path, as code on a virtual machine does: one for Azure Resource Manager with the system-assigned identity, then one for Azure Key Vault with the user-assigned identity, selected by its client ID. Each command prints only the HTTP status.

```console
$ curl -s -X GET "$IMDS/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https://management.azure.com/" -H 'Metadata: true' -o /dev/null -w '%{http_code}\n'
200
$ curl -s -X GET "$IMDS/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https://vault.azure.net&client_id=66666666-6666-4666-8666-666666666666" -H 'Metadata: true' -o /dev/null -w '%{http_code}\n'
200
```

The Portal's [Management page](../../portal.md#management) exposes the same declared configure and show operations. Use **managed identity configure** to submit the document and **managed identity show** to inspect it. Use the REST readback above in automation. The selected scope includes no service-specific Portal page or screenshot.

If assignment fails, check that the tenant is imported and that each assigned object has `servicePrincipalType` set to `ManagedIdentity`. If a token request gets HTTP 400 after assignment, check that the tenant holds a service principal whose `servicePrincipalNames` lists the request's `resource`, as the import above does for Resource Manager and Key Vault. An IMDS request requires `Metadata: true`; an App Service request requires the configured `X-IDENTITY-HEADER`. The listener checks these before token acquisition. Use the [request log](../../management.md#request-log) to distinguish `metadata-header` or `identity-header` rejection from `route:imds-token` or `route:app-service-token` handling. No token is printed in these demonstrations.

## Differences from Azure

- `assignment-replacement-validation-and-concurrency`: seed and read host configuration through the local management API, as above. Rust integration tests check over HTTP that an invalid document gets `400 InvalidInput` and changes nothing, that a replacement without `If-Match` gets `428` and that one naming another version gets `412`. No accepted released-client case covers these checks.
- `imds-wire-response-and-time-fields`: the accepted cases establish token acquisition and validation, rather than exact equality of every response time field. Keep service and validator clocks aligned.
- `imds-without-assignment`: a header-valid request without host configuration gets local HTTP 400 with string `error` and `error_description` fields. The released-client negative scenario is not established; configure the host before acquiring a token.
- `imds-unmatched-client-id`: a selector that names no identity assigned to the host gets HTTP 400 and no token, never the system-assigned identity's. IMDS answers `{"error":"invalid_request","error_description":"Identity not found"}` and App Service `{"statusCode":400,"message":"Unable to load the proper Managed Identity."}`. Microsoft Learn documents neither body; they are the ones Azure returned in public client reports, [azure-sdk-for-net#46308](https://github.com/Azure/azure-sdk-for-net/issues/46308) for IMDS and [microsoft-identity-web#3218](https://github.com/AzureAD/microsoft-identity-web/issues/3218) for App Service, where Azure's answer also carried a correlation ID that this listener omits. Rust integration tests check both bodies over HTTP; no accepted released-client case covers them.
- `app-service-exact-header-rejection`: a wrong-header request gets `403`, not the `401` this scenario asks for, as [Check App Service requests](#check-app-service-requests) describes.
- `dotnet-imds-object-id`: the listener selects by `object_id` on IMDS. Rust integration tests check it over HTTP, but no accepted released-client case covers it; the tested form is IMDS client-ID selection.
- `dotnet-imds-resource-id`: the listener matches `msi_res_id` against the resource ID in the identity's `alternativeNames`, ignoring case. Rust integration tests check it over HTTP, but no accepted released-client case covers it, and Microsoft documents no matching rule; the tested form is IMDS client-ID selection.
- `dotnet-app-service-client-id`: the listener selects by `client_id` on App Service. Rust integration tests check it over HTTP, but no accepted released-client case covers it; the tested forms are the system-assigned App Service form and IMDS client-ID selection.
- `dotnet-app-service-object-id`: the listener selects by `principal_id`, or its alias `object_id`, on App Service. Rust integration tests check it over HTTP, but no accepted released-client case covers it; the tested App Service form is system-assigned.
- `dotnet-app-service-resource-id`: the listener matches `mi_res_id` against the resource ID in the identity's `alternativeNames`, ignoring case. Rust integration tests check it over HTTP, but no accepted released-client case covers it, and Microsoft documents no matching rule; the tested App Service form is system-assigned.
- `python-imds-object-id`: the listener selects by `object_id` on IMDS. Rust integration tests check it over HTTP, but no accepted released-client case covers it; the tested form is IMDS client-ID selection.
- `python-imds-resource-id`: the listener matches `msi_res_id` against the resource ID in the identity's `alternativeNames`, ignoring case. Rust integration tests check it over HTTP, but no accepted released-client case covers it, and Microsoft documents no matching rule; the tested form is IMDS client-ID selection.
- `python-app-service-client-id`: the listener selects by `client_id` on App Service. Rust integration tests check it over HTTP, but no accepted released-client case covers it; the tested forms are the system-assigned App Service form and IMDS client-ID selection.
- `python-app-service-object-id`: the listener selects by `principal_id`, or its alias `object_id`, on App Service. Rust integration tests check it over HTTP, but no accepted released-client case covers it; the tested App Service form is system-assigned.
- `python-app-service-resource-id`: the listener matches `mi_res_id` against the resource ID in the identity's `alternativeNames`, ignoring case. Rust integration tests check it over HTTP, but no accepted released-client case covers it, and Microsoft documents no matching rule; the tested App Service form is system-assigned.
- Each token endpoint serves only the `api-version` the released clients send: `2018-02-01` on IMDS and `2019-08-01` on App Service. [IMDS documents `2018-02-01` or later](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http); here a request with another version, none or two gets HTTP 400 `invalid_request` naming `api-version`.
- A token request sends at most one identity selector, from the names its endpoint documents, and each parameter once. The [App Service reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) documents its selectors as mutually exclusive, and the listener applies the same rule to IMDS. Any other request gets HTTP 400 `invalid_request` naming the parameter, rather than a token for an identity it didn't select.
- A token request whose `resource` names no service principal in the configured tenant gets HTTP 400 `invalid_request`. For that case, the IMDS [HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference) documents `invalid_resource`, with `AADSTS50001` in its description.
- "record-graph-gap": the coverage report records Graph acceptance as Unknown; use the validated Key Vault case rather than infer Graph acceptance.
- "graph-acceptance-unknown": no Graph acceptance result is established by these client cases.
- "no-graph-host-check-relaxation": the examples keep the client's host checks unchanged instead of adding allowed-host overrides in application code.
- "Microsoft Graph accepts a managed identity token and restricts an identity without application roles to its own service principal.": the selected tests do not establish this behavior; use the coverage of [Microsoft Graph](../graph/README.md) separately.
- The listener serves IMDS at `169.254.169.254` only when a local interface [already has that address](../../start-azure-double.md#serve-the-imds-address). Otherwise a client must read `AZURE_POD_IDENTITY_AUTHORITY_HOST`, which Microsoft Learn doesn't document.
- Azure Machine Learning, Service Fabric, Cloud Shell and Azure Arc managed identity endpoints aren't emulated.

## Evidence

The [listener and token tests](../../../crates/azure-double/tests/managed_identity.rs) check the listener's header answers and the token requests of the `azure-double` executable with direct HTTP requests. The coverage table above records the released clients' cases.

The [example provider's start tests](../../../crates/azure-double-provider-example/tests/start.rs) verify synthetic token responses for IMDS (`api-version=2018-02-01`) and App Service (`api-version=2019-08-01`) by sending HTTP requests to `azure-double-example` on loopback.

The separate [client endpoint probes](../../client-endpoints.md#run-the-probes) use a stand-in, not either executable, and their IMDS cases use an endpoint override rather than the fixed IMDS address.
