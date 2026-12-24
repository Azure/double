# Vaults created through Resource Manager

You can create a vault through Azure Double's local Resource Manager, the same way you'd create one in Azure. Each vault you create gets its own local endpoint in `properties.vaultUri`, such as `https://sample-vault.vault.azure-double.localhost:7404/`. Hand that address to a released `SecretClient` and it works with the vault's secrets on your machine. When you delete the vault, its endpoint stops serving it.

Every vault endpoint is a name under `vault.azure-double.localhost`, on the Key Vault listener's scheme and port. Under [Azure Double's own cloud](../../start-azure-double.md#choose-the-addressing), it's a name under `vault.<suffix>` instead, such as `https://sample-vault.vault.team.localhost:7404/` with `--name-suffix team.localhost`. [RFC 6761, section 6.3](https://www.rfc-editor.org/rfc/rfc6761#section-6.3) reserves names under `localhost` for the loopback address, so a client never reaches a real Azure host and you don't edit a hosts file. Your resolver has to apply that rule, though. On Linux, glibc's `myhostname` module does it when `/etc/nsswitch.conf` lists it, as in `hosts: files myhostname`. A minimal container image may not have that file at all. Windows and macOS have no such setting, so on them add a hosts-file line for each vault, such as `127.0.0.1 sample-vault.vault.azure-double.localhost`, in `%SystemRoot%\System32\drivers\etc\hosts` on Windows or `/etc/hosts` on macOS. If a client reports that it can't resolve the vault's name, check this setting first: [`azure-double status`](../../cli.md#check-readiness) reads this setting and the hosts file, without looking a name up, and when the vault names don't resolve to loopback, names the setting on Linux or the hosts-file line on Windows and macOS.

## Before you start

1. Start Azure Double with HTTPS origins for Resource Manager, the sign-in authority and Key Vault. Released clients refuse bearer tokens over plain HTTP. For example:

   ```bash
   azure-double start --resource-manager-origin https://localhost:7401 \
     --authority-origin https://localhost:7402 --key-vault-origin https://localhost:7404
   ```

   If you start only some services, `--service key-vault` also starts `arm`, the Resource Manager service, because Resource Manager checks each vault request before Key Vault answers it.

   Vault endpoints use the listener's port whatever host its origin names. The listener must answer names under `vault.azure-double.localhost`, or `vault.<suffix>` under Azure Double's own cloud: an origin of its own, as above, or a wildcard origin such as `https://*.vault.azure-double.localhost:7404`. A create on a listener that shares its port with another host under concrete names, or whose wildcard origin is for another suffix such as `https://*.keys.localhost:7404`, answers `400 BadRequest` and creates no vault, because the listener couldn't serve the vault's endpoint.

2. Trust Azure Double's installation root in the shell that runs your client, so the client accepts the HTTPS listeners' certificates with its normal checks. In Bash, run `eval "$(azure-double certificate env)"`. See [Trust the root in one shell](../../manage-installation-root.md#trust-the-root-in-one-shell).

3. Import a tenant that owns a subscription, an application that signs in with a client secret, and service principals for that application, Key Vault and Resource Manager. Save this tenant document as `tenant.json` and run `azure-double tenant import --document tenant.json`:

   ```json
   {
     "organization": {"id": "11111111-1111-4111-8111-111111111111", "displayName": "Sample Tenant"},
     "subscriptions": [{"subscriptionId": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "displayName": "Sample Subscription"}],
     "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": "22222222-2222-4222-8222-222222222222",
       "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666", "secretText": "not-a-real-secret"}]}],
     "servicePrincipals": [
       {"id": "33333333-3333-4333-8333-333333333333", "appId": "22222222-2222-4222-8222-222222222222"},
       {"id": "55555555-5555-4555-8555-555555555555", "appId": "cfa8b339-82a2-471a-a3c9-0fc0be7a4093",
        "servicePrincipalNames": ["cfa8b339-82a2-471a-a3c9-0fc0be7a4093", "https://vault.azure-double.localhost:7404"]},
       {"id": "77777777-7777-4777-8777-777777777777", "appId": "797f4846-ba00-4fd7-ba43-dac1f8f63013",
        "servicePrincipalNames": ["797f4846-ba00-4fd7-ba43-dac1f8f63013", "https://localhost:7401", "https://localhost:7401/",
         "https://management.azure.com/", "https://management.azure.com"]}
     ]
   }
   ```

   The Resource Manager service principal is required: without it, the authority can't issue the Resource Manager token of step 4. Its `servicePrincipalNames` list the local Resource Manager address, with and without its final slash, as [Read a subscription](../arm/README.md#read-a-subscription) describes, for the `curl` requests below. They also list the public cloud's Resource Manager audience, `https://management.azure.com/`, with and without its final slash, for a released management client such as `Azure.ResourceManager` 1.14.0 set up as [Point a client at the emulator](README.md#point-a-client-at-the-emulator) shows: the client asks for a token for that audience. The Key Vault service principal lists `https://vault.azure-double.localhost:7404`, the Key Vault listener's scheme and port on `vault.azure-double.localhost`, the parent of every vault name, so the authority issues tokens for the vault endpoints. Under Azure Double's own cloud, list `vault.<suffix>` instead, such as `https://vault.team.localhost:7404`. A client that asks for a Key Vault token before any challenge asks for its cloud's Key Vault audience, `https://vault.azure.net` by default or `https://vault.<suffix>` under Azure Double's own cloud, so list that too for such a client. Every vault accepts it. The application's service principal, `33333333-3333-4333-8333-333333333333`, is the object the access policy below names.

4. Get a Resource Manager token from the local authority, with the Resource Manager origin followed by `/.default` as the scope. Resource Manager accepts a token whose audience is its origin or an address the cloud metadata publishes; a token for the application ID `797f4846-ba00-4fd7-ba43-dac1f8f63013` gets Azure Double's `501`:

   ```bash
   token=$(curl -sS https://localhost:7402/11111111-1111-4111-8111-111111111111/oauth2/v2.0/token \
     -d grant_type=client_credentials -d client_id=22222222-2222-4222-8222-222222222222 \
     -d client_secret=not-a-real-secret -d scope=https://localhost:7401/.default |
     sed -E 's/.*"access_token":"([^"]+)".*/\1/')
   ```

   A token for the secrets uses the scope `https://vault.azure-double.localhost:7404/.default` the same way.

5. Create the resource group that holds the vault, as [Create and read resource groups](../arm/README.md#create-and-read-resource-groups) shows:

   ```bash
   printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -H 'Content-Type: application/json' -X PUT \
     -d '{"location":"westus"}' -w '\nHTTP %{http_code}\n' \
     "https://localhost:7401/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourcegroups/sample-group?api-version=2024-11-01"
   ```

## Create a vault

The request follows [Vaults - Create Or Update](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update) at api-version `2026-05-15`, the only version the released `Azure.ResourceManager.KeyVault` 1.5.0 client sends:

```http
PUT https://localhost:7401/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/sample-vault?api-version=2026-05-15
Authorization: Bearer <Resource Manager token>
Content-Type: application/json

{
  "location": "eastus",
  "properties": {
    "tenantId": "11111111-1111-4111-8111-111111111111",
    "sku": {"family": "A", "name": "standard"},
    "enableRbacAuthorization": false,
    "accessPolicies": [{
      "tenantId": "11111111-1111-4111-8111-111111111111",
      "objectId": "33333333-3333-4333-8333-333333333333",
      "permissions": {"secrets": ["get", "set"]}
    }]
  }
}
```

A new vault answers `201 Created`. Sending the same request again updates the vault and answers `200 OK`. Both carry the vault:

```json
{
  "id": "/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/sample-vault",
  "name": "sample-vault",
  "type": "Microsoft.KeyVault/vaults",
  "location": "eastus",
  "tags": {},
  "properties": {
    "tenantId": "11111111-1111-4111-8111-111111111111",
    "sku": {"family": "A", "name": "standard"},
    "accessPolicies": [{
      "tenantId": "11111111-1111-4111-8111-111111111111",
      "objectId": "33333333-3333-4333-8333-333333333333",
      "permissions": {"secrets": ["get", "set"]}
    }],
    "enableRbacAuthorization": false,
    "enableSoftDelete": true,
    "softDeleteRetentionInDays": 90,
    "vaultUri": "https://sample-vault.vault.azure-double.localhost:7404/",
    "provisioningState": "Succeeded"
  }
}
```

The vault's access policies decide which secret operations each caller may run, as they do for the [configured vault](configure.md). If you leave out `enableRbacAuthorization`, a new vault uses Azure role-based access control, as [vaults created at api-version 2026-02-01 and later do](https://learn.microsoft.com/en-us/azure/key-vault/general/access-control-default). Azure Double doesn't model role assignments, so such a vault refuses every secret request until you update it with `enableRbacAuthorization` set to `false` and an access policy.

## Settings a vault accepts

A vault keeps only settings whose behavior Azure Double provides. A create or update that asks for anything else answers `400 BadRequest` with a message that names the property, and leaves the vault, its access policies and its secrets as they were.

<!-- table:settings-a-vault-accepts:start -->
| Property | Summary | Details |
| --- | --- | --- |
| `tenantId` | The subscription's tenant, in any letter case. | [Details](vaults.yaml#L138) |
| `sku` | Family `A`, name `standard` or `premium`. | [Details](vaults.yaml#L141) |
| `accessPolicies` | Required on every create and update. | [Details](vaults.yaml#L144) |
| `enableRbacAuthorization`, `enablePurgeProtection` | `true` or `false`; purge protection can't be turned off. | [Details](vaults.yaml#L147) |
| `enableSoftDelete` | `true`. | [Details](vaults.yaml#L150) |
| `softDeleteRetentionInDays` | `90`. | [Details](vaults.yaml#L153) |
| `enabledForDeployment`, `enabledForDiskEncryption`, `enabledForTemplateDeployment` | `false`. | [Details](vaults.yaml#L156) |
| `createMode` | `default`. | [Details](vaults.yaml#L159) |
| `publicNetworkAccess` | `Enabled`. | [Details](vaults.yaml#L162) |
| `networkAcls` | `defaultAction` `Allow`, with no IP or virtual network rules. | [Details](vaults.yaml#L165) |
| `vaultUri`, `provisioningState`, `privateEndpointConnections`, `hsmPoolResourceId` | Any; they're read-only. | [Details](vaults.yaml#L168) |
<!-- table:settings-a-vault-accepts:end -->

Any other property is refused. A `null` value counts as leaving the property out. An update replaces the vault's resource and the access its secrets are served with in one step, so a secret request sees either the old settings or the new ones, never a mix, and concurrent updates apply in the order they land.

A vault's `tags` can be left out, but `null` is refused. When sent, they must be an object whose values are strings. A create or update with any other `tags`, or with a body that isn't JSON, answers `400 BadRequest` with a message that says what to send, and an existing vault stays as it was.

Once a vault has `enablePurgeProtection` set to `true`, it stays on. The [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) describes the property this way: "Enabling this functionality is irreversible - that is, the property does not accept false as its value." [Key Vault recovery management](https://learn.microsoft.com/en-us/azure/key-vault/general/key-vault-recovery) says: "When purge protection is enabled, it cannot be disabled or overridden by anyone including Microsoft." An update that sends `false` answers `400 BadRequest` and leaves the vault as it was. An update that leaves the property out keeps it on. Neither source gives the error code or message, so Azure Double defines them.

## Read and delete a vault

`GET` on the same address, at the same api-version, returns `200 OK` with the vault as shown above ([Vaults - Get](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/get)).

`DELETE` on the same address removes the vault and its secrets ([Vaults - Delete](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/delete)). It answers `200 OK` when the vault existed and `204 No Content` when it didn't, both with an empty body. After that, a `GET` answers `404`. Under a concrete listener origin, the vault's endpoint then answers every request with `421 Misdirected Request`, as a name that no vault ever held does. Under a wildcard origin that matches the name, such as `https://*.vault.azure-double.localhost:7404`, the endpoint is answered as the configured vault answers any name: it reaches the configured vault when the name is its [`vaultName`](configure.md), and answers `421` otherwise. A new vault with the same name starts empty.

## Use the vault's endpoint

Pass `properties.vaultUri` to the client as the vault URL. The first request without a token gets a challenge that names the parent of every vault name, which the released clients accept for any vault under it:

```http
HTTP/1.1 401 Unauthorized
WWW-Authenticate: Bearer authorization="https://localhost:7402/11111111-1111-4111-8111-111111111111", resource="https://vault.azure-double.localhost:7404", scope="https://vault.azure-double.localhost:7404/.default"
```

The client then gets a token for `https://vault.azure-double.localhost:7404/.default` and repeats the request. Secret operations work as they do on the [configured vault](README.md#what-it-emulates), including the `400 BadParameter` answer to an authorized request at a data-plane api-version the vault doesn't serve, or without one, before the request runs. Each identifier starts with the vault's own address, for example `https://sample-vault.vault.azure-double.localhost:7404/secrets/sample-secret/99d5ce0269034a1d8b22e2d06180d4dc`.

Requests to the listener's own origin, such as `https://localhost:7404/`, still reach the configured vault. They don't reach a created vault. A name under `vault.azure-double.localhost` that no created vault holds answers `421 Misdirected Request` with a plain-text body that names the host, before any token check, because no vault on the listener serves it ([RFC 9110, section 15.5.20](https://www.rfc-editor.org/rfc/rfc9110#section-15.5.20)). Under a wildcard origin such as `https://*.vault.azure-double.localhost:7404`, a created vault's name reaches the created vault. A vault's host never moves to another vault: creating a vault with the configured vault's [`vaultName`](configure.md) answers `409 VaultAlreadyExists`, and configuring `vaultName` as the name of a created vault answers `400 InvalidInput`, so each keeps serving its own secrets under its own access. Any other name the wildcard matches is answered as the configured vault answers it: the configured `vaultName` reaches the configured vault, and every other name answers `421`. If that origin is itself a name under `vault.azure-double.localhost`, such as `https://contoso.vault.azure-double.localhost:7404`, you can't create a vault named `contoso`: its endpoint would be the listener's own host.

## Answers and their sources

Each answer below comes from a local test run. Each row's details link the Microsoft page that describes the answer, or say Azure Double defines it where Microsoft documents no answer for that case.

Resource Manager checks a vault request before Key Vault reads it, in this order. The first check that fails gives the answer, so a row in the table applies only when every earlier check passes:

1. The api-version. A repeated one, or one the vault routes don't serve, gets `400 UnsupportedApiVersion` whatever the token, as test [a_vault_api_version_is_checked_before_the_token](../../../crates/azure-double/tests/arm_resource_groups.rs) shows.
2. The token, checked for the tenant that holds the subscription. A missing, expired or other-tenant token gets Resource Manager's `401`. Any token that fails otherwise, and a missing or expired token for a subscription no tenant holds, gets Azure Double's `501`. A failed token on a request without an api-version also gets `501`. Tests [a_refused_vault_caller_gets_the_same_answer_whether_the_group_exists](../../../crates/azure-double/tests/arm_resource_groups.rs), [a_token_that_fails_otherwise_gets_501_for_a_vault](../../../crates/azure-double/tests/arm_resource_groups.rs) and [a_vault_api_version_is_checked_before_the_token](../../../crates/azure-double/tests/arm_resource_groups.rs) show these answers.
3. The authorization point, which by default keeps the token check's verdict.
4. A request with a valid token and no api-version gets `400 UnsupportedApiVersion`, as test [resource_manager_answers_api_versions_tokens_and_unserved_vault_operations](../../../crates/azure-double/tests/key_vault_endpoint.rs) shows.
5. The subscription. With a valid token, a subscription no tenant holds gets `404 SubscriptionNotFound`, as test [resource_manager_checks_the_caller_the_subscription_and_the_vault_document](../../../crates/azure-double/tests/key_vault_endpoint.rs) shows, and the subscription's state can refuse the request, as test [a_vault_request_follows_the_subscription_state](../../../crates/azure-double/tests/arm_resource_groups.rs) shows.
6. The resource group. A group that doesn't exist gets `404 ResourceGroupNotFound`, as test [a_vault_request_into_a_missing_group_answers_404_and_creates_nothing](../../../crates/azure-double/tests/arm_resource_groups.rs) shows.
7. Key Vault's own checks of the name and the document.

<!-- table:answers-and-their-sources:start -->
| Request | Summary | Details |
| --- | --- | --- |
| `PUT` a new vault | `201` with the vault. | [Details](vaults.yaml#L20) |
| `PUT` an existing vault | `200` with the vault. | [Details](vaults.yaml#L24) |
| `PUT` the vault in its final state | `201` or `200` at once, with no long-running operation. | [Details](vaults.yaml#L28) |
| `PUT` a name another resource group or subscription holds | `409 VaultAlreadyExists`: the name is taken. | [Details](vaults.yaml#L32) |
| `PUT` a name whose endpoint is a listener's own or configured vault host | `409 VaultAlreadyExists`: the endpoint would take a listener's host. | [Details](vaults.yaml#L36) |
| `PUT` a vault whose endpoint the Key Vault listener can't serve | `400 BadRequest`: the listener can't serve the endpoint. | [Details](vaults.yaml#L41) |
| `PUT` a name that breaks the naming rules | `400 BadRequest`: the name breaks the naming rules. | [Details](vaults.yaml#L46) |
| `PUT` without a required property, or with another tenant | `400 BadRequest`: a required property is missing, or the tenant is wrong. | [Details](vaults.yaml#L50) |
| `PUT` with `enablePurgeProtection` set to `false` for a vault that has it on | `400 BadRequest`: purge protection can't be turned off. | [Details](vaults.yaml#L55) |
| `PUT` with a setting at a value it doesn't accept, or any other property | `400 BadRequest`, naming the property. | [Details](vaults.yaml#L59) |
| `PUT` with a body that isn't JSON, or with malformed `tags` | `400 BadRequest`, saying what to send. | [Details](vaults.yaml#L64) |
| `GET` a vault | `200` with the vault. | [Details](vaults.yaml#L69) |
| `GET` a vault that doesn't exist | `404 ResourceNotFound`. | [Details](vaults.yaml#L73) |
| `DELETE` a vault | `200`: deletes the vault. | [Details](vaults.yaml#L77) |
| `DELETE` a vault that doesn't exist | `204`, with nothing to delete. | [Details](vaults.yaml#L81) |
| Any vault request with a repeated or unsupported api-version | `400 UnsupportedApiVersion` before the token check. | [Details](vaults.yaml#L85) |
| Any vault request without an api-version and with a valid token | `400 UnsupportedApiVersion`. | [Details](vaults.yaml#L89) |
| A request without a token for a known subscription | `401 AuthenticationFailed` with a challenge. | [Details](vaults.yaml#L93) |
| A request with an expired token for a known subscription | `401 ExpiredAuthenticationToken` with a challenge. | [Details](vaults.yaml#L98) |
| A token from a tenant other than the subscription's tenant | `401 InvalidAuthenticationTokenTenant` with a challenge. | [Details](vaults.yaml#L103) |
| A request with a valid token for a subscription no tenant holds | `404 SubscriptionNotFound`. | [Details](vaults.yaml#L108) |
| A request for a missing resource group after the earlier checks pass | `404 ResourceGroupNotFound`. | [Details](vaults.yaml#L112) |
| A vault `PUT` or `DELETE` in a `Disabled` subscription | `409 ReadOnlyDisabledSubscription`. | [Details](vaults.yaml#L116) |
| A vault request Resource Manager refuses without a more specific answer | Azure Double's `501`. | [Details](vaults.yaml#L120) |
| A secret request to a vault endpoint without a token | `401` with the challenge for a token. | [Details](vaults.yaml#L125) |
| A request to a name under `vault.azure-double.localhost` that no vault holds | `421 Misdirected Request`: no vault holds the name, under a concrete origin. | [Details](vaults.yaml#L129) |
<!-- table:answers-and-their-sources:end -->

The [HTTP tests](../../../crates/azure-double/tests/key_vault_endpoint.rs) start Azure Double and check these answers. The [Resource Manager coverage table](../arm/README.md#coverage) shows which released clients reach each of Resource Manager's answers on these routes, and which can't send the request. The [released-client check](../../../tests/acceptance/key-vault-endpoint/README.md) creates, reads and deletes a vault with `Azure.ResourceManager.KeyVault` 1.5.0 and sets and reads a secret at its endpoint with `Azure.Security.KeyVault.Secrets` 4.12.0. Azure.Identity 1.21.0 with default options sent 4 instance-discovery requests to login.microsoftonline.com; in the offline test container they failed and the credential then used the local authority.

## Differences from Azure

- A vault's resource group must exist, and Resource Manager checks the token, the subscription and the group for a vault request as it does for a group request. A vault keeps its group from being deleted: deleting a [resource group](../arm/README.md#delete-resource-groups) that holds a vault gets Azure Double's `501` until the vault is deleted, because Azure Double doesn't delete a group's resources with it. While a group's delete runs, a vault `PUT` into the group gets the Resource Manager's `409 ResourceGroupBeingDeleted` before Key Vault writes anything, and a vault whose `PUT` finishes before the delete's end keeps the group: the delete's poll gets the same `501`. The exception is a vault that another `PUT` replaced before the first one marked it confirmed: it keeps the group only if the other `PUT` confirms it with the group before the end. A vault `PUT` still in progress at the delete's end gets the Resource Manager's `404 ResourceGroupNotFound`, and no vault from it stays. Key Vault publishes a vault through the resource index, which asks the group before and after the write: a `PUT` allowed before the delete started that reaches its publish while the delete runs gets the same `409`, and one that reaches it after the delete finished gets the Resource Manager's `404 ResourceGroupNotFound`, without writing a vault. The delete doesn't wait for a vault `PUT`. A write admitted under a group that has since been deleted is refused with `404`, and its vault is never readable, even if a group with the same name exists now; Key Vault removes only the version that write stored, so a newer write of the same vault stays. Such a write that finds the vault already created in the group created again writes nothing, so that vault stays as its write left it. A vault is readable once a write confirmed it with the group. An update of a confirmed vault keeps it readable, and confirms it with the group itself, even while the write that confirmed it is still in progress. The vault's group segment names the group decoded and in any letter case, so a vault created under `Demo%2DGroup` keeps `demo-group` from being deleted.
- Resource Manager role assignments aren't checked. Any valid Resource Manager token from the subscription's tenant can create, read and delete vaults.
- Deleting a vault removes it at once. Azure keeps a deleted vault for its retention period so you can recover or purge it; Azure Double serves no deleted-vault operations.
- Listing vaults, updating access policies and the other vault operations still answer `501`.
- A vault that uses Azure role-based access control refuses every secret request.
