# Managed Identities for Azure Resources

A [managed identity](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview) lets code on an Azure resource get tokens without a secret of its own. Azure Double manages [user-assigned identities](#manage-user-assigned-identities) and their [federated identity credentials](#manage-federated-identity-credentials) through Resource Manager. It also has a listener for the Azure Instance Metadata Service (IMDS) and App Service token endpoints, but it issues no tokens.

The listener's host is `managedIdentity`, the name that [fault rules](../../management.md#fault-rules) and the [request log](../../management.md#request-log) use. A [provider](../../providers.md) issues tokens through routes on `Host::ManagedIdentity`.

## What it emulates

### Manage user-assigned identities

The Resource Manager listener creates, reads, tags, lists and deletes `Microsoft.ManagedIdentity/userAssignedIdentities` resources, as the [REST reference](https://learn.microsoft.com/en-us/rest/api/managedidentity/user-assigned-identities) describes them, at `api-version` `2024-11-30` and at `2025-05-31-preview`, which `az identity` sends. Each identity gets a `principalId` and a `clientId` when it's created. Both stay the same until it's deleted, and an identity created again with the same name gets new ones. `tenantId` is the tenant of the caller that created it.

[Register Azure Double with the Azure CLI](../../start-azure-double.md#register-with-the-azure-cli) and sign in, then manage an identity in a resource group:

```sh
az group create --name identities --location westus
az identity create --resource-group identities --name builder --location westus --tags team=build
az identity show --resource-group identities --name builder --query '{principalId:principalId, clientId:clientId}'
az identity update --resource-group identities --name builder --tags team=release
az identity list --resource-group identities --output table
az identity delete --resource-group identities --name builder
```

A `PUT` needs a `location`, the name or display name of a public Azure region where Azure offers user-assigned identities ([recorded Providers - Get list](https://github.com/Azure/PSRule.Rules.Azure/blob/3a32b8c3ed39aa631d35211dd0943d899e5f14a5/data/providers/microsoft.managedidentity/types.json#L188-L263)), and replaces the identity's tags. A `PATCH` without `tags` keeps them. A `PUT` or `PATCH` that names an unavailable region gets `400` `LocationNotAvailableForResourceType`, and an otherwise valid one that names a different supported region from the identity's gets `501` `NotImplemented`; neither changes anything. Each answer has `tags`, empty when none were sent, and `isolationScope` `None`; at `2025-05-31-preview` it also has `assignmentRestrictions` with no providers. A list returns up to 100 identities in the order they were created, and its `nextLink` returns the rest. A resource group that holds an identity can't be deleted until the identity is.

### Manage federated identity credentials

A [federated identity credential](https://learn.microsoft.com/en-us/entra/workload-id/workload-identity-federation) names the outside token that an identity accepts: its `issuer`, `subject` and `audiences`. The Resource Manager listener creates, replaces, reads, lists and deletes the `federatedIdentityCredentials` of a user-assigned identity, as the [REST reference](https://learn.microsoft.com/en-us/rest/api/managedidentity/federated-identity-credentials) describes them, at `api-version` `2024-11-30` only. Azure Double stores the credentials and doesn't use them to issue a token.

`azure-mgmt-msi` 7.1.0 manages them at `api-version` `2024-11-30`. With a `ManagedServiceIdentityClient` named `client` for Azure Double, as the [acceptance suite](../../../tests/acceptance/managed-identity/arm/run.py) creates it:

```python
client.federated_identity_credentials.create_or_update(
    "identities",
    "builder",
    "main-branch",
    {"properties": {
        "issuer": "https://token.actions.githubusercontent.com",
        "subject": "repo:contoso/app:ref:refs/heads/main",
        "audiences": ["api://AzureADTokenExchange"],
    }},
)
```

A `PUT` gets `201` for a new credential and `200` for one it replaces. A name is 3 to 120 letters, digits, hyphens and underscores that start with a letter or a digit, and is matched without regard to case. The refusals below change nothing. Except for a missing credential, their statuses and messages are from [Microsoft's list of credential errors](https://github.com/MicrosoftDocs/entra-docs/blob/82598d9283407e54e3e7b8b96291863e3ee05dc2/docs/workload-id/workload-identity-federation-considerations.md#L175-L183); the list gives no error codes, so the codes are Azure Double's own.

| Request | Status and code |
|---|---|
| A name that breaks the rule above | `400` `InvalidResourceName` |
| A missing or empty `issuer`, `subject` or `audiences` | `400` `BadRequest` |
| A number of audiences other than one | `400` `BadRequest` |
| An `issuer` and `subject` that another credential of the identity has | `400` `BadRequest` |
| A `PUT` that loses to another write of the same identity | `409` `Conflict` |
| A `GET` of a credential that doesn't exist | `404` `ResourceNotFound` |
| An otherwise valid request under an identity that doesn't exist | `404` `ResourceNotFound` |

A `DELETE` gets `200` when the credential existed and `204` when not. A list returns the credentials in the order they were created, up to `$top` of them and at most 100, and its `nextLink` returns the rest. Deleting an identity deletes its credentials.

### Receive token requests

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
Azure Double implements 10 of 14 operations of Managed identities, from [azure-rest-api-specs at d3bcbfa](https://github.com/Azure/azure-rest-api-specs/tree/d3bcbfaa6d922b52f8e7a49268b234e3930c628b): 0 of 2 operations of `imds.json` at 2018-02-01 on the data plane and 10 of 12 operations of `ManagedIdentity.json` at 2024-11-30 through the Resource Manager. `imds.json` at the newer stable version 2023-07-01 isn't pinned. Only the operations of `imds.json` under `/identity` are counted. More APIs have no pinned specification and aren't counted: App Service token endpoint, Azure Machine Learning token endpoint, Service Fabric token endpoint, Cloud Shell token endpoint, Azure Arc token endpoint.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

0 of 2 implemented.

|  | Operation |
|---|---|
| ❌ | [Identity_GetToken](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/imds/data-plane/InstanceMetadataService/stable/2018-02-01/imds.json#L119)<br>`GET /identity/oauth2/token` |
| ❌ | [Identity_GetInfo](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/imds/data-plane/InstanceMetadataService/stable/2018-02-01/imds.json#L237)<br>`GET /identity/info` |

### In a Resource Group

9 of 9 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity
```

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/managed_identity_identities.rs "lists_page_through_a_group_and_a_subscription") | [UserAssignedIdentities_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L174)<br>`GET .../userAssignedIdentities` |
| [✅](../../../crates/azure-double/tests/managed_identity_identities.rs "an_identity_keeps_its_ids_across_writes_and_reads") | [UserAssignedIdentities_Get](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L216)<br>`GET .../userAssignedIdentities/{resourceName}` |
| [✅](../../../crates/azure-double/tests/managed_identity_identities.rs "an_identity_keeps_its_ids_across_writes_and_reads") | [UserAssignedIdentities_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L260)<br>`PUT .../userAssignedIdentities/{resourceName}` |
| [✅](../../../crates/azure-double/tests/managed_identity_identities.rs "a_patch_replaces_the_tags_and_keeps_the_rest") | [UserAssignedIdentities_Update](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L319)<br>`PATCH .../userAssignedIdentities/{resourceName}` |
| [✅](../../../crates/azure-double/tests/managed_identity_identities.rs "a_deleted_identity_is_gone") | [UserAssignedIdentities_Delete](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L372)<br>`DELETE .../userAssignedIdentities/{resourceName}` |
| [✅](../../../crates/azure-double/tests/managed_identity_federated_credentials.rs "a_list_of_credentials_pages_by_top") | [FederatedIdentityCredentials_List](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L418)<br>`GET .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials` |
| [✅](../../../crates/azure-double/tests/managed_identity_federated_credentials.rs "a_credential_is_created_read_updated_and_deleted") | [FederatedIdentityCredentials_Get](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L483)<br>`GET .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |
| [✅](../../../crates/azure-double/tests/managed_identity_federated_credentials.rs "a_credential_is_created_read_updated_and_deleted") | [FederatedIdentityCredentials_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L535)<br>`PUT .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |
| [✅](../../../crates/azure-double/tests/managed_identity_federated_credentials.rs "a_credential_is_created_read_updated_and_deleted") | [FederatedIdentityCredentials_Delete](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L602)<br>`DELETE .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |

### Other Resource Manager Operations

1 of 3 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/managed_identity_identities.rs "lists_page_through_a_group_and_a_subscription") | [UserAssignedIdentities_ListBySubscription](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L135)<br>`GET /subscriptions/{subscriptionId}/providers/Microsoft.ManagedIdentity`<br>`/userAssignedIdentities` |
| ❌ | [SystemAssignedIdentities_GetByScope](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L58)<br>`GET /{scope}/providers/Microsoft.ManagedIdentity/identities/default` |
| ❌ | [Operations_List](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L99)<br>`GET /providers/Microsoft.ManagedIdentity/operations` |
<!-- operations:end -->

## Point a client at the emulator

The listener is off by default. Start Azure Double with `azure-double start --managed-identity-origin http://127.0.0.1:7498 --managed-identity-header synthetic-secret`, where the secret is a fictional value of your choice. [Run the managed identity listener](../../start-azure-double.md#run-the-managed-identity-listener) describes both options and the variables to leave unset. The installed executable answers a valid token request with `501`, so these settings reach the listener but get no token:

- Azure.Identity 1.21.0 for .NET, through MSAL.NET 4.93.0: for App Service, set `IDENTITY_ENDPOINT` to `http://127.0.0.1:7498/MSI/token` and `IDENTITY_HEADER` to `synthetic-secret`, then create a [`ManagedIdentityCredential`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.managedidentitycredential). For IMDS, set only `AZURE_POD_IDENTITY_AUTHORITY_HOST` to `http://127.0.0.1:7498`.
- azure-identity 1.27.1 for Python, through MSAL Python 1.40.0: set the same variables, then create a [`ManagedIdentityCredential`](https://learn.microsoft.com/en-us/python/api/azure-identity/azure.identity.managedidentitycredential).
- MSAL Python 1.40.0: set the same variables, then create a [`ManagedIdentityClient`](https://learn.microsoft.com/en-us/python/api/msal/msal.managed_identity.managedidentityclient).

The [client endpoint probes](../../client-endpoints.md) got tokens from a stand-in with these settings. The [client table](../../start-azure-double.md#use-app-service-managed-identity) links the client source that reads each variable. To test a client that uses the fixed IMDS address, [serve that address](../../start-azure-double.md#serve-the-imds-address).

## Coverage

The [full operation reference](#full-managed-identities-for-azure-resources-operation-reference) marks the six user-assigned identity operations and the four federated identity credential operations. Their Resource Manager tests, for [identities](../../../crates/azure-double/tests/managed_identity_identities.rs) and for [credentials](../../../crates/azure-double/tests/managed_identity_federated_credentials.rs), send direct HTTP requests to the `azure-double` executable. Their [acceptance suite](../../../tests/acceptance/managed-identity/arm/run.py) runs the released `azure-mgmt-msi` 7.1.0 client against the executable at `api-version` `2024-11-30`; it hasn't run against Azure. The listener only checks headers, so no token operation is implemented.

The suite signs in with `ClientSecretCredential(disable_instance_discovery=True)`, which turns off authority validation, so the client doesn't check that its sign-in server is a genuine Microsoft one. A pass shows that the management calls work with that test-only credential. It doesn't show that an application signs in unchanged: Azure Identity for Python can't validate Azure Double's authority, a [gap in Microsoft Entra ID support](../entra/README.md#differences-from-azure) that [#986](https://github.com/Azure/double/issues/986) tracks. The Azure CLI's `AZURE_CORE_INSTANCE_DISCOVERY=false` also turns off authority validation, but it's set in the test environment, outside the application's code ([Instance discovery](../entra/README.md#instance-discovery)). The suite's setting is in the client's code, so don't copy it into an application.

The [listener tests](../../../crates/azure-double/tests/managed_identity.rs) check the `400`, `403` and `501` answers of the `azure-double` executable with direct HTTP requests, including an App Service request without `X-IDENTITY-HEADER`. In App Service, Azure.Identity 1.21.0 with MSAL.NET 4.93.0 and azure-identity 1.27.1 with MSAL Python 1.40.0 got the `403` answer to a wrong header.

The [example provider's start tests](../../../crates/azure-double-provider-example/tests/start.rs) verify synthetic token responses for IMDS (`api-version=2018-02-01`) and App Service (`api-version=2019-08-01`) by sending HTTP requests to `azure-double-example` on loopback. Run them from the repository root with `cargo test --locked -p azure-double-provider-example --test start`. The managed identity tests in that suite launch the example executable with these arguments:

```sh
azure-double-example start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --managed-identity-origin http://127.0.0.1:0 --managed-identity-header synthetic-secret --output json
```

These are example-only HTTP tests. The separate [client endpoint probes](../../client-endpoints.md#run-the-probes) use a stand-in, not either executable, and their IMDS cases use an endpoint override rather than the fixed IMDS address.

The [acceptance suite](../../../tests/acceptance/managed-identity/README.md) describes token scenarios for the same client versions. It needs a product that issues tokens, so it can't pass against this executable.

## Seed and inspect data

The service has no identities or tokens to seed. Create the identities a test needs through Resource Manager, as in [Manage user-assigned identities](#manage-user-assigned-identities). A test can choose the listener's next error with a [fault rule](../../management.md#fault-rules) and read its requests from the [request log](../../management.md#request-log). Start a fresh instance with the command in [Point a client at the emulator](#point-a-client-at-the-emulator), then run these commands in one Bash session:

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
- Azure creates a service principal in Microsoft Entra ID for each identity. Azure Double creates none, so Microsoft Graph doesn't list an identity's `principalId` or `clientId`, and no client can sign in as the identity.
- The user-assigned identity operations serve only `api-version` `2024-11-30` and `2025-05-31-preview`, and the federated identity credential operations only `2024-11-30`. Azure CLI 2.94.1 sends [`2025-01-31-preview`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/identity/aaz/latest/identity/federated_credential/_create.py#L28) for `az identity federated-credential`, so those commands get `400` `UnsupportedApiVersion` ([issue 1371](https://github.com/Azure/double/issues/1371)).
- Azure allows an identity [20 federated identity credentials](https://learn.microsoft.com/en-us/entra/workload-id/workload-identity-federation-considerations) and limits the length of their values. Azure Double has neither limit, because no published source gives the answer to a write that exceeds one.
- A credential with `claimsMatchingExpression`, a preview property, gets `501` `NotImplemented`. So does a list with a `$top` that isn't a positive integer, or with a `$skiptoken` that isn't a whole number.
- Azure refuses credentials for identities in [Malaysia South](https://learn.microsoft.com/en-us/entra/workload-id/workload-identity-federation-considerations). Azure Double doesn't let you create an identity there. Azure also refuses issuers that it doesn't accept, and Azure Double accepts any issuer.
- A location must be a public region where Azure offers user-assigned identities, as this [recorded Providers - Get list](https://github.com/Azure/PSRule.Rules.Azure/blob/3a32b8c3ed39aa631d35211dd0943d899e5f14a5/data/providers/microsoft.managedidentity/types.json#L188-L263) has them.
- `isolationScope` accepts only `None`, and the preview's `assignmentRestrictions` only an empty list of providers. Azure accepts other values of both.
- A valid `PUT` or `PATCH` that names a different supported region from the identity's gets `501` `NotImplemented`; one that names an unavailable region gets `400` `LocationNotAvailableForResourceType`. The [pinned specification](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json) lets a client set `location` only when it creates the identity, and no published source gives Azure's answer.
- Two answers are Azure Double's own choices, because no published source gives Azure's: a list page holds 100 identities, and a name that breaks the [naming rules](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftmanagedidentity) gets `400` `InvalidResourceName`.
- System-assigned identities and the provider's operations list aren't implemented.
- Identities aren't kept when Azure Double stops, and a resource group that holds one can't be deleted until the identity is.
- The listener serves IMDS at `169.254.169.254` only when a local interface [already has that address](../../start-azure-double.md#serve-the-imds-address). Otherwise a client must read `AZURE_POD_IDENTITY_AUTHORITY_HOST`, which Microsoft Learn doesn't document.
- Azure Machine Learning, Service Fabric, Cloud Shell and Azure Arc managed identity endpoints aren't emulated.
