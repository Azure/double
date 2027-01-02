# Operations

[Azure Resource Manager](README.md) / Operations

What each Resource Manager request does and what it answers, with each answer row's sources and released-client evidence in [operations.yaml](operations.yaml).

- [Cloud metadata](#cloud-metadata)
- [Subscriptions and tenants](#subscriptions-and-tenants)
- [Resource groups](#resource-groups)
- [Template deployments](#template-deployments)
- [Key Vault vaults](#key-vault-vaults)
- [Status labels](#status-labels)

Resource Manager paths answer `501` unless this page or a service's page, such as [Event Hubs](../event-hubs/README.md) or [Service Bus](../service-bus/README.md), describes them. Each section names its routes, which you can look for in the [request log](../../management.md#request-log).

## Cloud metadata

### What the CLI discovers

`GET /metadata/endpoints` needs no token. The [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli) registers a cloud from it, as [Register the cloud through discovery](../../clients/azure-cli.md#register-the-cloud-through-discovery) shows. The route is `route:metadata`.

| `api-version` | Answer |
|---|---|
| `2022-09-01` | One cloud, with the fields below |
| `2019-05-01` | [The list of clouds](#the-list-of-clouds) |
| Missing, empty, repeated, or other | `400 UnsupportedApiVersion` |
| Any, with `POST` | `405` |

Specify `api-version` exactly once. Azure Double defines both errors locally.

| Field | Default addressing | `--addressing named` |
|---|---|---|
| Cloud name | `AzureDouble` | The name suffix, such as `azure-double.localhost` |
| Resource Manager, authority, and Graph | The running listeners' addresses | The running listeners' addresses |
| Audiences | `https://management.core.windows.net/`<br>`https://management.azure.com/` | `https://management.<suffix>/` |
| Key Vault suffix | None | The Key Vault wildcard's host and port |

The response holds the running Resource Manager, sign-in authority, and [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) addresses. [Choose the addressing](../../start-azure-double.md#choose-the-addressing) describes `--addressing named`, Azure Double's own cloud. The response, the `az cloud register` command that `azure-double start` prints, and the audiences Resource Manager accepts come from one cloud profile, so they agree.

The [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) suffix appears only when the Key Vault origin is a wildcard, as under `--addressing named`. It locates the one vault the instance serves, the name that the Key Vault configuration's `vaultName` puts in place of the `*`. Any other name under the suffix gets `421 Misdirected Request`.

For `https://*.vault.azure-double.localhost:7404`, the suffix is `vault.azure-double.localhost:7404`. The CLI adds a leading dot.

### The list of clouds

At `api-version=2019-05-01` the answer lists the cloud, then the same cloud named `AzureStack`, each with the fields of the `2022-09-01` answer. The two entries differ only in `name`. The name doesn't mean Azure Double emulates Azure Stack Hub.

The Azure CLI's [guide for air-gapped clouds](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/doc/use_cli_in_airgapped_clouds.md#L58-L67) documents `ARM_CLOUD_METADATA_URL` with this version, and [Read the list of clouds](../../clients/azure-cli.md#read-the-list-of-clouds) gives the commands.

The `AzureStack` name is for the `AzureCLI@2` Azure Pipelines task, which [selects the cloud named by the environment of its service connection](https://github.com/microsoft/azure-pipelines-tasks/blob/75ccefade2d3312d2abd84538a9c867dbdd7d204/Tasks/AzureCLIV2/azureclitask.ts#L448-L451). Sign-in from that task isn't supported or tested, and [#394](https://github.com/Azure/double/issues/394) tracks it.

The [HTTP tests](../../../crates/azure-double/tests/request.rs) and the [registration test](../../../tests/acceptance/arm/cloud_registration.py) check the list of clouds.

<!-- table:coverage-3:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| Cloud metadata at `2019-05-01`: the cloud, then the same cloud as `AzureStack` | The Azure CLI documents the list; Azure CLI 2.94.1 exercised it. | ✅ | [Details](operations.yaml#L765) |
<!-- table:coverage-3:end -->

## Subscriptions and tenants

### Resources

| Resource | Create and update | Read and list |
|---|---|---|
| Subscription | Through a [tenant import](../../management.md#subscriptions) only | [Read](#read-a-subscription) and [list](#list-subscriptions) in the token's tenant |
| Tenant | Through a [tenant import](../../management.md#tenants) only | [List tenants](#list-tenants) returns the token's tenant |
| Location | Fixed: the recorded public regions | [List locations](#list-locations) of a subscription |

Any valid Resource Manager token for a tenant can read and list its subscriptions, whatever its role assignments. Each list answers in one page, without `nextLink`.

### Settings

| Operation | Setting | Accepted |
|---|---|---|
| Subscription read and list<br>Tenant list | `api-version` | `2022-12-01`<br>`2021-01-01`<br>`2016-06-01` |
| List locations | `api-version` | `2022-12-01` |
| List locations | `includeExtendedLocations` | Any value; the answer is the same |
| Every operation | Token audience | `https://management.core.windows.net/`<br>`https://management.azure.com/`<br>The local Resource Manager address |

No setting has a default. Each audience is accepted with or without its final slash. Azure Double uses the public addresses only as token identifiers, so send every request to the local address.

Each version answers in the shape of its own REST specification. At `2016-06-01` a subscription has no `tenantId`, `managedByTenants`, or `tags`, and a tenant has only `id` and `tenantId`.

### Read-only fields

| Field | Value |
|---|---|
| Subscription `state` | `Enabled` unless the import sets another |
| Subscription `tenantId` | The tenant that holds it |
| Tenant `tenantCategory` | `Home` |
| Tenant `countryCode`, `defaultDomain`<br>Tenant `displayName`, `domains` | From the imported organization<br>Left out when it doesn't hold them |
| Location `metadata` | From [public-locations.json](../../../crates/azure-double-arm/src/public-locations.json) |
| Location `availabilityZoneMappings` | One entry per zone, in the subscription's [zone order](#zone-order)<br>Absent for a region without zones |

### Refused requests

| Request | Answer |
|---|---|
| No `Authorization` header | `401 AuthenticationFailed` |
| A token past its `exp` on the service clock | `401 ExpiredAuthenticationToken` |
| Any other token that fails the check | `401 InvalidAuthenticationToken` |
| Another tenant's subscription | `401 InvalidAuthenticationTokenTenant` |
| A subscription no tenant holds | `404 SubscriptionNotFound` |
| A missing `api-version` | `400 MissingApiVersionParameter` |
| An unsupported or repeated `api-version` | `400 InvalidApiVersionParameter` |
| Another method on `/subscriptions` or `/tenants`, such as `POST` | `405` |

Each error carries `x-ms-failure-cause: gateway`. A `401` carries a `Bearer` challenge whose `authorization_uri` names the local authority and the subscription's tenant, or `common` for a list or an unknown subscription.

### Read a subscription

Use [Subscriptions - Get](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/get?view=rest-resources-2022-12-01) to read one [stored subscription](../../management.md#subscriptions). Azure Double looks it up only in the token's tenant and doesn't check role assignments. The route is `route:subscription`.

1. [Import a tenant](../../management.md#tenants) with a subscription, a test application, and service principals for the application and Resource Manager. The import returns `200`.
2. For the Resource Manager service principal, include the audience the client asks for in `servicePrincipalNames`, with and without its final slash. To use the local address from [cloud metadata](#what-the-cli-discovers), include it there.
3. Request a token from the local sign-in authority, such as for the scope `https://localhost:7401/.default`. Keep the response's `access_token` in the Bash variable `token`.
4. Save the installation root that the listener's certificate chains to with `azure-double certificate export > root.pem`.

Run the following command, with your own subscription ID. If you change the address, use it in both the scope and the request.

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

The Azure CLI sends `2022-12-01`. Azure PowerShell's Az.Accounts sends `2021-01-01`, and [falls back](https://github.com/Azure/azure-powershell/blob/72e3acf6099f25fe888724e134331d661a79633a/src/Accounts/Accounts/Models/SubscriptionClientProxy.cs) to `2016-06-01` when Resource Manager refuses that version.

<!-- table:read-a-subscription:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A subscription in the token's tenant | `200` with the stored subscription; fewer properties at `2016-06-01`. | [Details](operations.yaml#L39) |
| A subscription that no tenant holds | `404 SubscriptionNotFound`. | [Details](operations.yaml#L42) |
| A subscription of another tenant | `401 InvalidAuthenticationTokenTenant`, naming both issuers. | [Details](operations.yaml#L45) |
| No `Authorization` header | `401 AuthenticationFailed`. | [Details](operations.yaml#L48) |
| A token past its `exp` on the service clock | `401 ExpiredAuthenticationToken`, with both times. | [Details](operations.yaml#L51) |
| Any other token that fails the check | `401 InvalidAuthenticationToken`. | [Details](operations.yaml#L54) |
| A missing `api-version` | `400 MissingApiVersionParameter`. | [Details](operations.yaml#L57) |
| An `api-version` other than `2022-12-01`, `2021-01-01` or `2016-06-01` | `400 InvalidApiVersionParameter`, listing the supported versions. | [Details](operations.yaml#L60) |
| More than one `api-version`, with or without a value | `400 InvalidApiVersionParameter`, naming every value sent. | [Details](operations.yaml#L63) |
<!-- table:read-a-subscription:end -->

Each error in the table carries `x-ms-failure-cause: gateway`. On a `401`, the `Bearer` challenge includes an `authorization_uri` for the local authority and the subscription's tenant, or `common` for an unknown subscription.

### List subscriptions

Use [Subscriptions - List](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/list?view=rest-resources-2022-12-01) to list the [stored subscriptions](../../management.md#subscriptions) of the token's tenant. The Azure CLI calls it when it signs in. The route is `route:subscriptions`.

The list takes the token and `api-version` of [Read a subscription](#read-a-subscription), and uses its checks. It never answers `InvalidAuthenticationTokenTenant` or `SubscriptionNotFound`. With the token from the read, run:

```bash
printf 'Authorization: Bearer %s\n' "$token" | curl -sS --cacert root.pem -H @- -w '\nHTTP %{http_code}\n' "$arm/subscriptions?api-version=2022-12-01"
```

The answer lists each subscription in the shape the read returns for the same `api-version`, in one page:

```console
{"value":[{"displayName":"First","id":"/subscriptions/aaaaaaaa-0000-4000-8000-000000000001","state":"Enabled","subscriptionId":"aaaaaaaa-0000-4000-8000-000000000001","tenantId":"11111111-1111-4111-8111-111111111111"}]}
HTTP 200
```

<!-- table:list-subscriptions:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A token for a tenant with subscriptions | `200` with the tenant's subscriptions and no `nextLink`. | [Details](operations.yaml#L69) |
| A token for a tenant without subscriptions | `200` with an empty `value`. | [Details](operations.yaml#L72) |
| No `Authorization` header, or a token that fails the check | The subscription read's `401` answers, challenging for `common`. | [Details](operations.yaml#L75) |
| A missing, unsupported or repeated `api-version` | The subscription read's `400` answers. | [Details](operations.yaml#L78) |
<!-- table:list-subscriptions:end -->

With `--allow-no-subscriptions`, the Azure CLI signs in to a tenant without subscriptions as [`N/A(tenant level account)`](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L218-L233).

### List tenants

Use [Tenants - List](https://learn.microsoft.com/en-us/rest/api/resources/tenants/list?view=rest-resources-2022-12-01) to list the token's tenant. Azure PowerShell's Az.Accounts calls it for `Get-AzTenant`, and when it signs in without a tenant. The route is `route:tenants`.

The list takes the token and `api-version` of [Read a subscription](#read-a-subscription), and uses its checks. Each challenge names `common`, because the request names no tenant. With the token from the read, run:

```bash
printf 'Authorization: Bearer %s\n' "$token" | curl -sS --cacert root.pem -H @- -w '\nHTTP %{http_code}\n' "$arm/tenants?api-version=2022-12-01"
```

For a tenant imported with this `organization`:

```json
{"id": "11111111-1111-4111-8111-111111111111", "displayName": "Contoso", "countryLetterCode": "US", "verifiedDomains": [{"name": "contoso.example", "isDefault": true, "isInitial": true}]}
```

the answer lists the token's tenant in one page:

```console
{"value":[{"countryCode":"US","defaultDomain":"contoso.example","displayName":"Contoso","domains":["contoso.example"],"id":"/tenants/11111111-1111-4111-8111-111111111111","tenantCategory":"Home","tenantId":"11111111-1111-4111-8111-111111111111"}]}
HTTP 200
```

<!-- table:list-tenants:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A token for a tenant, at `2022-12-01` or `2021-01-01` | `200` with the token's tenant and its stored organization properties. | [Details](operations.yaml#L84) |
| A token for a tenant, at `2016-06-01` | `200` with the token's tenant, with only `id` and `tenantId`. | [Details](operations.yaml#L87) |
| No `Authorization` header, or a token that fails the check | The subscription read's `401` answers, challenging for `common`. | [Details](operations.yaml#L90) |
| A missing, unsupported or repeated `api-version` | The subscription read's `400` answers. | [Details](operations.yaml#L93) |
<!-- table:list-tenants:end -->

The Azure CLI 2.94.1 lists tenants only when `az login` names no tenant. A service principal sign-in always names one.

### List locations

Use [Subscriptions - List Locations](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/list-locations?view=rest-resources-2022-12-01) to list the [Azure regions](https://learn.microsoft.com/en-us/azure/reliability/regions-list) of a stored subscription, and to map its logical [availability zones](https://learn.microsoft.com/en-us/azure/reliability/availability-zones-overview) to physical zones. The route is `route:locations`.

The Azure CLI calls it for [`az account list-locations`](https://learn.microsoft.com/en-us/cli/azure/account?view=azure-cli-latest#az-account-list-locations). It takes the token of [Read a subscription](#read-a-subscription), and only `api-version` `2022-12-01`. With the token from the read, run:

```bash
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
| A subscription in the token's tenant | `200` with every public region and no `nextLink`. | [Details](operations.yaml#L99) |
| A region with availability zones | `availabilityZoneMappings`, with one entry for each zone. | [Details](operations.yaml#L102) |
| A region without availability zones | No `availabilityZoneMappings` property. | [Details](operations.yaml#L105) |
| `includeExtendedLocations`, with any value | The same answer as without it. | [Details](operations.yaml#L108) |
| A subscription outside the tenant, or a refused token | The subscription read's `404` and `401` answers. | [Details](operations.yaml#L111) |
| A missing or repeated `api-version` | The subscription read's `400` answers. | [Details](operations.yaml#L114) |
| An `api-version` other than `2022-12-01` | `400 InvalidApiVersionParameter`, listing `2022-12-01`. | [Details](operations.yaml#L117) |
<!-- table:list-locations:end -->

Every subscription gets the same regions, names, and metadata. The list leaves out logical regions such as `global`, and staging and early-access regions such as `eastus2euap`. [Differences from Azure](differences.md#preview-regions) covers preview regions and region pairs.

#### Zone order

A subscription uses one zone order in every region, and keeps it across restarts and in any tenant. To find it, read the subscription ID as a 128-bit hexadecimal number and take the remainder after division by six:

| Remainder | Physical zones of logical zones 1, 2, and 3 |
| --- | --- |
| 0 | `az1`, `az2`, `az3` |
| 1 | `az1`, `az3`, `az2` |
| 2 | `az2`, `az1`, `az3` |
| 3 | `az2`, `az3`, `az1` |
| 4 | `az3`, `az1`, `az2` |
| 5 | `az3`, `az2`, `az1` |

To test an application against two different orders, use two subscription IDs that differ by one in the last digit, such as `aaaaaaaa-0000-4000-8000-000000000001` and `aaaaaaaa-0000-4000-8000-000000000002`. Two subscriptions can share an order, because three zones have only six. In `eastus2`, logical zone 4 is always `eastus2-az5`.

### Subscription and tenant behaviors

The table gives a summary and a status for each behavior of the subscription read and list, the tenant list, and the location list. Each row's Details link opens its YAML row. ⚠️ marks a behavior that no Microsoft page or recording defines in full.

The [subscription tests](../../../crates/azure-double/tests/arm_subscriptions.rs) check each implemented subscription row over HTTP, except the row for any other token that fails the check, which the [audience tests](../../../crates/azure-double/tests/arm_subscription_audience.rs) check. The [tenant tests](../../../crates/azure-double/tests/arm_tenants.rs) check each implemented tenant row. No test covers the role assignment row, which isn't implemented, or the Azure CLI rows, which were run by hand.

<!-- table:coverage:start -->
| Behavior | Summary | Status | Note | Details |
| --- | --- | --- | --- | --- |
| Read a subscription of the token's tenant at `2022-12-01` | Tested over HTTP; no released client has read a subscription successfully. | ✅ |  | [Details](operations.yaml#L187) |
| No `Authorization` header: `401 AuthenticationFailed` | From an Azure CLI extension recording; Azure CLI 2.94.1 exercised it. | ✅ |  | [Details](operations.yaml#L193) |
| Expired token: `401 ExpiredAuthenticationToken` | From an Azure PowerShell recording; Azure.ResourceManager 1.14.0 exercised it. | ✅ |  | [Details](operations.yaml#L199) |
| A subscription no tenant holds: `404 SubscriptionNotFound` | From an Azure.ResourceManager recording; Azure.ResourceManager 1.14.0 ran it. | ✅ |  | [Details](operations.yaml#L205) |
| ⚠️ No token, an expired one or another tenant's subscription, on a group path | No group-path `401` is recorded; inferred from the Resource Manager overview. | ✅ |  | [Details](operations.yaml#L211) |
| ⚠️ A refused token and a missing `api-version` together: `501` | No published response orders the two errors. | ❌ | not supported | [Details](operations.yaml#L218) |
| ⚠️ Another tenant's subscription: `401 InvalidAuthenticationTokenTenant` | The code is published; status, message and challenge follow a quoted response. | ✅ |  | [Details](operations.yaml#L225) |
| Missing `api-version`: `400 MissingApiVersionParameter` | From an Azure SDK for Go recording. | ✅ |  | [Details](operations.yaml#L231) |
| ⚠️ Unsupported `api-version`: `400 InvalidApiVersionParameter` | The supported-version list is Azure Double's own. | ✅ |  | [Details](operations.yaml#L237) |
| ⚠️ More than one `api-version`: `400 InvalidApiVersionParameter` naming every value | Azure Double's own rule. | ✅ |  | [Details](operations.yaml#L243) |
| ⚠️ The `common` tenant in the challenge for a subscription no tenant holds | Azure Double's own rule. | ✅ |  | [Details](operations.yaml#L249) |
| ⚠️ Any other token that fails the check: `401 InvalidAuthenticationToken` | Azure Double's own rule. | ✅ |  | [Details](operations.yaml#L255) |
| List the subscriptions of the token's tenant, in one page without `nextLink` | Tested over HTTP; Azure CLI 2.94.1 listed one subscription by hand. | ✅ |  | [Details](operations.yaml#L261) |
| ⚠️ A tenant without subscriptions lists `{"value":[]}` | The schema allows an empty `value`; no Microsoft example shows one. | ✅ |  | [Details](operations.yaml#L267) |
| ⚠️ The list holds only the token's tenant's subscriptions | Microsoft documents only "for a tenant". | ✅ |  | [Details](operations.yaml#L273) |
| Read and list at `2021-01-01`, in the same shape as `2022-12-01` | Tested over HTTP; Az.Accounts 5.5.4 signed in with the subscription. | ✅ |  | [Details](operations.yaml#L279) |
| Read and list at `2016-06-01`, without `tenantId`, `managedByTenants` and `tags` | Tested over HTTP; Az.Accounts 5.5.4 sends this version only as a fallback. | ✅ |  | [Details](operations.yaml#L285) |
| ⚠️ No `nextLink` at `2021-01-01` and `2016-06-01`, which mark it required | Neither specification gives a value for the last page. | ✅ |  | [Details](operations.yaml#L291) |
| Another method on `/subscriptions`: `405` | Azure Double's router answers it, as for cloud metadata. | ✅ |  | [Details](operations.yaml#L297) |
| ⚠️ Role assignments filter the list | Every subscription of the token's tenant is listed, whatever the roles. | ❌ |  | [Details](operations.yaml#L303) |
| ⚠️ Azure CLI 2.94.1 signs in only with `AZURE_CORE_INSTANCE_DISCOVERY=false` | A test-environment setting that [#389](https://github.com/Azure/double/issues/389) reviews. | 🟡 | test setting | [Details](operations.yaml#L309) |
| List without an `api-version`: `400 MissingApiVersionParameter` | From the Azure REST API guidelines. | ✅ |  | [Details](operations.yaml#L317) |
| ⚠️ List with an unsupported or repeated `api-version`: `400` | The version list and repeated-value rule are Azure Double's own. | ✅ |  | [Details](operations.yaml#L323) |
| ⚠️ The `common` tenant in the challenge for a list's token failures | Azure Double's own rule. | ✅ |  | [Details](operations.yaml#L330) |
| ⚠️ List only the token's tenant, in one page without `nextLink` | Tested over HTTP; listing only the token's tenant is Azure Double's own rule. | ✅ |  | [Details](operations.yaml#L337) |
| List the token's tenant at `2016-06-01`, with only `id` and `tenantId` | Tested over HTTP; Az.Accounts 5.5.4 sends this version only as a fallback. | ✅ |  | [Details](operations.yaml#L344) |
| ⚠️ The tenant's properties come from the stored organization | The mapping from the organization's properties is Azure Double's own. | ✅ |  | [Details](operations.yaml#L350) |
| ⚠️ `tenantCategory` is `Home` | The token signs in to the listed tenant. | ✅ |  | [Details](operations.yaml#L357) |
| ⚠️ Other tenants the account is authorized for | The list holds only the token's tenant. | ❌ |  | [Details](operations.yaml#L363) |
| ⚠️ The `ProjectedBy` and `ManagedBy` categories | Every listed tenant is `Home`; the specification doesn't define these. | ❌ |  | [Details](operations.yaml#L369) |
| `tenantBrandingLogoUrl` | The store holds no branding logo. | ❌ |  | [Details](operations.yaml#L375) |
| ⚠️ Tenant list without a valid token: `401`, with a challenge for `common` | The subscription list's answers; the `common` challenge is Azure Double's own. | ✅ |  | [Details](operations.yaml#L381) |
| ⚠️ Tenant list with a missing, unsupported or repeated `api-version`: `400` | The subscription list's answers; the version rules are Azure Double's own. | ✅ |  | [Details](operations.yaml#L388) |
| Another method on `/tenants`: `405` | Azure Double's router answers it. | ✅ |  | [Details](operations.yaml#L394) |
| List the public regions of a subscription, in one page without `nextLink` | The recorded regions, with every field the recordings show. | ✅ |  | [Details](operations.yaml#L400) |
| Each logical zone of a region maps to one physical zone | `eastus2` has a fourth zone, `eastus2-az5`, as in the recordings. | ✅ |  | [Details](operations.yaml#L406) |
| ⚠️ The subscription ID alone decides the order of the zones | The derivation is Azure Double's own; Azure publishes none. | ✅ |  | [Details](operations.yaml#L412) |
| A region without zones has no `availabilityZoneMappings` | From Azure CLI recordings. | ✅ |  | [Details](operations.yaml#L418) |
| `includeExtendedLocations` leaves the `Region` entries as they are | From an Azure CLI recording, for the regions it lists. | ✅ |  | [Details](operations.yaml#L424) |
| `EdgeZone` entries with `includeExtendedLocations=true` | The list holds no extended location. | ❌ |  | [Details](operations.yaml#L430) |
| ⚠️ Preview regions: `southeastasia3` is listed and `saudiarabiaeast` is not | The newest recording has only the first; the regions page has both. | ✅ |  | [Details](operations.yaml#L436) |
| ⚠️ `swedencentral` and `taiwannorth` have an empty `pairedRegion` | Their pairs, `swedensouth` and `taiwannorthwest`, are not in the list. | ✅ |  | [Details](operations.yaml#L442) |
| ⚠️ Location list refused with the subscription read's answers | No Microsoft page or recording shows a refusal of this operation. | ✅ |  | [Details](operations.yaml#L448) |
| ⚠️ Location list at another `api-version`: `400 InvalidApiVersionParameter` | Only `2022-12-01` is supported, the version both clients send. | ✅ |  | [Details](operations.yaml#L454) |
<!-- table:coverage:end -->

## Resource groups

### Resources

| Request | Answer |
|---|---|
| `PUT` a new group | `201` with the group |
| `PUT` an existing group | `200`; the sent `tags` and `managedBy` replace the stored ones |
| `GET` a group | `200` with the group |
| `HEAD` a group | `204` or `404`, without a body |
| `GET` the list | `200` with the groups sorted by name, filtered by tag, in pages |
| `DELETE` a group | `202`; the delete finishes 10 seconds later |

| Resource type | `api-version` |
|---|---|
| `Microsoft.Resources/resourceGroups` | `2025-04-01`<br>`2024-11-01`<br>`2022-09-01` |

The operations are [Create Or Update](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/create-or-update?view=rest-resources-2024-11-01), [Get](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/get?view=rest-resources-2024-11-01), [Check Existence](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/check-existence?view=rest-resources-2024-11-01), [List](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/list?view=rest-resources-2024-11-01), and [Delete](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/delete?view=rest-resources-2024-11-01). Each gives the same answers at every version that serves it. Azure Double doesn't serve `PATCH`.

Groups live in memory for the life of the instance, so a restart starts with none. A created group appears in the [Activity Log](../../providers/monitor/README.md) as `Microsoft.Resources/subscriptions/resourceGroups/write`. The Activity Log leaves out `202 Accepted` answers, so a group delete isn't an Activity Log event.

### Resource group settings

| Setting | Default | Accepted |
|---|---|---|
| `api-version` | None | `2025-04-01`, except delete and its poll<br>`2024-11-01`<br>`2022-09-01` |
| `location` | None | `westus`<br>`westindia` |
| Name | None | 1 to 90 ASCII letters, digits, `_`, `-`, `.`, `(`, and `)`<br>Not ending in `.` |
| `$filter` | None | `tagname eq '<name>'`<br>`tagname eq '<name>' and tagvalue eq '<value>'` |
| `$top` | Every group in one page | 1 to 2147483647 |
| Delete delay | 10 seconds on the [service clock](../../management.md#service-time) | Fixed |

| `api-version` | Sent by default by |
|---|---|
| `2025-04-01` | azure-mgmt-resource 24.0.0<br>azure-mgmt-resource 26.0.0 |
| `2024-11-01` | Azure CLI 2.94.1 |
| `2022-09-01` | Azure.ResourceManager 1.14.0<br>azure-mgmt-resource 23.1.1 |

To delete a group with azure-mgmt-resource 24.0.0 or 26.0.0, create the client with `api_version="2024-11-01"`.

### Read-only fields

| Field | Value |
|---|---|
| `id` | `/subscriptions/<subscription ID>/resourceGroups/<name>` |
| `type` | `Microsoft.Resources/resourceGroups` |
| `properties.provisioningState` | `Succeeded`, or `Deleting` while a delete runs |
| Delete `Location` header | `/subscriptions/<subscription ID>/operationresults/<operation ID>`<br>On the same host, with the delete's `api-version` |

A delete's `202` has an empty body and no `Retry-After`. Operation IDs differ from one instance to the next.

### Check order

Resource Manager checks each request in this order, and the first check that fails answers it.

| Step | Check | Answer when it fails |
|---|---|---|
| 1 | `api-version` repeated, bare, or not served by the operation | `501` |
| 2 | The bearer token, as for [Read a subscription](#read-a-subscription) | The subscription read's `401`<br>`501` when no published answer exists |
| 3 | A refused token and a missing `api-version` together | `501` |
| 4 | The [authorization point](../../providers.md#ask-the-authorization-point) | The authorizer's answer |
| 5 | A missing `api-version` | `400 MissingApiVersionParameter` |
| 6 | A subscription outside the caller's tenant | `404 SubscriptionNotFound` |
| 7 | A write to a `Disabled` subscription | `409 ReadOnlyDisabledSubscription` |

The authorization point decides on `Microsoft.Resources/subscriptions/resourceGroups/write`, `/read`, or `/delete` on the group. The standard authorizer keeps the token check's verdict and checks no Azure role assignments. A token refusal with no published answer never reaches it.

A refusal from a custom authorizer keeps the status, headers, and body the authorizer wrote. The request log records the route and the status but not the decision, so a refusal whose body differs from the answers on this page came from the authorizer.

### Refused requests

| Request | Answer |
|---|---|
| A create in another location than the existing group's | `409 InvalidResourceGroupLocation` |
| `PATCH` of a group | `405` |
| An `api-version` outside the settings, repeated, or bare | `501` |
| A group delete or its poll at `2025-04-01` | `501` |
| A location or name outside the settings | `501` |
| A body that isn't a group | `501` |
| An update that omits a stored `tags` or `managedBy` | `501` |
| A name or location in other letter case than the stored group's | `501` |
| A write to a `Warned` subscription, or any request to a `Deleted` one | `501` |
| A token refusal for a subscription no tenant holds | `501` |
| A `$filter`, `$top`, or `continuation` outside the [list rules](#list-resource-groups) | `501` |
| `$skiptoken` | `501` |
| A delete of a group that holds a resource, such as a Key Vault vault | `501`; delete the resources first |
| A delete of a missing group, or a second delete while one runs | `501` |
| A delete with `forceDeletionTypes` | `501` |
| A `HEAD` of a group being deleted | `501` |
| A list while a group in the subscription is being deleted | `501` |
| A poll of an operation the subscription didn't start | `501` |

Each `501 NotImplemented` is Azure Double's own, with a message that names the case. A `HEAD` answer never has a body, even when it refuses. A `GET` of the same group shows the group's state: during a delete, `HEAD` returns `501` while `GET` returns `200` with `provisioningState` `Deleting`.

### Create and read resource groups

`PUT`, `GET`, and `HEAD` on `/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}`. The routes are `route:group-create`, `route:group-get`, and `route:group-check`. [Seed test data](seed.md#create-and-check-a-resource-group) shows each request.

<!-- table:create-and-read-resource-groups:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A create of a new group | `201` with the new group. | [Details](operations.yaml#L123) |
| A create of an existing group in its location | `200`; the sent `tags` and `managedBy` replace the stored ones. | [Details](operations.yaml#L126) |
| A create of an existing group in another location | `409 InvalidResourceGroupLocation`; the group is unchanged. | [Details](operations.yaml#L129) |
| A read of a group | `200` with the group, under its name in any letter case. | [Details](operations.yaml#L132) |
| A read of a missing group | `404 ResourceGroupNotFound`. | [Details](operations.yaml#L135) |
| A `HEAD` of a group, under its name in any letter case | `204` without a body. | [Details](operations.yaml#L138) |
| A `HEAD` of a missing group | `404` without a body. | [Details](operations.yaml#L141) |
| A write to a `Disabled` subscription | `409 ReadOnlyDisabledSubscription`; nothing is written. | [Details](operations.yaml#L144) |
| A missing token, an expired token or another tenant's subscription | The subscription read's `401` answers; inferred for group paths. | [Details](operations.yaml#L147) |
| A subscription no tenant holds | `404 SubscriptionNotFound`. | [Details](operations.yaml#L150) |
| A missing `api-version` | `400 MissingApiVersionParameter`. | [Details](operations.yaml#L153) |
| A refused token and a missing `api-version` together | Azure Double's `501`. | [Details](operations.yaml#L156) |
<!-- table:create-and-read-resource-groups:end -->

### List resource groups

`GET /subscriptions/{subscriptionId}/resourcegroups` returns `200` with `value`, the subscription's groups sorted by name. The route is `route:group-list`. The list asks the authorization point for `Microsoft.Resources/subscriptions/resourceGroups/read` at the subscription's scope. `az group list --tag` sends one of two `$filter` forms, and Azure Double reads only those:

<!-- table:list-resource-groups:start -->
| `$filter` | Summary | Details |
| --- | --- | --- |
| `tagname eq '<name>'` | Groups with a tag of that name, in any letter case. | [Details](operations.yaml#L162) |
| `tagname eq '<name>' and tagvalue eq '<value>'` | Groups with that tag name and exactly that value. | [Details](operations.yaml#L165) |
<!-- table:list-resource-groups:end -->

The property names may also be spelled `tagName` and `tagValue`. Each literal is read to its closing quote, so a value may contain ` and `.

| Refused list parameter | Answer |
|---|---|
| A `$filter` in another form<br>An empty, bare, or repeated `$filter` | `501` |
| A literal with a quote in it<br>An empty tag name or tag value | `501` |
| A percent-encoded field name | `501` |
| A `$top` outside 1 to 2147483647, or more than one `$top` | `501` |
| More than one `continuation` | `501` |
| A `continuation` that isn't a valid group name in lowercase hexadecimal | `501` |

`$top` sets the page size, and without it one page holds every group. A page with more groups after it has a `nextLink`: the request's address with its `api-version`, `$filter`, and `$top`, and a `continuation` cursor that names the last group returned. Follow the link as it is. A group created between pages doesn't repeat a group already returned.

### Delete resource groups

`DELETE` on the group's path asks the authorization point for `Microsoft.Resources/subscriptions/resourceGroups/delete` on the group. It answers `202` with a `Location` link to the operation. The routes are `route:group-delete` and `route:group-operation`.

A `GET` of the operation link asks for `Microsoft.Resources/subscriptions/operationresults/read` at the subscription's scope. The delete finishes 10 seconds after it starts on the service clock, whether or not anyone polls, and waits for no other request. Until then:

<!-- table:delete-resource-groups:start -->
| Request | Summary | Details |
| --- | --- | --- |
| A `GET` of the operation link | `202` with the same `Location`, returned unchanged. | [Details](operations.yaml#L171) |
| A read of the group | `200` with `provisioningState` `Deleting`. | [Details](operations.yaml#L174) |
| A create of the group | `409 ResourceGroupBeingDeleted`. | [Details](operations.yaml#L177) |
| A `PUT` of a resource in the group, for any provider, such as a [Key Vault vault](#key-vault-vaults) | `409 ResourceGroupBeingDeleted` before the provider writes anything. | [Details](operations.yaml#L180) |
<!-- table:delete-resource-groups:end -->

| After the end | Answer |
|---|---|
| A poll of the operation link | `200` with an empty body |
| A read or check of the group | `404` |
| A create of the group | `201`; the group exists again |
| A write of a resource admitted before the end | `404 ResourceGroupNotFound`; the resource is never readable |
| A write of a resource into the missing group | `404 ResourceGroupNotFound` with `x-ms-failure-cause: gateway` |
| A provider held a resource in the group at the end | The poll answers `501`; the group stays with `Succeeded` |

`azure-double time set --instant <UTC>` at or after the delete's end finishes the delete at once. The next request that reaches the group, a resource in it, or the operation link settles it. A finished delete stays finished when the clock moves back.

A delete of a group that holds a resource doesn't delete it, and gets `501`, whose message says to delete the resources first. The group and its resources stay as they were, and the delete uses no operation ID. Delete the resources, then delete the group again.

A resource ID names its group by its `resourceGroups` segment, decoded and compared without regard to ASCII case. A vault created under `Demo%2DGroup` is in the group `demo-group`, and keeps that group from being deleted. A `PATCH` or `DELETE` of a resource in a group being deleted isn't refused.

A deleted group and its operation stay in memory, as entries that read as gone, until the instance stops. [Seed test data](seed.md#delete-the-resource-group) shows each step.

### Resource group behaviors

The [resource group tests](../../../crates/azure-double/tests/arm_resource_groups.rs) check each row over HTTP, and the module's unit tests check each authorization scope.

<!-- table:coverage-2:start -->
| Behavior | Summary | Status | Note | Details |
| --- | --- | --- | --- | --- |
| Create a group: `201`, then `200` with replaced `tags` and `managedBy` | Azure CLI 2.94.1 `az group create` got `201`. | ✅ |  | [Details](operations.yaml#L463) |
| Read a group: `200` | Azure CLI 2.94.1 `az group show` got `200`. | ✅ |  | [Details](operations.yaml#L469) |
| Check a group: `HEAD` `204`, or `404` for a missing one, without a body | Azure CLI 2.94.1 `az group exists` got `204` and `404`. | ✅ |  | [Details](operations.yaml#L475) |
| Read a missing group: `404 ResourceGroupNotFound` | Azure CLI 2.94.1 `az group show` got `404`. | ✅ |  | [Details](operations.yaml#L481) |
| Create in another location: `409 InvalidResourceGroupLocation` | Azure CLI 2.94.1 got `409`, run by hand in an offline container. | ✅ |  | [Details](operations.yaml#L487) |
| Write to a `Disabled` subscription: `409 ReadOnlyDisabledSubscription` | From a response for another resource type's write. | ✅ |  | [Details](operations.yaml#L493) |
| Locations `westus` and `westindia` only | From an Azure CLI recording. | ✅ |  | [Details](operations.yaml#L499) |
| Names: an ASCII subset of the naming rule | From Microsoft's resource name rules. | ✅ |  | [Details](operations.yaml#L505) |
| Missing `api-version`: `400 MissingApiVersionParameter` | From an azure-sdk-for-python issue. | ✅ |  | [Details](operations.yaml#L511) |
| A subscription no tenant holds: `404 SubscriptionNotFound` | From an azure-sdk-for-python recording. | ✅ |  | [Details](operations.yaml#L517) |
| Create asks for `…/resourceGroups/write` at the group's scope | From Microsoft's list of Azure permissions. | ✅ |  | [Details](operations.yaml#L523) |
| Read and check ask for `…/resourceGroups/read` at the group's scope | From Microsoft's list of Azure permissions. | ✅ |  | [Details](operations.yaml#L530) |
| List a subscription's groups: `200` with `value` | From the 2024-11-01 specification. | ✅ |  | [Details](operations.yaml#L537) |
| ⚠️ Groups in name order | Azure Double's own order; the specification defines none. | ✅ |  | [Details](operations.yaml#L543) |
| List with `tagname eq '<name>'`: tag name in any case | Azure CLI 2.94.1 `az group list --tag` got `200`, run by hand. | ✅ |  | [Details](operations.yaml#L549) |
| List with `tagname eq '<name>' and tagvalue eq '<value>'`: exact value | Azure CLI 2.94.1 `az group list --tag` with a value got `200`, run by hand. | ✅ |  | [Details](operations.yaml#L555) |
| ⚠️ List with an empty `tagvalue`: `501` | No recording shows what Azure answers. | ❌ | not supported | [Details](operations.yaml#L561) |
| List asks for `…/resourceGroups/read` at the subscription's scope | From Microsoft's list of Azure permissions. | ✅ |  | [Details](operations.yaml#L568) |
| List pages: `$top` page size and a `nextLink` while groups remain | The `continuation` cursor is Azure Double's own. | ✅ |  | [Details](operations.yaml#L575) |
| ⚠️ List with a `$top` outside 1 to 2147483647, or more than one `$top`: `501` | No recording shows what Azure answers. | ❌ | not supported | [Details](operations.yaml#L581) |
| ⚠️ List with a malformed or repeated `continuation`: `501` | The cursor is Azure Double's own. | ❌ | not supported | [Details](operations.yaml#L588) |
| ⚠️ List with a well-formed `continuation` that Azure Double didn't issue: honored | Tested over HTTP; the cursor isn't signed. | ✅ |  | [Details](operations.yaml#L596) |
| Delete a group: `202` with an empty body, a `Location` link and no `Retry-After` | Azure CLI 2.94.1 `az group delete --yes` got `202`. | ✅ |  | [Details](operations.yaml#L602) |
| Poll a running delete: `202` with a `Location` to the same operation path | Azure signs the link again on each poll; Azure Double returns it unchanged. | ✅ |  | [Details](operations.yaml#L608) |
| Poll a finished delete: `200`; the group then reads and checks as `404` | Azure CLI 2.94.1 `az group delete --yes` finished with exit code `0`. | ✅ |  | [Details](operations.yaml#L614) |
| ⚠️ Delete finishes 10 seconds after it starts on the service clock | Azure Double's own delay, inside the recorded range. | ✅ |  | [Details](operations.yaml#L621) |
| Read a group being deleted: `provisioningState` `Deleting` | Azure CLI 2.94.1 `az group show` showed `Deleting`, run by hand. | ✅ |  | [Details](operations.yaml#L627) |
| Create a group being deleted: `409 ResourceGroupBeingDeleted` | Recorded at `api-version=2016-09-01`; Azure CLI 2.94.1 got `409`. | ✅ |  | [Details](operations.yaml#L633) |
| A `PUT` of a resource in a group being deleted: `409 ResourceGroupBeingDeleted` | Tested over HTTP and in-process; recorded for a Redis cache. | ✅ |  | [Details](operations.yaml#L639) |
| Delete asks for `…/resourceGroups/delete` at the group's scope | From Microsoft's list of Azure permissions. | ✅ |  | [Details](operations.yaml#L646) |
| Poll asks for `…/operationresults/read` at the subscription's scope | From Microsoft's list of Azure permissions. | ✅ |  | [Details](operations.yaml#L653) |
| A delete of a missing group | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L660) |
| ⚠️ A delete of a group that holds resources: deleting a group's resources | Azure Double's `501` before anything changes. | ❌ | not supported | [Details](operations.yaml#L667) |
| ⚠️ A delete whose group holds a resource at its end | The poll is Azure Double's `501` and the group stays. | ❌ | not supported | [Details](operations.yaml#L674) |
| A resource `PUT` admitted under a since-deleted group: `404 ResourceGroupNotFound` | Tested in-process with the real Key Vault provider. | ✅ | in-process | [Details](operations.yaml#L682) |
| A finished delete after the service clock moves back: the group stays gone | Tested over HTTP. | ✅ |  | [Details](operations.yaml#L690) |
| A delete with `forceDeletionTypes` | Azure Double's `501`; no recording shows a forced delete. | ❌ | not supported | [Details](operations.yaml#L697) |
| A second delete of a group being deleted | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L704) |
| A check (`HEAD`) of a group being deleted | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L711) |
| A list of a subscription with a group being deleted | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L718) |
| A poll of an unknown operation | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L725) |
| The served group operations at `2022-09-01`: answer as at `2024-11-01` | The default of Azure.ResourceManager 1.14.0 and azure-mgmt-resource 23.1.1. | ✅ |  | [Details](operations.yaml#L732) |
| Group create, get, check and list at `2025-04-01`: answer as at `2024-11-01` | The default of azure-mgmt-resource 24.0.0 and 26.0.0. | ✅ |  | [Details](operations.yaml#L739) |
| ⚠️ A group delete or its poll at `2025-04-01`: `501` | Unresolved. No published response shows the delete's `Location` link. | ❌ | not supported | [Details](operations.yaml#L746) |
| ⚠️ A served group operation at another `api-version`: `501` | Azure Double's `501`, naming the version. | ❌ | not supported | [Details](operations.yaml#L754) |
<!-- table:coverage-2:end -->

## Template deployments

Resource Manager deploys a template into a resource group, and sends each resource of it to the service that serves its type. Every route asks for `api-version` `2025-04-01`, sent once.

| Request | Path under the group's ID | Route |
|---|---|---|
| `PUT`, `GET`, `DELETE` | `/providers/Microsoft.Resources/deployments/<name>` | `route:deployment-create`<br>`route:deployment-get`<br>`route:deployment-delete` |
| `POST` | `/providers/Microsoft.Resources/deployments/<name>/validate` | `route:deployment-validate` |
| `GET` | `/providers/Microsoft.Resources/deployments/<name>/operationStatuses/<id>` | `route:deployment-status` |
| `GET` | `/providers/Microsoft.Resources/deployments`<br>The same with a `/` at the end | `route:deployment-list`<br>`route:deployment-list-slash` |
| `GET` | `/deployments/<name>/operations`<br>`/deployments/<name>/operations/<id>` | `route:deployment-operations`<br>`route:deployment-operation` |

Each request goes through the [check order](#check-order) first, then looks for the group, and then reads the body. The authorization point decides on the `Microsoft.Resources/deployments` actions, such as `Microsoft.Resources/deployments/write`.

### Deployment settings

| Setting | Default | Accepted |
|---|---|---|
| Name | None | 1 to 64 ASCII letters, digits, `-`, `.`, `_`, `(`, and `)` |
| `properties.mode` | None | `Incremental` |
| `properties.template` | None | A template in the body |
| `properties.parameters` | None | `{"<name>": {"value": <value>}}` |
| `properties.validationLevel` | None | `Provider` |
| `tags` | None | Names with string values |
| `$filter` of the list | None | `provisioningState eq '<state>'` |

The body can hold comments, names without quotation marks, and line breaks in strings, because the Azure CLI sends a template as its file holds it.

### Template language

| Part | Supported |
|---|---|
| Template members | `$schema`, `contentVersion`, `metadata`, `parameters`, `variables`, `resources`, `outputs` |
| Functions | `concat`, `format`, `parameters`, `reference`,<br>`resourceGroup`, `resourceId`, `subscription`, `tenant`, `uniqueString`, `variables` |
| Parameter checks | The type, `allowedValues`, `minValue`, `maxValue`, `minLength`, and `maxLength` |
| Output members | `type`, `value`, `metadata` |
| Resource types | Those that a running service serves, at the versions it serves |

Names of functions, parameters, and variables compare without regard to case. A string that starts with `[[` is a literal that starts with `[`. `reference()` takes a resource of the template or an existing one, and an optional API version.

| Limit | Value | Set by |
|---|---|---|
| Resources in a template | 800 | [Azure](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/best-practices#template-limits) |
| Characters and values that one evaluation makes | 16,000,000 | Azure Double |
| Levels of nested values | 256 | Azure Double |
| Levels of nested arrays and objects in the request | 128 | Azure Double |
| Levels of nested calls | 64 | Azure Double |
| Property references and indexes in one expression | 256 | Azure Double |

### Not supported in a template

Each of these gets `501 NotImplemented`, with a message that names the case, and creates nothing.

| Part | Cases |
|---|---|
| Deployment | A mode other than `Incremental`<br>`templateLink`, `parametersLink`, `onErrorDeployment`, `debugSetting`<br>A `location` or `identity` on the deployment<br>The same property twice in an object, whatever its case |
| Template | `functions`, `languageVersion`, and other members<br>Any other function<br>`copy` in variables, properties, or outputs |
| Parameters | A value that fails a parameter check<br>A reference to a Key Vault secret |
| Resources | `condition`, `copy`, `scope`, `existing`, child `resources`<br>`resourceGroup`, `subscriptionId`, `asserts`, `import`, `extension`<br>A nested deployment<br>The same resource twice<br>A type or version that no running service serves |
| Outputs | `condition`, `copy`, and other members |

A template that Bicep compiled with one of these gets the same `501`.

### Deploy a template

A create checks the whole template before it sends anything, so a template that is invalid or not supported creates nothing. Only an error in an expression that uses a `reference()` can come later, because the value exists once its resource does.

After the check, the deployment sends each resource to its service as a `PUT`. It sends resources that don't depend on each other at the same time.

The deployment ends before the create answers. The answer still has `provisioningState` `Accepted` and an `Azure-AsyncOperation` link, as in Azure, and the first poll gives the final state. A client that waits for the deployment works unchanged.

| What happens | Answer |
|---|---|
| A new deployment | `201` |
| A deployment with an existing name | `200`; it replaces the earlier one |
| A poll after every resource is deployed | `{"status":"Succeeded"}` |
| A service refuses a resource | The create's `201` or `200`, then `Failed` from the poll |
| A `reference()` can't be read, or its value lacks the property | `Failed`; the error is a `501` that names the resource or property |
| A service answers a resource before the resource is ready | `Failed`; the error is a `501` that names the resource |

A `Failed` deployment has the error `DeploymentFailed`, and its `details` hold each service's error. Resources that were already written stay.

[Seed test data](seed.md#deploy-a-template) deploys a vault with `curl`.

### Validate, read, list, and delete deployments

A validate makes the create's checks, sends nothing to a service, and stores nothing. So it can succeed for a resource that its service refuses later.

A list sorts deployments by name, in one page. A delete removes the deployment at once and keeps the resources it deployed. Its `202` has a `Location` link, and the poll answers `204`.

Deployments live in memory until the instance stops. Deleting the group removes them too.

### Template deployment behaviors

The [deployment tests](../../../crates/azure-double/tests/arm_deployments.rs) check these rows over HTTP. The [deployment suite](../../../tests/acceptance/arm/deployments/pack.json) checks the rows whose details name a case with the released .NET client.

<!-- table:coverage-5:start -->
| Behavior | Summary | Status | Note | Details |
| --- | --- | --- | --- | --- |
| Create a deployment: `201`, then `200` for the same name | The answer carries an `Azure-AsyncOperation` link. | ✅ |  | [Details](operations.yaml#L859) |
| Poll the `Azure-AsyncOperation` link: `200` | `Succeeded`, or `Failed` with the error. | ✅ |  | [Details](operations.yaml#L866) |
| Read a deployment: `200` | It has the parameters, outputs, and state. | ✅ |  | [Details](operations.yaml#L873) |
| Read the operations of a deployment: `200` | One per resource, and one for the outputs. | ✅ |  | [Details](operations.yaml#L880) |
| Incremental mode keeps other resources | A resource outside the template stays as it was. | ✅ |  | [Details](operations.yaml#L887) |
| `uniqueString` gives Azure's value | It matches 32 values from the Bicep CLI. | ✅ |  | [Details](operations.yaml#L893) |
| A resource waits for the ones it depends on | `dependsOn` and `reference()` both set the order. | ✅ |  | [Details](operations.yaml#L900) |
| Validate a template: `200` | It creates nothing. | ✅ |  | [Details](operations.yaml#L907) |
| Syntax error: `400 InvalidTemplate` | The message names the place in the template. | ✅ |  | [Details](operations.yaml#L914) |
| Missing parameter: `400 InvalidTemplate` | The message names the parameter. | ✅ |  | [Details](operations.yaml#L921) |
| Circular dependency: `400 InvalidTemplate` | The message names one resource of the circle. | ✅ |  | [Details](operations.yaml#L928) |
| Refused resource: the deployment is `Failed` | Its error holds each provider's error. | ✅ |  | [Details](operations.yaml#L934) |
| List the deployments of a group: `200` | Sorted by name, and filtered by state. | ✅ |  | [Details](operations.yaml#L941) |
| Delete a deployment: `202`, or `204` for a missing one | The deployed resources stay. | ✅ |  | [Details](operations.yaml#L948) |
| Missing deployment: `404 DeploymentNotFound` | The message names the deployment. | ✅ |  | [Details](operations.yaml#L955) |
| Missing group: `404 ResourceGroupNotFound` | A group created again has no earlier deployment. | ✅ |  | [Details](operations.yaml#L961) |
| ⚠️ Token, subscription, and version checks | As for a resource group. | ✅ |  | [Details](operations.yaml#L968) |
| ⚠️ Unsupported template feature or resource type: `501` | The message names it, and nothing is created. | ❌ | not supported | [Details](operations.yaml#L975) |
| Cancel, what-if, and template export | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L983) |
| `HEAD` of a deployment | `405`. | ❌ | not supported | [Details](operations.yaml#L991) |
| Deployments at other scopes | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L999) |
<!-- table:coverage-5:end -->

## Key Vault vaults

`PUT`, `GET`, and `DELETE` on `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}` at `api-version` `2026-05-15`. Resource Manager checks each request before [Key Vault](../key-vault/README.md) reads it. The routes are `route:vault-create-or-update`, `route:vault-get`, and `route:vault-delete`.

| Resource type | `api-version` |
|---|---|
| `Microsoft.KeyVault/vaults` | `2026-05-15` |

| Check, in order | Answer when it fails |
|---|---|
| An `api-version` other than `2026-05-15`, or a repeated one | Key Vault's `400 UnsupportedApiVersion` |
| The token, the authorization point, the subscription, and its state | As steps 2 to 4, 6, and 7 of the [check order](#check-order) |
| The resource group | `404 ResourceGroupNotFound`; no vault is created |
| A `PUT` into a group being deleted | `409 ResourceGroupBeingDeleted` |

A request with a valid token and no `api-version` gets Key Vault's `400 UnsupportedApiVersion`, not step 5's answer. The authorization point decides on `Microsoft.KeyVault/vaults/write`, `/read`, or `/delete`.

The next table lists the answers Resource Manager gives on the vault routes before Key Vault reads the request. The [resource group tests](../../../crates/azure-double/tests/arm_resource_groups.rs) check each row over HTTP, except the scope row, which the [dispatch tests](../../../crates/azure-double/src/server/resource_manager/tests.rs) check in-process.

Each row links to the request each client sends and the answer it gets, from one run of Azure CLI 2.94.1, Azure.ResourceManager.KeyVault 1.5.0 with Azure.ResourceManager 1.14.0 and Azure.Identity 1.21.0, and azure-mgmt-keyvault 14.1.0. The run used one instance in an offline Azure Linux 4 container. No automated test runs those clients.

<!-- table:coverage-4:start -->
| Behavior | Summary | Status | Note | Details |
| --- | --- | --- | --- | --- |
| Missing resource group | `404 ResourceGroupNotFound`; no vault is created. | ✅ |  | [Details](operations.yaml#L775) |
| ⚠️ No token for a known subscription | `401 AuthenticationFailed` with a challenge. | ✅ |  | [Details](operations.yaml#L782) |
| ⚠️ No token for an unknown subscription | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L789) |
| ⚠️ Expired token for a known subscription | `401 ExpiredAuthenticationToken` with a challenge. | ✅ |  | [Details](operations.yaml#L797) |
| ⚠️ Other refused token | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L804) |
| ⚠️ Token from a different tenant | `401 InvalidAuthenticationTokenTenant` with a challenge. | ✅ |  | [Details](operations.yaml#L812) |
| ⚠️ Unsupported or repeated api-version | `400 UnsupportedApiVersion` before the token check. | ✅ |  | [Details](operations.yaml#L819) |
| ⚠️ Missing api-version with a refused token | Azure Double's `501`. | ❌ | not supported | [Details](operations.yaml#L826) |
| Write in a disabled subscription | `409 ReadOnlyDisabledSubscription`. | ✅ |  | [Details](operations.yaml#L834) |
| Read in a disabled subscription | The request reaches the resource group check. | ✅ |  | [Details](operations.yaml#L841) |
| Resource ID at the authorization point | Built from the template and decoded captures. | ✅ | in-process | [Details](operations.yaml#L848) |
<!-- table:coverage-4:end -->

## Status labels

Each row's details in [operations.yaml](operations.yaml) say more about its status.

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| ✅ | Works, and was tested. |
| 🟡 | Works, with the limit that the note names. |
| ❌ | Azure Double doesn't implement the behavior. |
<!-- table:statuses:end -->

A note beside a status narrows it.

<!-- table:notes:start -->
| Note | Meaning |
| --- | --- |
| in-process | The tests run inside the test process, not against a running `azure-double`. |
| not supported | Azure Double answers its own `501` rather than guess Azure's answer. |
| test setting | The client works only with a test-environment setting, outside the code. |
<!-- table:notes:end -->
