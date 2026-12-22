# Azure Resource Manager

Use the [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) listener to register Azure Double as a cloud with the [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli) to [read a subscription](#read-a-subscription) by ID, to [list subscriptions](#list-subscriptions), to [list tenants](#list-tenants), to [list locations](#list-locations), to [sign in with the Azure CLI](#sign-in-with-the-azure-cli), and to work with [resource groups](#create-and-read-resource-groups). Registration changes the CLI configuration. It does not sign you in or create any resources. With a Resource Manager token, you can also [create, read and delete Key Vault vaults](#key-vault-vaults).

## What it emulates

The listener serves the Azure Resource Manager operations that this page describes, each at the API versions its section gives. An application or the Azure CLI can [list the locations](#list-locations) of a stored subscription at `api-version` `2022-12-01` and read which physical zone each logical availability zone maps to. The table covers that operation.

| Operation | API version | Method and path |
| --- | --- | --- |
| [Subscriptions_ListLocations](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/list-locations?view=rest-resources-2022-12-01) | `2022-12-01` | `GET /subscriptions/{subscriptionId}/locations` |

[Specification operations](#specification-operations) lists the other subscription and tenant operations. [Differences from Azure](#differences-from-azure) covers the location list, and each other section states the limits of its own operations.

## Status labels

Each row's details in [reference.yaml](reference.yaml) say more about its status.

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| tested | Azure Double implements it and a test checks it. |
| tested in-process | Implemented, and tests check it in-process with the real Key Vault provider. |
| not implemented | Azure Double doesn't implement the behavior. |
| not supported | Azure Double answers its own `501` rather than guess Azure's answer. |
| test setting | The client works only with a test-environment setting, outside the code. |
<!-- table:statuses:end -->

## Register a local cloud

In a disposable container with outbound networking disabled, [start Azure Double](../../start-azure-double.md) with the default ports. Open another Bash terminal in the same container. The subshell uses a fresh Azure CLI configuration, restores the previous selection and removes the test cloud.

```bash
(
  set -e
  AZURE_CONFIG_DIR=$(mktemp -d)
  export AZURE_CONFIG_DIR
  export AZURE_CORE_COLLECT_TELEMETRY=false AZURE_CORE_CHECK_VERSION=false
  export AZURE_EXTENSION_USE_DYNAMIC_INSTALL=no
  azure-double certificate export > "$AZURE_CONFIG_DIR/root.pem"
  export REQUESTS_CA_BUNDLE="$AZURE_CONFIG_DIR/root.pem"
  arm=https://localhost:7401
  curl -fsS --cacert "$REQUESTS_CA_BUNDLE" -o /dev/null -w 'Metadata: %{http_code}\n' "$arm/metadata/endpoints?api-version=2022-09-01"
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
https://localhost:7401
```

If you choose a different port, use the address from startup without its final slash. Azure CLI 2.94.1 appends `/metadata/endpoints`; a trailing slash gives it `//metadata/endpoints`, which returns `501`.

The Resource Manager listener speaks HTTPS by default, so the subshell sets `REQUESTS_CA_BUNDLE`, which the Azure CLI reads, to the installation root from `azure-double certificate export`, and passes the same file to `curl` with `--cacert`. No change to the system trust store is necessary. For a listener given `--resource-manager-port`, which speaks plain HTTP, use its `http://` address and leave out the root.

## What the CLI discovers

`GET /metadata/endpoints` needs no token. At `api-version=2022-09-01` it returns one cloud, and at `2019-05-01` a [list of two clouds](#the-list-of-clouds). The `2022-09-01` response contains the cloud name, the running Resource Manager, sign-in authority and [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) addresses, and the cloud profile's Resource Manager audiences. By default, the cloud is `AzureDouble` and the audiences are the public cloud's, `https://management.core.windows.net/` and `https://management.azure.com/`. Under [`--addressing named`](../../start-azure-double.md#choose-the-addressing), Azure Double's own cloud, the name is the name suffix, such as `azure-double.localhost`, and the one audience is `https://management.<suffix>/`. The cloud profile lives in [`azure-double-cloud`](../../../crates/azure-double-cloud/src/lib.rs), so the response, the `az cloud register` command that `azure-double start` prints, and the audiences Resource Manager accepts can't disagree. The [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) suffix appears only when the Key Vault origin is a wildcard, as it is under `--addressing named`. The suffix locates the one vault the instance serves, the name that the Key Vault configuration's [`vaultName`](../key-vault/configure.md) puts in place of the `*`; a request for any other name under the suffix gets `421 Misdirected Request`. The suffix is the wildcard's host and port, for example `vault.azure-double.localhost:7404` for `https://*.vault.azure-double.localhost:7404`. The CLI adds a leading dot.

Azure CLI 2.94.1 keeps the address you pass to `az cloud register` in `endpoints.resourceManager`, without a trailing slash. It copies the first published audience, `https://management.core.windows.net/`, into `endpoints.management` and `endpoints.activeDirectoryResourceId`, the same audience the printed command gives. The response gives the sign-in authority's address with a trailing slash, as `azure-double start` prints it, and the printed command gives it without one. The Azure CLI drops that slash before it signs in ([`_get_authority_url`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/auth/identity.py#L416-L433)), so a cloud registered through discovery and one registered with the printed command sign in at the same authority.

Specify `api-version=2022-09-01` or `api-version=2019-05-01` exactly once. Azure Double returns `400 UnsupportedApiVersion` for a missing, empty, repeated or unsupported version. A `POST` to this path returns `405`. Azure Double defines both errors locally. Look for `route:metadata` in the [request log](../../management.md#request-log).

### The list of clouds

At `api-version=2019-05-01` the response is a list: the cloud, then the same cloud named `AzureStack`, each with the fields of the `2022-09-01` response. The two entries describe the same local cloud and differ only in `name`. The name doesn't mean Azure Double emulates Azure Stack Hub. The Azure CLI's [guide for air-gapped clouds](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/doc/use_cli_in_airgapped_clouds.md#L58-L67) documents `ARM_CLOUD_METADATA_URL` with this version:

```bash
export AZURE_CONFIG_DIR="$PWD/azure-double-cli"
export ARM_CLOUD_METADATA_URL='https://localhost:7401/metadata/endpoints?api-version=2019-05-01'
export SSL_CERT_FILE="$PWD/azure-double-bundle.pem"
az cloud list --output table
az cloud set -n AzureStack
```

`azure-double-bundle.pem` is the [bundle of the public roots and Azure Double's root](../../container-image.md#export-the-root-certificate). The Azure CLI fetches `ARM_CLOUD_METADATA_URL` with Python's default trust, which `SSL_CERT_FILE` sets. With `ARM_CLOUD_METADATA_URL` set, `az cloud list` in a fresh configuration folder shows only the two clouds of the list.

The `AzureStack` name is for the `AzureCLI@2` Azure Pipelines task, which [selects the cloud named by the environment of its service connection](https://github.com/microsoft/azure-pipelines-tasks/blob/75ccefade2d3312d2abd84538a9c867dbdd7d204/Tasks/AzureCLIV2/azureclitask.ts#L448-L451). Sign-in from that task isn't supported or tested, and [#394](https://github.com/Azure/double/issues/394) tracks it.

## Read a subscription

Use [Subscriptions - Get](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/get?view=rest-resources-2022-12-01) to read one [stored subscription](../../management.md#subscriptions). Azure Double verifies the token through the [shared bearer check](../../../crates/azure-double-bearer/src/lib.rs) and looks up the subscription only in the token's tenant. Any valid Resource Manager token for that tenant can read its subscriptions. The read does not check role assignments.

1. [Import a tenant](../../management.md#tenants) with a subscription, a test application and service principals for the application and Resource Manager. For the Resource Manager service principal, include the local address from [cloud metadata](#what-the-cli-discovers) in `servicePrincipalNames`, with and without its final slash. The import returns `200`.
2. Request a token from the [local sign-in authority](../entra/README.md#tokens-and-claims). For the default listener, use the scope `https://localhost:7401/.default`, and save the installation root that the listener's certificate chains to with `azure-double certificate export > root.pem`. The response is JSON that contains `access_token`. Keep that test access token in the Bash variable `token`.
3. Run the following command in the same container. Replace the fictional subscription ID with yours. If you change the address, use it in both the scope and the request.

```bash
arm=https://localhost:7401
subscription=aaaaaaaa-0000-4000-8000-000000000001
printf 'Authorization: Bearer %s\n' "$token" | curl -sS --cacert root.pem -H @- -w '\nHTTP %{http_code}\n' "$arm/subscriptions/$subscription?api-version=2022-12-01"
```

For the fictional subscription **First**, the response includes the tenant ID and the default state:

```console
{"displayName":"First","id":"/subscriptions/aaaaaaaa-0000-4000-8000-000000000001","state":"Enabled","subscriptionId":"aaaaaaaa-0000-4000-8000-000000000001","tenantId":"11111111-1111-4111-8111-111111111111"}
HTTP 200
```

The read accepts three `api-version` values. The Azure CLI sends `2022-12-01`. Azure PowerShell's Az.Accounts sends `2021-01-01`, and [falls back](https://github.com/Azure/azure-powershell/blob/72e3acf6099f25fe888724e134331d661a79633a/src/Accounts/Accounts/Models/SubscriptionClientProxy.cs) to `2016-06-01` when Resource Manager refuses that version. Each version answers in the `Subscription` shape of its own REST specification. The [2021-01-01 shape](https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2021-01-01/subscriptions.json) has the same properties as the [2022-12-01 shape](https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json). The [2016-06-01 shape](https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2016-06-01/subscriptions.json) has no `tenantId`, `managedByTenants` or `tags`, so a read at that version leaves them out.

The accepted audiences are the cloud profile's published audiences, `https://management.core.windows.net/` and `https://management.azure.com/`, and the local Resource Manager address, each with or without a final slash. Azure Double uses the public addresses only as token identifiers. Send requests to the local address.

<!-- table:read-a-subscription:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A subscription in the token's tenant | `200` with the stored subscription; fewer properties at `2016-06-01`. | [Details](reference.yaml#L35) |
| A subscription that no tenant holds | `404 SubscriptionNotFound`. | [Details](reference.yaml#L38) |
| A subscription of another tenant | `401 InvalidAuthenticationTokenTenant`, naming both issuers. | [Details](reference.yaml#L41) |
| No `Authorization` header | `401 AuthenticationFailed`. | [Details](reference.yaml#L44) |
| A token past its `exp` on the service clock | `401 ExpiredAuthenticationToken`, with both times. | [Details](reference.yaml#L47) |
| Any other token that fails the check | `401 InvalidAuthenticationToken`. | [Details](reference.yaml#L50) |
| A missing `api-version` | `400 MissingApiVersionParameter`. | [Details](reference.yaml#L53) |
| An `api-version` other than `2022-12-01`, `2021-01-01` or `2016-06-01` | `400 InvalidApiVersionParameter`, listing the supported versions. | [Details](reference.yaml#L56) |
| More than one `api-version`, with or without a value | `400 InvalidApiVersionParameter`, naming every value sent. | [Details](reference.yaml#L59) |
<!-- table:read-a-subscription:end -->

Each error in the table carries `x-ms-failure-cause: gateway`. On a `401`, the `Bearer` challenge includes an `authorization_uri` for the local authority and the subscription's tenant, or `common` for an unknown subscription. Look for `route:subscription` in the [request log](../../management.md#request-log).

These answers follow published Azure responses:

- No `Authorization` header: the response to a subscription read in an [Azure CLI extension recording](https://github.com/Azure/azure-cli-extensions/blob/af1f88c2a4bb20c6c9bab422967a15d7805259a5/src/quantum/azext_quantum/tests/latest/recordings/test_submit.yaml#L1256-L1294).
- An expired token: the gateway response in an [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/e7d919d784bb972e72a18540151882fe266cc47a/src/RedisCache/RedisCache.Test/SessionRecords/Microsoft.Azure.Commands.RedisCache.Test.ScenarioTests.RedisCacheTests/TestSetNonExistingRedisCacheTest.json#L3-L71).
- A subscription that no tenant holds: the response in an [Azure.ResourceManager recording](https://github.com/Azure/azure-sdk-assets/blob/dd685d29e8f61af94e434e37f5d604521e073f15/net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords/SubscriptionCollectionTests/Exists.json#L3-L36).
- A missing `api-version`: the gateway response in an [Azure SDK for Go recording](https://github.com/Azure/azure-sdk-for-go/blob/afe50fd72562cd72673e00aa90a9d191e67e3ab1/sdk/internal/recording/testdata/recordings/TestRecordingSanitizer/TestUriSubscriptionIdSanitizer.json).
- An unsupported `api-version`: the gateway response in an [Azure.ResourceManager recording](https://github.com/Azure/azure-sdk-assets/blob/dd685d29e8f61af94e434e37f5d604521e073f15/net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords/GenericResourceOperationsTests/GetGenericsBadApiVersion%28%29.json), except the list of supported versions.
- Another tenant's subscription: the code that [Azure PowerShell reads](https://github.com/Azure/azure-powershell/blob/e267d09dc4707bcbed12401478a395d983503424/src/Accounts/Accounts/Models/RMProfileClient.cs#L764-L769) when it reads a subscription with a token from the wrong tenant, also listed in [common deployment errors](https://github.com/MicrosoftDocs/azure-docs/blob/64bf7e9e788222ea73b47d37bc49d44c2954c4ce/articles/azure-resource-manager/troubleshooting/common-deployment-errors.md). No Microsoft page or recording shows the status, message or challenge. They follow a response quoted on [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/1055230/logic-app-run-issues).

Azure Double defines the other answers locally: the `common` tenant in the challenge for a subscription that no tenant holds, the message for more than one `api-version`, the list of supported versions, and `InvalidAuthenticationToken` for any other token that fails the check.

## List subscriptions

Use [Subscriptions - List](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/list?view=rest-resources-2022-12-01) to list the [stored subscriptions](../../management.md#subscriptions) of the token's tenant. The Azure CLI calls it when it signs in. It takes the same token and `api-version` as [Read a subscription](#read-a-subscription), and uses the read's token and version checks. Each list challenge names `common`, because the request names no subscription, and the list never answers `InvalidAuthenticationTokenTenant` or `SubscriptionNotFound`. Another method on `/subscriptions`, such as `POST`, gets `405`. Look for `route:subscriptions` in the [request log](../../management.md#request-log).

With the token from [Read a subscription](#read-a-subscription), run:

```bash
arm=https://localhost:7401
printf 'Authorization: Bearer %s\n' "$token" | curl -sS --cacert root.pem -H @- -w '\nHTTP %{http_code}\n' "$arm/subscriptions?api-version=2022-12-01"
```

The answer lists each subscription in the shape [Read a subscription](#read-a-subscription) returns for the same `api-version`, in one page:

```console
{"value":[{"displayName":"First","id":"/subscriptions/aaaaaaaa-0000-4000-8000-000000000001","state":"Enabled","subscriptionId":"aaaaaaaa-0000-4000-8000-000000000001","tenantId":"11111111-1111-4111-8111-111111111111"}]}
HTTP 200
```

<!-- table:list-subscriptions:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A token for a tenant with subscriptions | `200` with the tenant's subscriptions and no `nextLink`. | [Details](reference.yaml#L65) |
| A token for a tenant without subscriptions | `200` with an empty `value`. | [Details](reference.yaml#L68) |
| No `Authorization` header, or a token that fails the check | The subscription read's `401` answers, challenging for `common`. | [Details](reference.yaml#L71) |
| A missing, unsupported or repeated `api-version` | The subscription read's `400` answers. | [Details](reference.yaml#L74) |
<!-- table:list-subscriptions:end -->

The shape follows the [REST specification](https://github.com/Azure/azure-rest-api-specs/blob/da3bbe59ba9d7c03f07679671bbdf2112a86abf0/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L127-L160), where `SubscriptionListResult` requires `value` and makes `nextLink` optional. The [Azure REST API reference](https://learn.microsoft.com/en-us/rest/api/azure/) says a response without `nextLink` is complete. The [Azure CLI](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L899-L907) iterates every page through [azure-mgmt-resource 24.0.0](https://github.com/Azure/azure-sdk-for-python/blob/c21406d6ab40bfbf81e16ed3699c2dfb73002422/sdk/resources/azure-mgmt-resource/azure/mgmt/resource/subscriptions/v2022_12_01/operations/_operations.py#L455-L526), and with `--allow-no-subscriptions` it signs in to a tenant without subscriptions as [`N/A(tenant level account)`](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L218-L233). No Microsoft page says which tenant's subscriptions the list returns, beyond "Gets all subscriptions for a tenant." Azure Double returns those of the token's tenant, as the [Azure CLI's comment](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L29) assumes, and doesn't check role assignments. The [2021-01-01](https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2021-01-01/subscriptions.json#L532-L550) and [2016-06-01](https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2016-06-01/subscriptions.json#L373-L391) specifications mark `nextLink` as required, but give no value for the last page, and their paging still ends at a page without `nextLink`. Azure Double leaves it out at every version.

## List tenants

Use [Tenants - List](https://learn.microsoft.com/en-us/rest/api/resources/tenants/list?view=rest-resources-2022-12-01) to list the token's tenant. Azure PowerShell's Az.Accounts calls it for `Get-AzTenant`, and when it signs in without a tenant. It takes the same token and `api-version` as [Read a subscription](#read-a-subscription), and uses the read's token and version checks. Each challenge names `common`, because the request names no tenant. Another method on `/tenants`, such as `POST`, gets `405`. Look for `route:tenants` in the [request log](../../management.md#request-log).

With the token from [Read a subscription](#read-a-subscription), run:

```bash
arm=http://localhost:7401
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -w '\nHTTP %{http_code}\n' "$arm/tenants?api-version=2022-12-01"
```

The answer lists the token's tenant in one page. For a tenant imported with this `organization`:

```json
{"id": "11111111-1111-4111-8111-111111111111", "displayName": "Contoso", "countryLetterCode": "US", "verifiedDomains": [{"name": "contoso.example", "isDefault": true, "isInitial": true}]}
```

the answer is:

```console
{"value":[{"countryCode":"US","defaultDomain":"contoso.example","displayName":"Contoso","domains":["contoso.example"],"id":"/tenants/11111111-1111-4111-8111-111111111111","tenantCategory":"Home","tenantId":"11111111-1111-4111-8111-111111111111"}]}
HTTP 200
```

<!-- table:list-tenants:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A token for a tenant, at `2022-12-01` or `2021-01-01` | `200` with the token's tenant and its stored organization properties. | [Details](reference.yaml#L80) |
| A token for a tenant, at `2016-06-01` | `200` with the token's tenant, with only `id` and `tenantId`. | [Details](reference.yaml#L83) |
| No `Authorization` header, or a token that fails the check | The subscription read's `401` answers, challenging for `common`. | [Details](reference.yaml#L86) |
| A missing, unsupported or repeated `api-version` | The subscription read's `400` answers. | [Details](reference.yaml#L89) |
<!-- table:list-tenants:end -->

The shape follows the [2022-12-01 REST specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L994-L1014), where `TenantListResult` requires `value` and makes `nextLink` optional, and [`TenantIdDescription`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L935-L993) has the properties above and `tenantBrandingLogoUrl`. The [2021-01-01 model](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2021-01-01/subscriptions.json#L551-L637) has the same properties. The [2016-06-01 model](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2016-06-01/subscriptions.json#L392-L425) has only `id` and `tenantId`. Both older models mark `nextLink` as required but give no value for the last page, so Azure Double leaves it out at every version, as for [List subscriptions](#list-subscriptions).

Az.Accounts 5.5.4 [tries `2021-01-01` first](https://github.com/Azure/azure-powershell/blob/6d6a4463a56dab0a0774a8c9b3508fa179977468/src/Accounts/Accounts/Models/SubscriptionClientProxy.cs#L66-L67) and [falls back to `2016-06-01`](https://github.com/Azure/azure-powershell/blob/6d6a4463a56dab0a0774a8c9b3508fa179977468/src/Accounts/Accounts/Models/SubscriptionClientProxy.cs#L127) only on `InvalidApiVersionParameter`. It lists tenants through that fallback for [`Get-AzTenant`](https://github.com/Azure/azure-powershell/blob/6d6a4463a56dab0a0774a8c9b3508fa179977468/src/Accounts/Accounts/Models/RMProfileClient.cs#L471-L477) and for a [sign-in without a tenant](https://github.com/Azure/azure-powershell/blob/6d6a4463a56dab0a0774a8c9b3508fa179977468/src/Accounts/Accounts/Models/RMProfileClient.cs#L279). The Azure CLI 2.94.1 [sends `2022-12-01`](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/profiles/_shared.py#L179), and [lists tenants](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L829) only when `az login` [names no tenant](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L213-L216). A service principal sign-in always names one.

Azure lists every tenant the account is authorized for: the [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L294-L300) says "Gets the tenants for your account", and [`Get-AzTenant`](https://learn.microsoft.com/en-us/powershell/module/az.accounts/get-aztenant) "gets tenants authorized for the current user". The [example](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/examples/GetTenants.json) also shows tenants in the `ProjectedBy` and `ManagedBy` categories, which the [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L905-L934) lists without defining. Azure Double lists only the token's tenant, always as `Home`. It doesn't give `tenantBrandingLogoUrl`, or a value the stored organization doesn't hold.

## List locations

Use [Subscriptions - List Locations](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/list-locations?view=rest-resources-2022-12-01) to list the [Azure regions](https://learn.microsoft.com/en-us/azure/reliability/regions-list) of a stored subscription and to map its logical [availability zones](https://learn.microsoft.com/en-us/azure/reliability/availability-zones-overview) to physical zones. The Azure CLI calls it for [`az account list-locations`](https://learn.microsoft.com/en-us/cli/azure/account?view=azure-cli-latest#az-account-list-locations). It takes the same token as [Read a subscription](#read-a-subscription), and only `api-version` `2022-12-01`. Look for `route:locations` in the [request log](../../management.md#request-log).

With the token from [Read a subscription](#read-a-subscription), run:

```bash
arm=https://localhost:7401
subscription=aaaaaaaa-0000-4000-8000-000000000001
printf 'Authorization: Bearer %s\n' "$token" | curl -sS --cacert root.pem -H @- "$arm/subscriptions/$subscription/locations?api-version=2022-12-01"
```

The answer lists every region in one page. This is its entry for `eastus`, with line breaks added:

```json
{
  "id": "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/locations/eastus",
  "name": "eastus",
  "type": "Region",
  "displayName": "East US",
  "regionalDisplayName": "(US) East US",
  "metadata": {
    "geography": "United States",
    "geographyGroup": "US",
    "latitude": "37.3719",
    "longitude": "-79.8164",
    "physicalLocation": "Virginia",
    "regionCategory": "Recommended",
    "regionType": "Physical",
    "pairedRegion": [
      {"name": "westus", "id": "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/locations/westus"}
    ]
  },
  "availabilityZoneMappings": [
    {"logicalZone": "1", "physicalZone": "eastus-az2"},
    {"logicalZone": "2", "physicalZone": "eastus-az3"},
    {"logicalZone": "3", "physicalZone": "eastus-az1"}
  ]
}
```

<!-- table:list-locations:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A subscription in the token's tenant | `200` with every public region and no `nextLink`. | [Details](reference.yaml#L95) |
| A region with availability zones | `availabilityZoneMappings`, with one entry for each zone. | [Details](reference.yaml#L98) |
| A region without availability zones | No `availabilityZoneMappings` property. | [Details](reference.yaml#L101) |
| `includeExtendedLocations`, with any value | The same answer as without it. | [Details](reference.yaml#L104) |
| A subscription outside the tenant, or a refused token | The subscription read's `404` and `401` answers. | [Details](reference.yaml#L107) |
| A missing or repeated `api-version` | The subscription read's `400` answers. | [Details](reference.yaml#L110) |
| An `api-version` other than `2022-12-01` | `400 InvalidApiVersionParameter`, listing `2022-12-01`. | [Details](reference.yaml#L113) |
<!-- table:list-locations:end -->

Every subscription gets the same regions, names and metadata, from [public-locations.json](../../../crates/azure-double-arm/src/public-locations.json). The file holds the public regions of an answer recorded from Azure. It leaves out logical regions such as `global`, and staging and early-access regions such as `eastus2euap`.

A subscription uses one zone order in every region, and keeps it across restarts and in any tenant. To find it, read the subscription ID as a 128-bit hexadecimal number and take the remainder after division by six:

| Remainder | Physical zones of logical zones 1, 2 and 3 |
| --- | --- |
| 0 | `az1`, `az2`, `az3` |
| 1 | `az1`, `az3`, `az2` |
| 2 | `az2`, `az1`, `az3` |
| 3 | `az2`, `az3`, `az1` |
| 4 | `az3`, `az1`, `az2` |
| 5 | `az3`, `az2`, `az1` |

To test an application against two different orders, use two subscription IDs that differ by one in the last digit, such as `aaaaaaaa-0000-4000-8000-000000000001` and `aaaaaaaa-0000-4000-8000-000000000002`. Two subscriptions can share an order, because three zones have only six. In `eastus2`, logical zone 4 is always `eastus2-az5`. Azure assigns the order when it creates a subscription and publishes no rule for it, so the order here doesn't predict the order of a subscription in Azure.

The fields follow the [REST specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L201-L245) and an [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/appservice/tests/latest/recordings/test_functionapp_cors.yaml). Other parts of the answer have weaker evidence or a limit:

- Refusals: the specification gives this operation only a default error. Azure Double answers as [Read a subscription](#read-a-subscription) does.
- API versions: the [Azure CLI](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/aaz/latest/account/_list_locations.py#L70-L120) and the [Azure SDK for Python](https://github.com/Azure/azure-sdk-for-python/blob/2f5abd5a91e8d924f1085c2b69d5301399df4268/sdk/resources/azure-mgmt-resource-subscriptions/azure/mgmt/resource/subscriptions/operations/_operations.py#L66-L93) both send `2022-12-01`. By [Support only proven behavior](../../design/principles.md#p3-support-only-proven-behavior), Azure Double refuses every other version.
- Extended locations: Azure can add `EdgeZone` entries when a request sends `includeExtendedLocations=true`, and one [recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/storage/tests/latest/recordings/test_list_locations.yaml) adds 26. Azure Double accepts the parameter and returns no `EdgeZone` entry. In that recording, the `Region` entries are the same with and without the parameter.
- Preview regions: the list includes `southeastasia3` and leaves out `saudiarabiaeast`, as the newest recording does. The [regions page](https://learn.microsoft.com/en-us/azure/reliability/regions-list) marks both as preview, and no source settles whether they count as public.
- Region pairs: `swedencentral` and `taiwannorth` have an empty `pairedRegion`. The regions page names their pairs, `swedensouth` and `taiwannorthwest`, without listing them as regions.

## Sign in with the Azure CLI

The Azure CLI lists subscriptions when it signs in, so `az login` works against Azure Double once a tenant holds a subscription. These steps use Azure CLI 2.94.1 and HTTPS listeners, such as those of the [container image](../../container-image.md).

1. [Import a tenant](../../management.md#tenants) with an application that has a password credential and service principals for the application and Resource Manager, as in the [build guide's seed](../../building.md), plus a [subscription](../../management.md#subscriptions). `azure-double init` writes such a tenant, as [Create a seed for the Azure CLI](../../cli.md#create-a-seed-for-the-azure-cli) describes.
2. Give the Azure CLI its own profile folder, a bundle of the public roots and Azure Double's root, as in [Export the root certificate](../../container-image.md#export-the-root-certificate), and turn off instance discovery. [MSAL 1.39.0's instance discovery](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/authority.py#L157-L175) asks the public sign-in service about any authority it doesn't know, and the Azure CLI has no setting that points it at the authority's own discovery address. The [Azure CLI reads `core.instance_discovery`](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L983-L991) as an on/off switch, which `AZURE_CORE_INSTANCE_DISCOVERY` sets. **Turning instance discovery off also turns off authority validation**: the Azure CLI then signs in at the authority it's given without checking it. The setting stays in the test environment, outside the application's code, so [Work with the clients customers ship](../../design/principles.md#p4-work-with-the-clients-customers-ship) accepts it; [#389](https://github.com/Azure/double/issues/389) reviews that decision, and [Instance discovery](../entra/README.md#instance-discovery) explains it.

   ```bash
   export AZURE_CONFIG_DIR="$PWD/azure-double-cli" REQUESTS_CA_BUNDLE="$PWD/azure-double-bundle.pem" AZURE_CORE_INSTANCE_DISCOVERY=false
   ```

3. Register the cloud with the command that `azure-double start` prints, select it, sign in as the application, and list the subscriptions. Replace the fictional IDs and password with your tenant's.

   ```bash
   az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery
   az cloud set --name AzureDouble
   az login --service-principal --username f89f4970-a34c-4772-b37d-6d3a55269bdc --password not-a-real-secret --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941 --output table
   az account list --output table
   ```

`az account list` shows the tenant's subscriptions:

```console
Name          CloudName    SubscriptionId                        TenantId                              State    IsDefault
------------  -----------  ------------------------------------  ------------------------------------  -------  -----------
Contoso Test  AzureDouble  f0c2d8a4-6c1e-4a52-9a43-2a4b0d1c7e01  975b7a10-c962-476d-89ce-5bbafa8c8941  Enabled  True
```

For a tenant without subscriptions, add `--allow-no-subscriptions` to `az login`. The separate `AZURE_CONFIG_DIR` keeps your own Azure CLI profile unchanged. Remove that folder to forget the sign-in.

## Create and read resource groups

Use [Resource Groups - Create Or Update](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/create-or-update?view=rest-resources-2024-11-01), [Resource Groups - Get](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/get?view=rest-resources-2024-11-01) and [Resource Groups - Check Existence](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/check-existence?view=rest-resources-2024-11-01) at `api-version=2024-11-01`, the version Azure CLI 2.94.1 sends, on `/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}`. The groups live in memory for the life of the instance, so a restart starts with none. The [resource-group code](../../../crates/azure-double-arm/src/resource_groups.rs) checks each request in this order, and the first check that fails answers it:

1. The `api-version`: a repeated, bare or other version than `2024-11-01` gets Azure Double's `501`, before any other check.
2. The bearer token, checked as the [subscription read](#read-a-subscription) checks it. A missing token, an expired token or another tenant's subscription gets the `401` answer the subscription read sends. For group paths that answer is inferred and unverified: no recording shows a `401` on a group path, and Azure Double applies the same check because Resource Manager [authenticates each request before it forwards it](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview#consistent-management-layer), whatever the path. A token refusal with no published answer for this path gets `501` and never reaches the authorization point.
3. When the token check and the `api-version` check both fail, `501` wins: a refused token together with a missing `api-version` gets Azure Double's `501`, not a `401` or a `400`, because no published response shows which error comes first.
4. The [authorization point](../../providers.md#ask-the-authorization-point) decides on `Microsoft.Resources/subscriptions/resourceGroups/write` or, for a read or a check, `/read` on the group. The standard authorizer keeps the token check's verdict and checks no Azure role assignments.
5. A missing `api-version` gets `400 MissingApiVersionParameter`.
6. A subscription the caller's tenant doesn't hold gets `404 SubscriptionNotFound`.
7. The subscription's state: a write to a `Disabled` subscription gets `409 ReadOnlyDisabledSubscription`.

With a token from the [subscription read](#read-a-subscription) steps, create a group and read it. Set `subscription` to the ID of a subscription you imported:

```bash
arm=http://localhost:7401
subscription=aaaaaaaa-0000-4000-8000-000000000001
group="$arm/subscriptions/$subscription/resourcegroups/demo?api-version=2024-11-01"
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -H 'Content-Type: application/json' -X PUT -d '{"location":"westus","tags":{"env":"test"}}' -w '\nHTTP %{http_code}\n' "$group"
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -w '\nHTTP %{http_code}\n' "$group"
```

The create returns `201` and the group; the read returns `200` and the same group:

```console
{"id":"/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/demo","location":"westus","name":"demo","properties":{"provisioningState":"Succeeded"},"tags":{"env":"test"},"type":"Microsoft.Resources/resourceGroups"}
HTTP 201
```

A create of the same group in another location returns `409`, and the group keeps its location:

```bash
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -H 'Content-Type: application/json' -X PUT -d '{"location":"westindia"}' -w '\nHTTP %{http_code}\n' "$group"
```

```console
{"error":{"code":"InvalidResourceGroupLocation","message":"Invalid resource group location 'westindia'. The Resource group already exists in location 'westus'."}}
HTTP 409
```

Check whether the group exists, and whether a group that was never created does. `HEAD` answers carry no body, so the commands print only the status:

```bash
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -I -o /dev/null -w 'HTTP %{http_code}\n' "$group"
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -I -o /dev/null -w 'HTTP %{http_code}\n' "${group/demo/missing}"
```

```console
HTTP 204
HTTP 404
```

<!-- table:create-and-read-resource-groups:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A create of a new group | `201` with the new group. | [Details](reference.yaml#L119) |
| A create of an existing group in its location | `200`; the sent `tags` and `managedBy` replace the stored ones. | [Details](reference.yaml#L122) |
| A create of an existing group in another location | `409 InvalidResourceGroupLocation`; the group is unchanged. | [Details](reference.yaml#L125) |
| A read of a group | `200` with the group, under its name in any letter case. | [Details](reference.yaml#L128) |
| A read of a missing group | `404 ResourceGroupNotFound`. | [Details](reference.yaml#L131) |
| A `HEAD` of a group, under its name in any letter case | `204` without a body. | [Details](reference.yaml#L134) |
| A `HEAD` of a missing group | `404` without a body. | [Details](reference.yaml#L137) |
| A write to a `Disabled` subscription | `409 ReadOnlyDisabledSubscription`; nothing is written. | [Details](reference.yaml#L140) |
| A missing token, an expired token or another tenant's subscription | The subscription read's `401` answers; inferred for group paths. | [Details](reference.yaml#L143) |
| A subscription no tenant holds | `404 SubscriptionNotFound`. | [Details](reference.yaml#L146) |
| A missing `api-version` | `400 MissingApiVersionParameter`. | [Details](reference.yaml#L149) |
| A refused token and a missing `api-version` together | Azure Double's `501`. | [Details](reference.yaml#L152) |
<!-- table:create-and-read-resource-groups:end -->

Azure Double returns its own `501 NotImplemented`, whose message names the case, for any request no published Azure response covers: an `api-version` other than `2024-11-01`, a repeated or bare one, a location other than `westus` and `westindia`, a name outside 1 to 90 ASCII letters, digits, `_`, `-`, `.`, `(` and `)` or ending in `.`, a body that isn't a group, an update that omits a stored `tags` or `managedBy`, a name or location in other letter case than the stored group's, a write to a `Warned` subscription, any request to a `Deleted` one, a request whose token and `api-version` both fail, and a token refusal for a subscription no tenant holds. `PATCH` of a group returns `405`. A `HEAD` answer never has a body: a refused or unsupported `HEAD` keeps its status and headers. A `GET` of the same group shows the group's state, and doesn't reproduce the `HEAD` error: during a delete, for example, `HEAD` returns `501` while `GET` returns `200` with `provisioningState` `Deleting`. Look for `route:group-create`, `route:group-get` and `route:group-check` in the [request log](../../management.md#request-log). A created group appears in the [Activity Log](../../providers/monitor/README.md) as `Microsoft.Resources/subscriptions/resourceGroups/write`.

A refusal from a custom authorizer keeps the status, headers and body the authorizer wrote. The request log records the route and the status but not the decision, so a refusal whose body differs from the answers in the table came from the authorizer.

### List resource groups

[Resource Groups - List](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/list?view=rest-resources-2024-11-01) on `/subscriptions/{subscriptionId}/resourcegroups` returns `200` with `value`, the subscription's groups sorted by name. The order is Azure Double's own: the specification defines none. It asks the authorization point for `Microsoft.Resources/subscriptions/resourceGroups/read` at the subscription's scope. `az group list --tag` sends one of two `$filter` forms, and Azure Double reads only those:

<!-- table:list-resource-groups:start -->
| `$filter` | Summary | Details |
| --- | --- | --- |
| `tagname eq '<name>'` | Groups with a tag of that name, in any letter case. | [Details](reference.yaml#L158) |
| `tagname eq '<name>' and tagvalue eq '<value>'` | Groups with that tag name and exactly that value. | [Details](reference.yaml#L161) |
<!-- table:list-resource-groups:end -->

The property names may also be spelled `tagName` and `tagValue`. Each literal is read to its closing quote, so a value may contain ` and `. A `$filter` in another form, an empty, bare or repeated `$filter`, a literal with a quote in it, an empty tag name or tag value, a percent-encoded field name and `$skiptoken` get Azure Double's `501`. Look for `route:group-list` in the request log.

`$top` sets the page size, as an [azure-sdk-for-python recording](https://github.com/Azure/azure-sdk-for-python/blob/fd43b8ff67354faf9173ea31576d249e9a40403a/sdk/resources/azure-mgmt-resource/tests/recordings/test_mgmt_resource.test_resource_groups.yaml#L224-L227) shows for `$top=2`. The [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2024-11-01/resources.json#L855-L861) defines `$top` as `int32`. Azure Double accepts values from 1 to 2147483647. A page with more groups after it has a `nextLink`: the request's address with its `api-version`, `$filter` and `$top`, and a `continuation` cursor that names the last group returned. Follow the link as it is. The next page starts after that group in name order, so a group created between pages before the cursor doesn't repeat a group already returned. The cursor is Azure Double's own, because the value Azure returns in its `$skiptoken` is opaque: the last group's name as lowercase hexadecimal UTF-8. Azure Double doesn't sign it, so a well-formed cursor that names a valid group is honored whoever made it, and the page starts after that name. A `$top` outside 1 to 2147483647, more than one `$top`, more than one `continuation`, and a `continuation` that isn't lowercase hexadecimal spelling a valid group name in UTF-8 get Azure Double's `501`.

```bash
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -w '\nHTTP %{http_code}\n' "$arm/subscriptions/$subscription/resourcegroups?api-version=2024-11-01&\$filter=tagname%20eq%20%27env%27%20and%20tagvalue%20eq%20%27test%27"
```

### Delete resource groups

[Resource Groups - Delete](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/delete?view=rest-resources-2024-11-01) on the group's path asks the authorization point for `Microsoft.Resources/subscriptions/resourceGroups/delete` on the group. It returns `202` with an empty body and a `Location` header, a link to `/subscriptions/{subscriptionId}/operationresults/{operationId}?api-version=2024-11-01` on the same host, and no `Retry-After`, as in the [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml#L20-L51). The operation ID comes from the shared randomness source, with a seed the provider draws when it starts. No command sets that seed, so operation IDs differ from one instance to the next.

The delete finishes 10 seconds after it starts on the instance's [service clock](../../management.md), whether or not anyone polls, and it waits for no other request: a write into the group that is still in progress doesn't hold it back. A finished delete stays finished: moving the clock back before its end doesn't bring the group back or make its poll `202` again, as [scheduled evaluations](../../design/ambient-conditions.md#scheduled-evaluations) require. Azure's own delay varies: in the recording the delete still ran 1 second in and had finished 16 seconds in, so 10 seconds is Azure Double's own value. Setting the clock with `azure-double time set --instant <UTC>` to an instant at or after the delete's end finishes the delete at once: the next request that reaches the group, a resource in it, or the operation link settles it, with the rule below. Until then:

<!-- table:delete-resource-groups:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A `GET` of the operation link | `202` with the same `Location`, returned unchanged. | [Details](reference.yaml#L167) |
| A read of the group | `200` with `provisioningState` `Deleting`. | [Details](reference.yaml#L170) |
| A create of the group | `409 ResourceGroupBeingDeleted`. | [Details](reference.yaml#L173) |
| A `PUT` of a resource in the group, for any provider, such as a [Key Vault vault](#key-vault-vaults) | `409 ResourceGroupBeingDeleted` before the provider writes anything. | [Details](reference.yaml#L176) |
<!-- table:delete-resource-groups:end -->

From then on, the operation link returns `200` with an empty body, and a read or check of the group returns `404`, as the [recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml#L69-L190) shows. A create makes the group again.

The resource check runs again when the delete finishes. A resource whose `PUT` passed its authorization point before the delete started can still commit while the delete runs. The first request that reaches the group, a resource in it, or the operation link at or after the delete's end settles the delete, whichever request that is, a poll or a write alike, and every request applies the same rule: the holdings at the end decide. A resource counts as a holding when a write has published it and confirmed it, and the group heard so before the end, from that write or from a later write of the same resource, as below. If a provider holds one in the group at that moment, the delete doesn't succeed: the operation link returns the same `501` as a delete of a group that holds resources, and the group stays as it was before the delete, with `provisioningState` `Succeeded`. Otherwise the group is gone. The outcome is recorded with one compare-and-swap on the group's entry, and the operation link copies it from there. Later requests read that record, so moving the clock back or deleting the resource doesn't change it. Delete the resources, then delete the group again.

A provider publishes a resource in a group through the instance's resource index, which asks the group before the publish, after it, and once more after it marks the resource confirmed. Before the publish, a write into a group whose delete is in progress gets the same `409 ResourceGroupBeingDeleted`, and a write into a group whose delete finished gets `404 ResourceGroupNotFound` with `x-ms-failure-cause: gateway`, as a Key Vault vault `PUT` into a missing group does at `api-version=2026-05-15` in an [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/7681758b0a36f14c54aea2d38cab813304b04923/src/KeyVault/KeyVault.Test/SessionRecords/Microsoft.Azure.Commands.KeyVault.Test.ScenarioTests.KeyVaultManagementTests/TestCreateNewVault.json#L2170-L2240), and nothing is published. A group that admits the write ties the resource to its incarnation: each create of a group that doesn't exist is a new incarnation, never reused, even under the same name. A write admitted under a group that has since been deleted is refused with `404`, and its resource is never readable, even if a group with the same name exists now. When a write in the group created again has already published the same resource, the earlier write is refused before it writes anything, so it can't replace that resource or take it back. The group notes a write on its entry when the write asks after the publish, and removes the note when the write asks after it marks the resource confirmed. A delete whose end comes while the group still notes a write doesn't count that write's resource, even if the write has already marked it confirmed: the group is gone, and the write gets the `404` at its next question. The end can come before the write's question after the publish, between that question and the mark, or between the mark and the last question, and the outcome is the same in each case whether a poll or the write's own question sees the end first. A write that marked its resource confirmed and whose last question comes before the delete's end makes the resource a holding, and the delete keeps the group.

Two writes of the same resource can overlap. A write that replaces a resource of the same incarnation that a write has already marked confirmed keeps that write's admission, and asks the group under it, confirmed: its first question removes the group's note of the write that marked the resource, so the resource is a holding, and readable, from then on, even while that write still waits to ask its last question. The replacing write chooses from the resource it replaces alone, which its compare-and-swap checks, and never from the group's notes, so nothing the group records between the choice and the write can change it. A write that replaces a resource that no write has marked confirmed asks under its own number. The replaced write can't mark the resource any more, so the resource is a holding only if the replacing write's last question comes before the end, even though the replaced write still returns its success. A refused write takes back only the version it wrote, so a newer write of the same resource stays. A resource is readable only once a write confirmed it and the group heard so, from that write or from a write that kept its admission, and while the incarnation that admitted it lives, so no resource reads `200` and later `404` because of a delete that succeeded, and a delete that succeeded never leaves a readable resource behind.

A resource ID names its group by the `resourceGroups` segment as the request sent it. Resource Manager decodes it and compares it without regard to ASCII case in every check, so a vault created under `Demo%2DGroup` is in the group `demo-group`: it is admitted against that group, and it keeps that group from being deleted.

The `PUT` refusal is decided at the [gate](../../providers.md#ask-the-authorization-point) that every provider's call goes through, after the authorization point allows the request, so a caller that the authorization point refuses gets its refusal instead. A `PATCH` or `DELETE` of a resource in the group isn't refused. Neither can make a new resource, so neither can leave one in the deleted group.

The [specification's delete](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/delete?view=rest-resources-2024-11-01) also deletes every resource in the group. Azure Double doesn't delete a group's resources, so a delete of a group that holds a resource that any provider reports, such as a [Key Vault vault](#key-vault-vaults), gets Azure Double's `501`, whose message says to delete the resources first. The group and its resources stay as they were, and the delete uses no operation ID. Delete the resources, then delete the group.

A delete of a missing group, a delete with the specification's optional `forceDeletionTypes` parameter, a second delete while one runs, a `HEAD` of a group being deleted, a list while a group in the subscription is being deleted, and a poll of an operation the subscription didn't start get Azure Double's `501`. The poll asks for `Microsoft.Resources/subscriptions/operationresults/read` at the subscription's scope. A deleted group and its operation stay in memory, as entries that read as gone, until the instance stops. The Activity Log leaves out `202 Accepted` answers, so a group delete isn't an Activity Log event. Look for `route:group-delete` and `route:group-operation` in the request log.

Delete the group from the [create steps](#create-and-read-resource-groups), keep the operation link, and poll it:

```bash
operation=$(printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -X DELETE -D - -o /dev/null "$group" | tr -d '\r' | sed -n 's/^[Ll]ocation: //p')
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -o /dev/null -w 'HTTP %{http_code}\n' "$operation"
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -H 'Content-Type: application/json' -X PUT -d '{"location":"westus"}' -w '\nHTTP %{http_code}\n' "$group"
```

```console
HTTP 202
{"error":{"code":"ResourceGroupBeingDeleted","message":"The resource group 'demo' is in deprovisioning state and cannot perform this operation."}}
HTTP 409
```

Move the service clock past the delay, then poll and read the group again:

```bash
azure-double time set --instant "$(date -u -d '+11 seconds' +%Y-%m-%dT%H:%M:%SZ)"
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -o /dev/null -w 'HTTP %{http_code}\n' "$operation"
printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -w '\nHTTP %{http_code}\n' "$group"
```

```console
HTTP 200
{"error":{"code":"ResourceGroupNotFound","message":"Resource group 'demo' could not be found."}}
HTTP 404
```

## Specification operations

The table lists each operation of the REST specification that the [service registry](../services.yaml) pins for this service. [cargo xtask coverage](../../xtask.md#cargo-xtask-coverage) writes it from the routes that name each operation and the HTTP tests that cover it. An operation is `Implemented` here when a route names it and an HTTP test marked `// covers:` sends it, without evidence from released clients.

<!-- operations:start -->
Azure Double implements 4 of 7 operations of Microsoft.Resources subscriptions 2022-12-01, from [azure-rest-api-specs at fa06e2a](https://github.com/Azure/azure-rest-api-specs/tree/fa06e2af4f58983b56fcafb486e902eb36601b8d).

| Operation | Method and path | Status | Covering test |
| --- | --- | --- | --- |
| [checkResourceName](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L55) | `POST /providers/Microsoft.Resources/checkResourceName` | Not implemented | None |
| [Operations_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L98) | `GET /providers/Microsoft.Resources/operations` | Not implemented | None |
| [Subscriptions_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L129) | `GET /subscriptions` | Implemented | [`a_token_lists_the_subscriptions_of_its_tenant`](../../../crates/azure-double/tests/arm_subscriptions.rs) |
| [Subscriptions_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L165) | `GET /subscriptions/{subscriptionId}` | Implemented | [`a_token_reads_each_subscription_of_its_tenant`](../../../crates/azure-double/tests/arm_subscriptions.rs) |
| [Subscriptions_ListLocations](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L201) | `GET /subscriptions/{subscriptionId}/locations` | Implemented | [`a_token_lists_the_locations_of_a_subscription`](../../../crates/azure-double/tests/arm_subscriptions.rs) |
| [Subscriptions_CheckZonePeers](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L251) | `POST /subscriptions/{subscriptionId}/providers/Microsoft.Resources/checkZonePeers/` | Not implemented | None |
| [Tenants_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L296) | `GET /tenants` | Implemented | [`a_token_lists_its_own_tenant`](../../../crates/azure-double/tests/arm_tenants.rs) |
<!-- operations:end -->

## Point a client at the emulator

Both clients that the location list is tested with reach Azure Double through a documented setting. The addresses below are the default ones.

- `azure-cli` 2.94.1: register and select a cloud whose Resource Manager endpoint is `https://localhost:7401`, with [`az cloud register` and `az cloud set`](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli?view=azure-cli-latest). [Sign in with the Azure CLI](#sign-in-with-the-azure-cli) gives the commands and the certificate setting. Then run `az account list-locations`.
- `azure-mgmt-resource-subscriptions` 1.0.0: pass `base_url="https://localhost:7401"` to the [`SubscriptionClient` constructor](https://learn.microsoft.com/en-us/python/api/azure-mgmt-resource-subscriptions/azure.mgmt.resource.subscriptions.subscriptionclient?view=azure-python), with a credential that returns a token from the local authority. The [SDK location tests](../../../tests/acceptance/arm/list_locations_sdk.py) also pass the path of the exported root certificate as `connection_verify`, so the client verifies the listener's certificate.

## Coverage

The matrix lists each acceptance scenario of the location list, with its result against the released clients, and what the location list leaves out.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `cli-list-locations` | Supported | Required. Acceptance: passed with azure-cli 2.94.1 on runner azure-cli. |
| `sdk-list-locations-reads-zone-mapping` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `sdk-list-every-public-region` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `sdk-zone-mappings-one-to-one` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `sdk-region-without-zones-omits-mappings` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `sdk-zone-order-stable-across-restarts` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-two-fixed-subscriptions-differ` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-subscriptions-may-share-zone-order` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-shared-location-data` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `cli-extended-locations-flag` | Supported | Required. Acceptance: passed with azure-cli 2.94.1 on runner azure-cli. [Details](#coverage-details) |
| `sdk-extended-locations-flag` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-unknown-subscription` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-other-tenant-subscription` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-missing-token` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-invalid-token` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-expired-token` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-missing-api-version` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-unsupported-api-version` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `preview-regions-count-as-public` | Not implemented | No source settles this behavior. The regions page marks southeastasia3 and saudiarabiaeast as preview, and the newest recording lists only the first. No source says whether a preview region counts as public. Azure Double serves the recorded list, with southeastasia3 and without saudiarabiaeast, and no acceptance test checks either region. |
| `paired-region-outside-list` | Not implemented | The recording pairs swedencentral and taiwannorth with regions that the regions page names only as pairs, swedensouth and taiwannorthwest. Azure Double removes those pairs and returns an empty pairedRegion, and no acceptance test checks those two values. |
| `extended-locations-omit-edge-zones` | Not implemented | No source settles this behavior. The published example and a recording both show EdgeZone entries when includeExtendedLocations is true, so no source supports a list that stays the same. Azure Double returns no EdgeZone entry and the documentation says so. The acceptance tests compare Region entries only. |
| sdk-bearer-token-after-claims-challenge | Unsupported | The SDK sends this form only after a 401 whose Bearer challenge has error="insufficient_claims" and a claims parameter. The 401 answers, the same as Subscriptions - Get's, carry an authorization_uri challenge instead, and no source read shows this operation issuing a claims challenge. Azure Double never issues one, so the client never sends the form. Sources: docs/services/arm/README.md; https://github.com/Azure/azure-sdk-for-python/blob/2f5abd5a91e8d924f1085c2b69d5301399df4268/sdk/core/azure-core/azure/core/pipeline/policies/_authentication.py#L227-L251 |
| A user sets, shows, or deletes a subscription's zone mapping, or compares subscriptions with Check Zone Peers. | Unsupported | Azure Double doesn't set, show, or delete a zone mapping, or answer Check Zone Peers ([Fake only what tests need](../../design/principles.md#p8-fake-only-what-tests-need)). A test picks a zone order by choosing the subscription ID. Sources: https://learn.microsoft.com/en-us/azure/reliability/availability-zones-overview; docs/services/specs.json |
| A user deploys a zonal resource or calls a regional endpoint. | Unsupported | Azure Double has neither ([Fake only what tests need](../../design/principles.md#p8-fake-only-what-tests-need)). The mappings can be read but have no effect on a resource. Sources: https://learn.microsoft.com/en-us/azure/reliability/availability-zones-overview |
| `none: OpenID Connect discovery document` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `none: OAuth 2.0 token endpoint` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

The table gives the acceptance test behind a row and the limit of what the test shows. No Microsoft page or recording shows a refusal of this operation, so the refusal tests compare the location list with the [subscription read](#read-a-subscription).

| Behavior | Test file | Test name | Note |
| --- | --- | --- | --- |
| `sdk-zone-order-stable-across-restarts` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_zone_order_survives_a_restart` | The order is Azure Double's own; Azure publishes none. |
| `sdk-two-fixed-subscriptions-differ` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_two_fixed_subscriptions_differ` | Two IDs that end in `1` and `2` get different orders. |
| `sdk-subscriptions-may-share-zone-order` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_subscriptions_can_share_a_zone_order` | Three zones have six orders, so subscriptions can share one. |
| `cli-extended-locations-flag` | [CLI](../../../tests/acceptance/arm/list_locations_cli.py) | `cli_extended_locations_flag_keeps_regions` | Compares `Region` entries only. |
| `sdk-extended-locations-flag` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_extended_locations_flag_keeps_regions` | Compares `Region` entries only. |
| `sdk-unknown-subscription` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_unknown_subscription_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-other-tenant-subscription` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_other_tenant_subscription_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-missing-token` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_missing_token_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-invalid-token` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_invalid_token_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-expired-token` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_expired_token_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-missing-api-version` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_missing_api_version_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-unsupported-api-version` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_unsupported_api_version_matches_get` | The location list supports only `2022-12-01`. |

### Behaviors by operation

The table gives a summary and a status for each behavior of the subscription read and list, the tenant list and the location list. Each row's Details link opens the YAML row, which records any sources and released-client evidence. ⚠️ marks a behavior that no Microsoft page or recording defines in full. The [subscription tests](../../../crates/azure-double/tests/arm_subscriptions.rs) check each implemented subscription row over HTTP, except the row for any other token that fails the check, which the [audience tests](../../../crates/azure-double/tests/arm_subscription_audience.rs) check. The [tenant tests](../../../crates/azure-double/tests/arm_tenants.rs) check each implemented tenant row over HTTP. No test covers the role assignment row, which isn't implemented, or the Azure CLI rows, which were run by hand.

<!-- table:coverage:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| Read a subscription of the token's tenant at `2022-12-01` | Tested over HTTP; no released client has read a subscription successfully. | tested | [Details](reference.yaml#L183) |
| No `Authorization` header: `401 AuthenticationFailed` | From an Azure CLI extension recording; Azure CLI 2.94.1 exercised it. | tested | [Details](reference.yaml#L189) |
| Expired token: `401 ExpiredAuthenticationToken` | From an Azure PowerShell recording; Azure.ResourceManager 1.14.0 exercised it. | tested | [Details](reference.yaml#L195) |
| A subscription no tenant holds: `404 SubscriptionNotFound` | From an Azure.ResourceManager recording; Azure.ResourceManager 1.14.0 ran it. | tested | [Details](reference.yaml#L201) |
| ⚠️ No token, an expired one or another tenant's subscription, on a group path | No group-path `401` is recorded; inferred from the Resource Manager overview. | tested | [Details](reference.yaml#L207) |
| ⚠️ A refused token and a missing `api-version` together: `501` | No published response orders the two errors. | not supported | [Details](reference.yaml#L214) |
| ⚠️ Another tenant's subscription: `401 InvalidAuthenticationTokenTenant` | The code is published; status, message and challenge follow a quoted response. | tested | [Details](reference.yaml#L220) |
| Missing `api-version`: `400 MissingApiVersionParameter` | From an Azure SDK for Go recording. | tested | [Details](reference.yaml#L226) |
| ⚠️ Unsupported `api-version`: `400 InvalidApiVersionParameter` | The supported-version list is Azure Double's own. | tested | [Details](reference.yaml#L232) |
| ⚠️ More than one `api-version`: `400 InvalidApiVersionParameter` naming every value | Azure Double's own rule. | tested | [Details](reference.yaml#L238) |
| ⚠️ The `common` tenant in the challenge for a subscription no tenant holds | Azure Double's own rule. | tested | [Details](reference.yaml#L244) |
| ⚠️ Any other token that fails the check: `401 InvalidAuthenticationToken` | Azure Double's own rule. | tested | [Details](reference.yaml#L250) |
| List the subscriptions of the token's tenant, in one page without `nextLink` | Tested over HTTP; Azure CLI 2.94.1 listed one subscription by hand. | tested | [Details](reference.yaml#L256) |
| ⚠️ A tenant without subscriptions lists `{"value":[]}` | The schema allows an empty `value`; no Microsoft example shows one. | tested | [Details](reference.yaml#L262) |
| ⚠️ The list holds only the token's tenant's subscriptions | Microsoft documents only "for a tenant". | tested | [Details](reference.yaml#L268) |
| Read and list at `2021-01-01`, in the same shape as `2022-12-01` | Tested over HTTP; Az.Accounts 5.5.4 signed in with the subscription. | tested | [Details](reference.yaml#L274) |
| Read and list at `2016-06-01`, without `tenantId`, `managedByTenants` and `tags` | Tested over HTTP; Az.Accounts 5.5.4 sends this version only as a fallback. | tested | [Details](reference.yaml#L280) |
| ⚠️ No `nextLink` at `2021-01-01` and `2016-06-01`, which mark it required | Neither specification gives a value for the last page. | tested | [Details](reference.yaml#L286) |
| Another method on `/subscriptions`: `405` | Azure Double's router answers it, as for cloud metadata. | tested | [Details](reference.yaml#L292) |
| ⚠️ Role assignments filter the list | Every subscription of the token's tenant is listed, whatever the roles. | not implemented | [Details](reference.yaml#L298) |
| ⚠️ Azure CLI 2.94.1 signs in only with `AZURE_CORE_INSTANCE_DISCOVERY=false` | A test-environment setting that [#389](https://github.com/Azure/double/issues/389) reviews. | test setting | [Details](reference.yaml#L304) |
| List without an `api-version`: `400 MissingApiVersionParameter` | From the Azure REST API guidelines. | tested | [Details](reference.yaml#L311) |
| ⚠️ List with an unsupported or repeated `api-version`: `400` | The version list and repeated-value rule are Azure Double's own. | tested | [Details](reference.yaml#L317) |
| ⚠️ The `common` tenant in the challenge for a list's token failures | Azure Double's own rule. | tested | [Details](reference.yaml#L324) |
| ⚠️ List only the token's tenant, in one page without `nextLink` | Tested over HTTP; listing only the token's tenant is Azure Double's own rule. | tested | [Details](reference.yaml#L331) |
| List the token's tenant at `2016-06-01`, with only `id` and `tenantId` | Tested over HTTP; Az.Accounts 5.5.4 sends this version only as a fallback. | tested | [Details](reference.yaml#L338) |
| ⚠️ The tenant's properties come from the stored organization | The mapping from the organization's properties is Azure Double's own. | tested | [Details](reference.yaml#L344) |
| ⚠️ `tenantCategory` is `Home` | The token signs in to the listed tenant. | tested | [Details](reference.yaml#L351) |
| ⚠️ Other tenants the account is authorized for | The list holds only the token's tenant. | not implemented | [Details](reference.yaml#L357) |
| ⚠️ The `ProjectedBy` and `ManagedBy` categories | Every listed tenant is `Home`; the specification doesn't define these. | not implemented | [Details](reference.yaml#L363) |
| `tenantBrandingLogoUrl` | The store holds no branding logo. | not implemented | [Details](reference.yaml#L369) |
| ⚠️ Tenant list without a valid token: `401`, with a challenge for `common` | The subscription list's answers; the `common` challenge is Azure Double's own. | tested | [Details](reference.yaml#L375) |
| ⚠️ Tenant list with a missing, unsupported or repeated `api-version`: `400` | The subscription list's answers; the version rules are Azure Double's own. | tested | [Details](reference.yaml#L382) |
| Another method on `/tenants`: `405` | Azure Double's router answers it. | tested | [Details](reference.yaml#L388) |
| List the public regions of a subscription, in one page without `nextLink` | The recorded regions, with every field the recordings show. | tested | [Details](reference.yaml#L394) |
| Each logical zone of a region maps to one physical zone | `eastus2` has a fourth zone, `eastus2-az5`, as in the recordings. | tested | [Details](reference.yaml#L400) |
| ⚠️ The subscription ID alone decides the order of the zones | The derivation is Azure Double's own; Azure publishes none. | tested | [Details](reference.yaml#L406) |
| A region without zones has no `availabilityZoneMappings` | From Azure CLI recordings. | tested | [Details](reference.yaml#L412) |
| `includeExtendedLocations` leaves the `Region` entries as they are | From an Azure CLI recording, for the regions it lists. | tested | [Details](reference.yaml#L418) |
| `EdgeZone` entries with `includeExtendedLocations=true` | The list holds no extended location. | not implemented | [Details](reference.yaml#L424) |
| ⚠️ Preview regions: `southeastasia3` is listed and `saudiarabiaeast` is not | The newest recording has only the first; the regions page has both. | tested | [Details](reference.yaml#L430) |
| ⚠️ `swedencentral` and `taiwannorth` have an empty `pairedRegion` | Their pairs, `swedensouth` and `taiwannorthwest`, are not in the list. | tested | [Details](reference.yaml#L436) |
| ⚠️ Location list refused with the subscription read's answers | No Microsoft page or recording shows a refusal of this operation. | tested | [Details](reference.yaml#L442) |
| ⚠️ Location list at another `api-version`: `400 InvalidApiVersionParameter` | Only `2022-12-01` is supported, the version both clients send. | tested | [Details](reference.yaml#L448) |
<!-- table:coverage:end -->

The next table lists each resource-group behavior. The [resource-group tests](../../../crates/azure-double/tests/arm_resource_groups.rs) check each row over HTTP, and the module's unit tests check each authorization scope.

<!-- table:coverage-2:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| Create a group: `201`, then `200` with replaced `tags` and `managedBy` | Azure CLI 2.94.1 `az group create` got `201`. | tested | [Details](reference.yaml#L457) |
| Read a group: `200` | Azure CLI 2.94.1 `az group show` got `200`. | tested | [Details](reference.yaml#L463) |
| Check a group: `HEAD` `204`, or `404` for a missing one, without a body | Azure CLI 2.94.1 `az group exists` got `204` and `404`. | tested | [Details](reference.yaml#L469) |
| Read a missing group: `404 ResourceGroupNotFound` | Azure CLI 2.94.1 `az group show` got `404`. | tested | [Details](reference.yaml#L475) |
| Create in another location: `409 InvalidResourceGroupLocation` | Azure CLI 2.94.1 got `409`, run by hand in an offline container. | tested | [Details](reference.yaml#L481) |
| Write to a `Disabled` subscription: `409 ReadOnlyDisabledSubscription` | From a response for another resource type's write. | tested | [Details](reference.yaml#L487) |
| Locations `westus` and `westindia` only | From an Azure CLI recording. | tested | [Details](reference.yaml#L493) |
| Names: an ASCII subset of the naming rule | From Microsoft's resource name rules. | tested | [Details](reference.yaml#L499) |
| Missing `api-version`: `400 MissingApiVersionParameter` | From an azure-sdk-for-python issue. | tested | [Details](reference.yaml#L505) |
| A subscription no tenant holds: `404 SubscriptionNotFound` | From an azure-sdk-for-python recording. | tested | [Details](reference.yaml#L511) |
| Create asks for `…/resourceGroups/write` at the group's scope | From Microsoft's list of Azure permissions. | tested | [Details](reference.yaml#L517) |
| Read and check ask for `…/resourceGroups/read` at the group's scope | From Microsoft's list of Azure permissions. | tested | [Details](reference.yaml#L524) |
| List a subscription's groups: `200` with `value` | From the 2024-11-01 specification. | tested | [Details](reference.yaml#L531) |
| ⚠️ Groups in name order | Azure Double's own order; the specification defines none. | tested | [Details](reference.yaml#L537) |
| List with `tagname eq '<name>'`: tag name in any case | Azure CLI 2.94.1 `az group list --tag` got `200`, run by hand. | tested | [Details](reference.yaml#L543) |
| List with `tagname eq '<name>' and tagvalue eq '<value>'`: exact value | Azure CLI 2.94.1 `az group list --tag` with a value got `200`, run by hand. | tested | [Details](reference.yaml#L549) |
| ⚠️ List with an empty `tagvalue`: `501` | No recording shows what Azure answers. | not supported | [Details](reference.yaml#L555) |
| List asks for `…/resourceGroups/read` at the subscription's scope | From Microsoft's list of Azure permissions. | tested | [Details](reference.yaml#L561) |
| List pages: `$top` page size and a `nextLink` while groups remain | The `continuation` cursor is Azure Double's own. | tested | [Details](reference.yaml#L568) |
| ⚠️ List with a `$top` outside 1 to 2147483647, or more than one `$top`: `501` | No recording shows what Azure answers. | not supported | [Details](reference.yaml#L574) |
| ⚠️ List with a malformed or repeated `continuation`: `501` | The cursor is Azure Double's own. | not supported | [Details](reference.yaml#L580) |
| ⚠️ List with a well-formed `continuation` that Azure Double didn't issue: honored | Tested over HTTP; the cursor isn't signed. | tested | [Details](reference.yaml#L587) |
| Delete a group: `202` with an empty body, a `Location` link and no `Retry-After` | Azure CLI 2.94.1 `az group delete --yes` got `202`. | tested | [Details](reference.yaml#L593) |
| Poll a running delete: `202` with a `Location` to the same operation path | Azure signs the link again on each poll; Azure Double returns it unchanged. | tested | [Details](reference.yaml#L599) |
| Poll a finished delete: `200`; the group then reads and checks as `404` | Azure CLI 2.94.1 `az group delete --yes` finished with exit code `0`. | tested | [Details](reference.yaml#L605) |
| ⚠️ Delete finishes 10 seconds after it starts on the service clock | Azure Double's own delay, inside the recorded range. | tested | [Details](reference.yaml#L612) |
| Read a group being deleted: `provisioningState` `Deleting` | Azure CLI 2.94.1 `az group show` showed `Deleting`, run by hand. | tested | [Details](reference.yaml#L618) |
| Create a group being deleted: `409 ResourceGroupBeingDeleted` | Recorded at `api-version=2016-09-01`; Azure CLI 2.94.1 got `409`. | tested | [Details](reference.yaml#L624) |
| A `PUT` of a resource in a group being deleted: `409 ResourceGroupBeingDeleted` | Tested over HTTP and in-process; recorded for a Redis cache. | tested | [Details](reference.yaml#L630) |
| Delete asks for `…/resourceGroups/delete` at the group's scope | From Microsoft's list of Azure permissions. | tested | [Details](reference.yaml#L637) |
| Poll asks for `…/operationresults/read` at the subscription's scope | From Microsoft's list of Azure permissions. | tested | [Details](reference.yaml#L644) |
| A delete of a missing group | Azure Double's `501`. | not supported | [Details](reference.yaml#L651) |
| ⚠️ A delete of a group that holds resources: deleting a group's resources | Azure Double's `501` before anything changes. | not supported | [Details](reference.yaml#L657) |
| ⚠️ A delete whose group holds a resource at its end | The poll is Azure Double's `501` and the group stays. | not supported | [Details](reference.yaml#L663) |
| A resource `PUT` admitted under a since-deleted group: `404 ResourceGroupNotFound` | Tested in-process with the real Key Vault provider. | tested in-process | [Details](reference.yaml#L670) |
| A finished delete after the service clock moves back: the group stays gone | Tested over HTTP. | tested | [Details](reference.yaml#L677) |
| A delete with `forceDeletionTypes` | Azure Double's `501`; no recording shows a forced delete. | not supported | [Details](reference.yaml#L684) |
| A second delete of a group being deleted | Azure Double's `501`. | not supported | [Details](reference.yaml#L690) |
| A check (`HEAD`) of a group being deleted | Azure Double's `501`. | not supported | [Details](reference.yaml#L696) |
| A list of a subscription with a group being deleted | Azure Double's `501`. | not supported | [Details](reference.yaml#L702) |
| A poll of an unknown operation | Azure Double's `501`. | not supported | [Details](reference.yaml#L708) |
| A delete at `api-version=2022-09-01`, the default of azure-mgmt-resource 23.1.1 | Azure Double's `501`, naming the version. | not supported | [Details](reference.yaml#L714) |
<!-- table:coverage-2:end -->

The next table lists the [list of clouds](#the-list-of-clouds). The [HTTP tests](../../../crates/azure-double/tests/request.rs) and the [registration test](../../../tests/acceptance/arm/cloud_registration.py) check it.

<!-- table:coverage-3:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| Cloud metadata at `2019-05-01`: the cloud, then the same cloud as `AzureStack` | The Azure CLI documents the list; Azure CLI 2.94.1 exercised it. | tested | [Details](reference.yaml#L723) |
<!-- table:coverage-3:end -->

## Seed and inspect data

A test seeds subscriptions by importing a tenant that holds them. The location list then answers for each one, and nothing needs to be seeded for the regions or zones. The demonstrations below run in Bash with `curl`, in an empty folder on a machine where the default ports are free. Every name and ID in them is fictional. Set the addresses first:

```text
export PORTAL=http://localhost:7400
export ARM=https://localhost:7401
export AUTHORITY=https://localhost:7402
```

Start Azure Double in the background, wait until it answers, and save the root certificate that `curl` checks the HTTPS listeners against:

```console
$ azure-double start > start.log 2>&1 &
$ curl -s -o /dev/null --retry 30 --retry-delay 1 --retry-connrefused "$PORTAL/api/management/tenants"
$ azure-double certificate export > root.pem
```

Generate a client secret, then import the tenant Contoso with an application, the Resource Manager service principal, and two subscriptions. The reply counts what the tenant holds, and `changes` lists the fields Azure Double filled in:

```console
$ SECRET=$(head -c 24 /dev/urandom | base64 | tr '+/' '-_')
$ curl -s -X POST "$PORTAL/api/management/tenants" -H "Content-Type: application/json" -d '{"document":{"organization":{"id":"11111111-1111-4111-8111-111111111111","displayName":"Contoso","verifiedDomains":[{"name":"contoso.example"}]},"applications":[{"id":"33333333-3333-4333-8333-333333333333","appId":"33333333-3333-4333-8333-333333333333","displayName":"Zone reader","passwordCredentials":[{"keyId":"44444444-4444-4444-8444-444444444444","secretText":"'"$SECRET"'","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"55555555-5555-4555-8555-555555555555","appId":"33333333-3333-4333-8333-333333333333"},{"id":"66666666-6666-4666-8666-666666666666","appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013","servicePrincipalNames":["https://management.azure.com/","https://management.azure.com"]}],"subscriptions":[{"subscriptionId":"aaaaaaaa-0000-4000-8000-000000000001","displayName":"Contoso Orders"},{"subscriptionId":"aaaaaaaa-0000-4000-8000-000000000002","displayName":"Contoso Billing"}]}}' -w '\n'
{"appRoleAssignments":0,"applications":1,"changes":{"applications[0].passwordCredentials[0].hint":"added","subscriptions[0].id":"added","subscriptions[0].state":"added","subscriptions[0].tenantId":"added","subscriptions[1].id":"added","subscriptions[1].state":"added","subscriptions[1].tenantId":"added"},"displayName":"Contoso","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":2,"subscriptions":2,"tenant":"11111111-1111-4111-8111-111111111111","users":0}
```

Read a subscription back with the CLI:

```console
$ azure-double tenant resource show --tenant 11111111-1111-4111-8111-111111111111 --collection subscriptions --id aaaaaaaa-0000-4000-8000-000000000001
id           aaaaaaaa-0000-4000-8000-000000000001
displayName  Contoso Orders
etag         "5"

resource:
  {
    "displayName": "Contoso Orders",
    "id": "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001",
    "state": "Enabled",
    "subscriptionId": "aaaaaaaa-0000-4000-8000-000000000001",
    "tenantId": "11111111-1111-4111-8111-111111111111"
  }

document:
  {
    "displayName": "Contoso Orders",
    "id": "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001",
    "state": "Enabled",
    "subscriptionId": "aaaaaaaa-0000-4000-8000-000000000001",
    "tenantId": "11111111-1111-4111-8111-111111111111"
  }
```

In the Portal, the [Directory page](../../portal.md) shows the same two subscriptions under **Subscriptions**. No Portal page shows locations.

Get a Resource Manager token as the application, then read the locations of each subscription. `grep` keeps the zone mappings of `eastus`, which differ between the two subscriptions:

```console
$ TOKEN=$(curl -s --cacert root.pem -X POST "$AUTHORITY/11111111-1111-4111-8111-111111111111/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=33333333-3333-4333-8333-333333333333 --data-urlencode "client_secret=$SECRET" -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')
$ curl -s --cacert root.pem -X GET "$ARM/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/locations?api-version=2022-12-01" -H "Authorization: Bearer $TOKEN" | grep -o '{"logicalZone":"[1-3]","physicalZone":"eastus-az[1-3]"}'
{"logicalZone":"1","physicalZone":"eastus-az2"}
{"logicalZone":"2","physicalZone":"eastus-az3"}
{"logicalZone":"3","physicalZone":"eastus-az1"}
$ curl -s --cacert root.pem -X GET "$ARM/subscriptions/aaaaaaaa-0000-4000-8000-000000000002/locations?api-version=2022-12-01" -H "Authorization: Bearer $TOKEN" | grep -o '{"logicalZone":"[1-3]","physicalZone":"eastus-az[1-3]"}'
{"logicalZone":"1","physicalZone":"eastus-az3"}
{"logicalZone":"2","physicalZone":"eastus-az1"}
{"logicalZone":"3","physicalZone":"eastus-az2"}
```

Look for `route:locations` in the [request log](../../management.md#request-log) to see both reads. Stop Azure Double, which also discards the tenant:

```console
$ kill $!
```

## Differences from Azure

- "sdk-bearer-token-after-claims-challenge" Azure Double never sends a claims challenge. A refused token gets the `401` that [Read a subscription](#read-a-subscription) describes, so the SDK never sends this form.
- "A user sets, shows, or deletes a subscription's zone mapping, or compares subscriptions with Check Zone Peers." Azure Double derives the mapping from the subscription ID, and no request changes it. To test another order, [use another subscription ID](#list-locations). Check Zone Peers answers `501`.
- "A user deploys a zonal resource or calls a regional endpoint." Azure Double has no zonal resources and no regional Resource Manager endpoints. The mappings can be read and affect no resource.
- `preview-regions-count-as-public`: the list includes the preview region `southeastasia3` and leaves out `saudiarabiaeast`.
- `paired-region-outside-list`: `swedencentral` and `taiwannorth` have an empty `pairedRegion`, because their pairs aren't in the list.
- `extended-locations-omit-edge-zones`: Azure Double accepts `includeExtendedLocations` and returns no `EdgeZone` entry. The `Region` entries stay the same, which was observed for the public regions tested and doesn't show that Azure always ignores the parameter.
- Azure [assigns the zone mapping when it creates a subscription](https://learn.microsoft.com/en-us/azure/reliability/availability-zones-overview). Azure Double computes it from the subscription ID, so it doesn't predict the mapping of a subscription in Azure.
The next table lists the answers Resource Manager gives on the [Key Vault vault routes](#key-vault-vaults) before Key Vault reads the request, in the order [Answers and their sources](../key-vault/vaults.md#answers-and-their-sources) gives. The [resource-group tests](../../../crates/azure-double/tests/arm_resource_groups.rs) check each row over HTTP, except the scope row, which the [dispatch tests](../../../crates/azure-double/src/server/resource_manager/tests.rs) check in-process. Each Released client cell gives the request each client sends and the answer it gets, from one run of Azure CLI 2.94.1, Azure.ResourceManager.KeyVault 1.5.0 with Azure.ResourceManager 1.14.0 and Azure.Identity 1.21.0, and azure-mgmt-keyvault 14.1.0, the version Azure CLI 2.94.1 bundles, against one instance in an offline Azure Linux 4 container. No automated test runs those clients. Azure CLI runs through `azure-double client run azure-cli`, and `az rest` sends each of its requests. A cell also lists each client that can't send the request, and why.

| Behavior | Status | Source | Released client |
| --- | --- | --- | --- |
| A vault `PUT`, `GET` or `DELETE` in a group that doesn't exist: `404 ResourceGroupNotFound` with `x-ms-failure-cause: gateway`, and the `PUT` creates no vault | Implemented and tested over HTTP in [`a_vault_request_into_a_missing_group_answers_404_and_creates_nothing`](../../../crates/azure-double/tests/arm_resource_groups.rs) | [Common deployment errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/common-deployment-errors), [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/7681758b0a36f14c54aea2d38cab813304b04923/src/KeyVault/KeyVault.Test/SessionRecords/Microsoft.Azure.Commands.KeyVault.Test.ScenarioTests.KeyVaultManagementTests/TestCreateNewVault.json#L2170-L2240) | Azure CLI 2.94.1 `az rest --method put`, `get` and `delete`; Azure.ResourceManager.KeyVault 1.5.0 `KeyVaultCollection.CreateOrUpdateAsync`, `KeyVaultResource.GetAsync` and `DeleteAsync`; azure-mgmt-keyvault 14.1.0 `vaults.begin_create_or_update`, `get` and `delete`: each `404 ResourceGroupNotFound` |
| ⚠️ No `Authorization` header, for a subscription a tenant holds: `401 AuthenticationFailed` with a challenge, the same whether the group exists | Implemented and tested over HTTP in [`a_refused_vault_caller_gets_the_same_answer_whether_the_group_exists`](../../../crates/azure-double/tests/arm_resource_groups.rs). Inferred, as for a group path: the recording shows the answer on another path | [Azure CLI extension recording](https://github.com/Azure/azure-cli-extensions/blob/af1f88c2a4bb20c6c9bab422967a15d7805259a5/src/quantum/azext_quantum/tests/latest/recordings/test_submit.yaml#L1256-L1294) | Azure CLI 2.94.1 `az rest --skip-authorization-header`, in an existing and in a missing group, and azure-mgmt-keyvault 14.1.0 with an authentication policy that adds no header: `401 AuthenticationFailed` with a challenge. Azure.ResourceManager.KeyVault 1.5.0 can't send it: `ArmClient` adds its credential's bearer token to every request |
| ⚠️ No `Authorization` header, for a subscription no tenant holds: `501` | Not supported: Azure Double's `501`, as for a resource group. Tested over HTTP in [`a_refused_vault_caller_gets_the_same_answer_whether_the_group_exists`](../../../crates/azure-double/tests/arm_resource_groups.rs) | None | Azure CLI 2.94.1 `az rest --skip-authorization-header` and azure-mgmt-keyvault 14.1.0 without a header: `501`. Azure.ResourceManager.KeyVault 1.5.0 can't send it, as in the previous row |
| ⚠️ Expired token: `401 ExpiredAuthenticationToken` with a challenge | Implemented and tested over HTTP in [`an_expired_token_gets_resource_managers_answer_for_a_vault`](../../../crates/azure-double/tests/arm_resource_groups.rs). Inferred, as for a group path: the recording shows the answer on another path | [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/e7d919d784bb972e72a18540151882fe266cc47a/src/RedisCache/RedisCache.Test/SessionRecords/Microsoft.Azure.Commands.RedisCache.Test.ScenarioTests.RedisCacheTests/TestSetNonExistingRedisCacheTest.json#L3-L71) | Each client sends the token it holds after the stopped service clock moves past the token's expiry: Azure CLI 2.94.1 plain `az rest` with the profile's cached token, Azure.ResourceManager.KeyVault 1.5.0 `GetAsync` and azure-mgmt-keyvault 14.1.0 `get`: `401 ExpiredAuthenticationToken` with a challenge |
| ⚠️ Any other token that fails the check, such as a malformed token or one whose audience is Resource Manager's application ID: `501` | Not supported: Azure Double's `501`, as for a resource group. Tested over HTTP in [`a_token_that_fails_otherwise_gets_501_for_a_vault`](../../../crates/azure-double/tests/arm_resource_groups.rs) | None | Azure CLI 2.94.1 `az rest --skip-authorization-header --headers "Authorization=Bearer not-a-token"`, Azure.ResourceManager.KeyVault 1.5.0 with a fixed malformed token and with the audience `797f4846-ba00-4fd7-ba43-dac1f8f63013`, and azure-mgmt-keyvault 14.1.0 with a fixed malformed token: `501` |
| ⚠️ A token from a tenant that doesn't hold the subscription, when another tenant holds it: `401 InvalidAuthenticationTokenTenant` with a challenge | Implemented and tested over HTTP in [`a_token_from_another_tenant_gets_resource_managers_answer_for_a_vault`](../../../crates/azure-double/tests/arm_resource_groups.rs). The code is published; the status, message and challenge follow a quoted response only | [Azure PowerShell RMProfileClient.cs](https://github.com/Azure/azure-powershell/blob/e267d09dc4707bcbed12401478a395d983503424/src/Accounts/Accounts/Models/RMProfileClient.cs#L764-L769), [common deployment errors](https://github.com/MicrosoftDocs/azure-docs/blob/64bf7e9e788222ea73b47d37bc49d44c2954c4ce/articles/azure-resource-manager/troubleshooting/common-deployment-errors.md) | Azure CLI 2.94.1 `az rest` with the profile's own token in `--headers`, Azure.ResourceManager.KeyVault 1.5.0 `GetAsync` and azure-mgmt-keyvault 14.1.0 `get` for the other tenant's subscription: `401 InvalidAuthenticationTokenTenant` with a challenge. Plain `az rest` refuses a subscription its profile doesn't hold before it sends the request |
| ⚠️ An `api-version` other than `2026-05-15`, or a repeated one, whatever the token: `400 UnsupportedApiVersion` | Implemented and tested over HTTP in [`a_vault_api_version_is_checked_before_the_token`](../../../crates/azure-double/tests/arm_resource_groups.rs). Azure Double's own rule, as for the [metadata route](#what-the-cli-discovers) | None | Azure CLI 2.94.1 `az rest --skip-authorization-header` at `2023-07-01` and with `api-version` twice, and Azure.ResourceManager.KeyVault 1.5.0 (`ArmClientOptions.SetApiVersion`) and azure-mgmt-keyvault 14.1.0 (`api_version="2023-07-01"`) at `2023-07-01` with a fixed malformed token: `400 UnsupportedApiVersion`. Neither SDK can send a repeated `api-version`: each sets the parameter once |
| ⚠️ No `api-version` with a refused token: `501` | Not supported: Azure Double's `501`, because no published response orders the two errors. Tested over HTTP in [`a_vault_api_version_is_checked_before_the_token`](../../../crates/azure-double/tests/arm_resource_groups.rs) | None | Azure CLI 2.94.1 `az rest --skip-authorization-header` with no `api-version`: `501`. Neither SDK can send it: each always adds its `api-version` |
| A vault `PUT` or `DELETE` in a `Disabled` subscription: `409 ReadOnlyDisabledSubscription` | Implemented and tested over HTTP in [`a_vault_request_follows_the_subscription_state`](../../../crates/azure-double/tests/arm_resource_groups.rs). The response is for another resource type's write | [foundry-dev-tools#475](https://github.com/microsoft/foundry-dev-tools/issues/475), [subscription states](https://learn.microsoft.com/en-us/azure/cost-management-billing/manage/subscription-states) | Azure CLI 2.94.1 `az rest --method put`, Azure.ResourceManager.KeyVault 1.5.0 `CreateOrUpdateAsync` and azure-mgmt-keyvault 14.1.0 `begin_create_or_update`: `409 ReadOnlyDisabledSubscription`. No client run sends the `DELETE` |
| A vault `GET` in a `Disabled` subscription passes on to the group check: `404 ResourceGroupNotFound` for a missing group | Implemented and tested over HTTP in [`a_vault_request_follows_the_subscription_state`](../../../crates/azure-double/tests/arm_resource_groups.rs) | [Subscription states](https://learn.microsoft.com/en-us/azure/cost-management-billing/manage/subscription-states) | Azure CLI 2.94.1 `az rest --method get`, Azure.ResourceManager.KeyVault 1.5.0 `GetAsync` and azure-mgmt-keyvault 14.1.0 `get`: `404 ResourceGroupNotFound` |
| The authorization point decides on the resource ID that Resource Manager builds from the route's template: literal segments in the template's casing, and each captured name percent-decoded, with the letter case the request sent | Implemented and tested in-process in [`the_authorization_point_receives_the_resource_id_not_the_path_as_sent`](../../../crates/azure-double/src/server/resource_manager/tests.rs) | [Understand scope for Azure RBAC](https://learn.microsoft.com/en-us/azure/role-based-access-control/scope-overview#scope-format) | None can observe it: the standard authorization point decides on the token's verdict alone and doesn't read the scope |

## Key Vault vaults

The listener serves `PUT`, `GET` and `DELETE` on `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}` at api-version `2026-05-15`. Each request needs a bearer token from the local authority for the Resource Manager, from the tenant that owns the subscription. Look for `route:vault-create-or-update`, `route:vault-get` and `route:vault-delete` in the request log. [Vaults created through Resource Manager](../key-vault/vaults.md) shows the requests, the answers and their sources. Resource Manager paths that this page doesn't describe answer `501`.
The listener serves `PUT`, `GET` and `DELETE` on `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}` at api-version `2026-05-15`. Resource Manager checks each vault request before Key Vault sees it: first the api-version, where any version other than `2026-05-15` or a repeated one gets Key Vault's `400 UnsupportedApiVersion`, then the token, the authorization point, the subscription and its state as in steps 2 to 7 of [Create and read resource groups](#create-and-read-resource-groups), and then the group, where a missing group gets `404 ResourceGroupNotFound`. The authorization point decides on `Microsoft.KeyVault/vaults/write`, `/read` or `/delete`. Look for `route:vault-create-or-update`, `route:vault-get` and `route:vault-delete` in the request log. [Vaults created through Resource Manager](../key-vault/vaults.md) shows the requests, the answers and their sources. Other Resource Manager paths, except the [resource-group operations](#create-and-read-resource-groups), answer `501`.
The listener serves `PUT`, `GET` and `DELETE` on `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}` at api-version `2026-05-15`. Resource Manager checks each vault request before Key Vault sees it: first the api-version, where any version other than `2026-05-15` or a repeated one gets Key Vault's `400 UnsupportedApiVersion`, then the token, the authorization point, the subscription and its state, as in steps 2 to 4, 6 and 7 of [Create and read resource groups](#create-and-read-resource-groups), and then the group, where a missing group gets `404 ResourceGroupNotFound`. A request with a valid token and no `api-version` gets Key Vault's `400 UnsupportedApiVersion`, not step 5's answer. The authorization point decides on `Microsoft.KeyVault/vaults/write`, `/read` or `/delete`. Look for `route:vault-create-or-update`, `route:vault-get` and `route:vault-delete` in the request log. [Vaults created through Resource Manager](../key-vault/vaults.md) shows the requests, the answers and their sources. Other Resource Manager paths, except the [resource-group operations](#create-and-read-resource-groups), answer `501`.

## Scope and evidence

The [Azure CLI registration command](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/custom.py#L38) and [endpoint mapping](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L254-L290) define the client behavior. The [recorded metadata example](../../client-endpoints.md#how-the-stand-in-answers) supplies the wire format.

The [registration test](../../../tests/acceptance/arm/cloud_registration.py) covers `cloud-registration-offline`. In an Azure Linux 4 container with only the loopback interface and `azure-double` and Azure CLI 2.94.1 on `PATH`, run `python3 tests/acceptance/arm/cloud_registration.py https` or use `http` for plain HTTP. The test checks the request, the local addresses and the selected cloud. After cleanup, it compares the cloud list and saved settings with their original values. It then reads the list at `2019-05-01` through `ARM_CLOUD_METADATA_URL`, checks that `az cloud list` shows the two clouds and selects `AzureStack`. It doesn't sign in. The [HTTP tests](../../../crates/azure-double/tests/request.rs) also check routing and version errors.

Under `--addressing named`, the [client registration test](../../../crates/azure-double/tests/cloud_register.rs) registers the cloud through discovery from Resource Manager's address alone. It checks that discovery connects only to Resource Manager and that the discovered cloud has the authority, audience, Microsoft Graph address and Key Vault suffix of the cloud the printed command registers. Then it signs in and lists the tenant's users in the discovered cloud, connecting only to names under the name suffix. [Azure CLI 2.94.1 with `AZURE_CORE_INSTANCE_DISCOVERY=false`](../entra/README.md#local-coverage) says how to run it.

The [delete test](../../../tests/acceptance/arm/resource_group_delete.py) runs Azure CLI 2.94.1 through `azure-double client run azure-cli` against an instance started from an `azure-double init` seed. It creates, reads and checks a group, deletes it with `az group delete --yes --debug`, then checks and reads it again. From the CLI's debug output it checks the delete's `202` with a `Location` link and no `Retry-After`, each poll of that link, `202` while the delete runs and then `200` with an empty body, and the CLI's exit code. It also compares the Resource Manager's request log with that sequence, through the group's `404`s after the delete. Last, it creates a second group and deletes it with `az group delete --yes --no-wait --debug`, which must send one `DELETE`, get `202` with a `Location` link, exit with `0` and send no poll. Without a `Retry-After`, the CLI polls right away and again 30 seconds later, so the first `az group delete` alone takes about 30 seconds. In a container with only the loopback interface, `azure-double` on `PATH`, and the Azure CLI 2.94.1 image that the [guide check](../../../xtask/src/guide_check.rs) pins, run `python3 tests/acceptance/arm/resource_group_delete.py`.

The [subscription tests](../../../crates/azure-double/tests/arm_subscriptions.rs) compare two subscriptions and check the exact answers for an unknown ID, another tenant's subscription, missing and expired tokens, and a missing, unsupported or repeated version. They also list a tenant's subscriptions, leaving out another tenant's, list none for a tenant without any, challenge a list without a token, with an expired token or with a token that fails the check at `common`, and refuse a list without the one `api-version`. For the location list, they compare one region field by field, the zone orders of two subscriptions and each refusal with the subscription read's. The [audience tests](../../../crates/azure-double/tests/arm_subscription_audience.rs) exercise both forms of the published audience and of the local address and verify that the listener refuses a token for Microsoft Graph. The [tenant tests](../../../crates/azure-double/tests/arm_tenants.rs) list a tenant at each version, described from its stored organization with the properties it doesn't hold left out, and check the refusals for a missing or bad token, a missing, unsupported or repeated version, and another method.

The [SDK location tests](../../../tests/acceptance/arm/list_locations_sdk.py) list locations with azure-mgmt-resource-subscriptions 1.0.0, and the [CLI location tests](../../../tests/acceptance/arm/list_locations_cli.py) with Azure CLI 2.94.1. Each test starts its own instance. Run them in a container with `azure-double` on `PATH`, and give the name of a test to run only that one. The SDK tests need the packages in [requirements.txt](../../../tests/acceptance/arm/requirements.txt). They check every region and zone mapping, the zone order after a restart and in another tenant, and that each refusal is the one the subscription read gives. Together they cover the 18 location scenarios with settled expectations. Three more stay open: whether preview regions count as public, whether a region links to a pair outside the list, and whether the list stays free of `EdgeZone` entries.

Registration covers one of the 33 required Resource Manager scenarios. The other 25 scenarios with fixed expectations cover tenant, subscription, resource group, provider and resource operations, including error responses. Seven required scenarios and one optional scenario have unresolved expectations. Registration alone establishes neither sign-in nor vault access. No Resource Manager scenario counts the subscription read or list, the tenant list or the location list as covered.
