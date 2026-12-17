# Azure Resource Manager

Use the [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) listener to register Azure Double as a cloud with the [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli) or to [read a subscription](#read-a-subscription) by ID. Registration changes the CLI configuration. It does not sign you in or create any resources.

## Register a local cloud

In a disposable container with outbound networking disabled, [start Azure Double](../../start-azure-double.md) with the default ports. Open another Bash terminal in the same container. The subshell uses a fresh Azure CLI configuration, restores the previous selection and removes the test cloud.

```bash
(
  set -e
  AZURE_CONFIG_DIR=$(mktemp -d)
  export AZURE_CONFIG_DIR
  export AZURE_CORE_COLLECT_TELEMETRY=false AZURE_CORE_CHECK_VERSION=false
  export AZURE_EXTENSION_USE_DYNAMIC_INSTALL=no
  arm=http://localhost:7401
  curl -fsS -o /dev/null -w 'Metadata: %{http_code}\n' "$arm/metadata/endpoints?api-version=2022-09-01"
  previous=$(az cloud show --query name -o tsv)
  az cloud register --name AzureDouble --endpoint-resource-manager "$arm"
  az cloud set --name AzureDouble --only-show-errors
  az cloud show --query endpoints.resourceManager -o tsv
  az cloud set --name "$previous" --only-show-errors
  az cloud unregister --name AzureDouble
)
```

The first line shows the HTTP status from `curl`. The second shows the Resource Manager address of the selected cloud:

```console
Metadata: 200
http://localhost:7401
```

If you choose a different port, use the address from startup without its final slash. Azure CLI 2.94.1 appends `/metadata/endpoints`; a trailing slash gives it `//metadata/endpoints`, which returns `501`.

For HTTPS, use the HTTPS address and set `REQUESTS_CA_BUNDLE` in the subshell to the file from `azure-double certificate export`. Pass the same file to `curl` with `--cacert`. No change to the system trust store is necessary.

## What the CLI discovers

`GET /metadata/endpoints?api-version=2022-09-01` needs no token. The response contains the cloud name `AzureDouble` and the running Resource Manager, sign-in authority and [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) addresses. The [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) suffix includes the listener port, for example `vault.localhost:7404`. The CLI adds a leading dot.

Azure CLI 2.94.1 keeps the address you pass to `az cloud register` in `endpoints.resourceManager`, without a trailing slash. Azure Double returns the same local address with a trailing slash as the only token audience. The CLI copies that value into `endpoints.management` and `endpoints.activeDirectoryResourceId`.

Specify `api-version=2022-09-01` exactly once. Azure Double returns `400 UnsupportedApiVersion` for a missing, empty, repeated or unsupported version. A `POST` to this path returns `405`. Azure Double defines both errors locally. Look for `route:metadata` in the [request log](../../management.md#request-log).

## Read a subscription

Use [Subscriptions - Get](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/get?view=rest-resources-2022-12-01) to read one [stored subscription](../../management.md#subscriptions). Azure Double verifies the token through the [shared bearer check](../../../crates/azure-double-bearer/src/lib.rs) and looks up the subscription only in the token's tenant. Any valid Resource Manager token for that tenant can read its subscriptions. The read does not check role assignments.

1. [Import a tenant](../../management.md#tenants) with a subscription, a test application and service principals for the application and Resource Manager. For the Resource Manager service principal, include the local address from [cloud metadata](#what-the-cli-discovers) in `servicePrincipalNames`, with and without its final slash. The import returns `200`.
2. Request a token from the [local sign-in authority](../entra/README.md#tokens-and-claims). For the default HTTP listener, use the scope `http://localhost:7401/.default`. The response is JSON that contains `access_token`. Keep that test access token in the Bash variable `token`.
3. Run the following command in the same container. Replace the fictional subscription ID with yours. If you change the address, use it in both the scope and the request.

```bash
arm=http://localhost:7401
subscription=aaaaaaaa-0000-4000-8000-000000000001
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -w '\nHTTP %{http_code}\n' "$arm/subscriptions/$subscription?api-version=2022-12-01"
```

For the fictional subscription **First**, the response includes the tenant ID and the default state:

```console
{"displayName":"First","id":"/subscriptions/aaaaaaaa-0000-4000-8000-000000000001","state":"Enabled","subscriptionId":"aaaaaaaa-0000-4000-8000-000000000001","tenantId":"11111111-1111-4111-8111-111111111111"}
HTTP 200
```

The accepted audiences are the local Resource Manager address, `https://management.azure.com` and `https://management.core.windows.net`, each with or without a final slash. Azure Double uses the public addresses only as token identifiers. Send requests to the local address.

| Request | Answer |
| --- | --- |
| A subscription in the token's tenant | `200` with `id`, `subscriptionId`, `tenantId`, `state` and any other stored properties, such as `displayName` and `subscriptionPolicies` |
| A subscription that no tenant holds | `404 SubscriptionNotFound` |
| A subscription of another tenant | `401 InvalidAuthenticationTokenTenant`, without any of its properties. The message names the token's issuer, the issuer of the subscription's tenant and the local authority for that tenant |
| No `Authorization` header | `401 AuthenticationFailed` |
| A token past its `exp` on the service clock | `401 ExpiredAuthenticationToken`, with both times |
| Any other token that fails the check | `401 InvalidAuthenticationToken` |
| A missing `api-version` | `400 MissingApiVersionParameter` |
| An `api-version` other than `2022-12-01` | `400 InvalidApiVersionParameter`, naming the version |
| More than one `api-version`, with or without a value | `400 InvalidApiVersionParameter`, naming every value sent, joined with a comma; an `api-version` without a value counts as an empty one |

Each error in the table carries `x-ms-failure-cause: gateway`. On a `401`, the `Bearer` challenge includes an `authorization_uri` for the local authority and the subscription's tenant, or `common` for an unknown subscription. Look for `route:subscription` in the [request log](../../management.md#request-log).

These answers follow published Azure responses:

- No `Authorization` header: the response to a subscription read in an [Azure CLI extension recording](https://github.com/Azure/azure-cli-extensions/blob/af1f88c2a4bb20c6c9bab422967a15d7805259a5/src/quantum/azext_quantum/tests/latest/recordings/test_submit.yaml#L1256-L1294).
- An expired token: the gateway response in an [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/e7d919d784bb972e72a18540151882fe266cc47a/src/RedisCache/RedisCache.Test/SessionRecords/Microsoft.Azure.Commands.RedisCache.Test.ScenarioTests.RedisCacheTests/TestSetNonExistingRedisCacheTest.json#L3-L71).
- A subscription that no tenant holds: the response in an [Azure.ResourceManager recording](https://github.com/Azure/azure-sdk-assets/blob/dd685d29e8f61af94e434e37f5d604521e073f15/net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords/SubscriptionCollectionTests/Exists.json#L3-L36).
- A missing `api-version`: the gateway response in an [Azure SDK for Go recording](https://github.com/Azure/azure-sdk-for-go/blob/afe50fd72562cd72673e00aa90a9d191e67e3ab1/sdk/internal/recording/testdata/recordings/TestRecordingSanitizer/TestUriSubscriptionIdSanitizer.json).
- An unsupported `api-version`: the gateway response in an [Azure.ResourceManager recording](https://github.com/Azure/azure-sdk-assets/blob/dd685d29e8f61af94e434e37f5d604521e073f15/net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords/GenericResourceOperationsTests/GetGenericsBadApiVersion%28%29.json), except the list of supported versions.
- Another tenant's subscription: the code that [Azure PowerShell reads](https://github.com/Azure/azure-powershell/blob/e267d09dc4707bcbed12401478a395d983503424/src/Accounts/Accounts/Models/RMProfileClient.cs#L764-L769) when it reads a subscription with a token from the wrong tenant, also listed in [common deployment errors](https://github.com/MicrosoftDocs/azure-docs/blob/64bf7e9e788222ea73b47d37bc49d44c2954c4ce/articles/azure-resource-manager/troubleshooting/common-deployment-errors.md). No Microsoft page or recording shows the status, message or challenge. They follow a response quoted on [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/1055230/logic-app-run-issues).

Azure Double defines the other answers locally: the `common` tenant in the challenge for a subscription that no tenant holds, the message for more than one `api-version`, the list of supported versions, and `InvalidAuthenticationToken` for any other token that fails the check.

## Coverage

The table lists each subscription-read behavior, its status, the source that defines it and the released client that exercised it. ⚠️ marks a behavior that no Microsoft page or recording defines in full. The [subscription tests](../../../crates/azure-double/tests/arm_subscription_get.rs) check each row over HTTP, except the last, which the [audience tests](../../../crates/azure-double/tests/arm_subscription_audience.rs) check.

| Behavior | Status | Source | Released client |
| --- | --- | --- | --- |
| Read a subscription of the token's tenant | Implemented and tested over HTTP. No released client has read a subscription successfully | [Subscriptions - Get](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/get?view=rest-resources-2022-12-01), [subscriptions.json](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json) | None |
| No `Authorization` header: `401 AuthenticationFailed` | Implemented and tested | [Azure CLI extension recording](https://github.com/Azure/azure-cli-extensions/blob/af1f88c2a4bb20c6c9bab422967a15d7805259a5/src/quantum/azext_quantum/tests/latest/recordings/test_submit.yaml#L1256-L1294) | Azure CLI 2.94.1 |
| Expired token: `401 ExpiredAuthenticationToken` | Implemented and tested | [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/e7d919d784bb972e72a18540151882fe266cc47a/src/RedisCache/RedisCache.Test/SessionRecords/Microsoft.Azure.Commands.RedisCache.Test.ScenarioTests.RedisCacheTests/TestSetNonExistingRedisCacheTest.json#L3-L71) | Azure.ResourceManager 1.14.0 |
| A subscription no tenant holds: `404 SubscriptionNotFound` | Implemented and tested | [Azure.ResourceManager recording](https://github.com/Azure/azure-sdk-assets/blob/dd685d29e8f61af94e434e37f5d604521e073f15/net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords/SubscriptionCollectionTests/Exists.json#L3-L36) | Azure.ResourceManager 1.14.0 |
| ⚠️ Another tenant's subscription: `401 InvalidAuthenticationTokenTenant` | Implemented and tested. The code is published; the status, message and challenge follow a quoted response only | [Azure PowerShell RMProfileClient.cs](https://github.com/Azure/azure-powershell/blob/e267d09dc4707bcbed12401478a395d983503424/src/Accounts/Accounts/Models/RMProfileClient.cs#L764-L769), [common deployment errors](https://github.com/MicrosoftDocs/azure-docs/blob/64bf7e9e788222ea73b47d37bc49d44c2954c4ce/articles/azure-resource-manager/troubleshooting/common-deployment-errors.md), [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/1055230/logic-app-run-issues) | None |
| Missing `api-version`: `400 MissingApiVersionParameter` | Implemented and tested | [Azure SDK for Go recording](https://github.com/Azure/azure-sdk-for-go/blob/afe50fd72562cd72673e00aa90a9d191e67e3ab1/sdk/internal/recording/testdata/recordings/TestRecordingSanitizer/TestUriSubscriptionIdSanitizer.json) | None |
| ⚠️ Unsupported `api-version`: `400 InvalidApiVersionParameter` | Implemented and tested. The supported-version list is Azure Double's own | [Azure.ResourceManager recording](https://github.com/Azure/azure-sdk-assets/blob/dd685d29e8f61af94e434e37f5d604521e073f15/net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords/GenericResourceOperationsTests/GetGenericsBadApiVersion%28%29.json) | None |
| ⚠️ More than one `api-version`: `400 InvalidApiVersionParameter` naming every value | Implemented and tested. Azure Double's own rule | None | None |
| ⚠️ The `common` tenant in the challenge for a subscription no tenant holds | Implemented and tested. Azure Double's own rule | None | None |
| ⚠️ Any other token that fails the check: `401 InvalidAuthenticationToken` | Implemented and tested. Azure Double's own rule | None | None |

## Scope and evidence

The [Azure CLI registration command](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/custom.py#L38) and [endpoint mapping](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L254-L290) define the client behavior. The [recorded metadata example](../../client-endpoints.md#how-the-stand-in-answers) supplies the wire format.

The [registration test](../../../tests/acceptance/arm/cloud_registration.py) covers `cloud-registration-offline`. In an Azure Linux 4 container with only the loopback interface and `azure-double` and Azure CLI 2.94.1 on `PATH`, run `python3 tests/acceptance/arm/cloud_registration.py https` or use `http` for plain HTTP. The test checks the request, the local addresses and the selected cloud. After cleanup, it compares the cloud list and saved settings with their original values. The [HTTP tests](../../../crates/azure-double/tests/request.rs) also check routing and version errors.

The [subscription tests](../../../crates/azure-double/tests/arm_subscription_get.rs) compare two subscriptions and check the exact answers for an unknown ID, another tenant's subscription, missing and expired tokens, and a missing, unsupported or repeated version. The [audience tests](../../../crates/azure-double/tests/arm_subscription_audience.rs) exercise both forms of the local address and verify that the listener refuses a token for Microsoft Graph.

Registration covers one of the 33 required Resource Manager scenarios. The other 25 scenarios with fixed expectations cover tenant, subscription, resource group, provider and resource operations, including error responses. Seven required scenarios and one optional scenario have unresolved expectations. Registration alone establishes neither sign-in nor vault access. No Resource Manager scenario counts the subscription read as covered.
