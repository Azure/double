# Vaults created through Resource Manager

You can create a vault through Azure Double's local Resource Manager, the same way you'd create one in Azure. Each vault you create gets its own local endpoint in `properties.vaultUri`, such as `https://sample-vault.vault.localhost:7404/`. Hand that address to a released `SecretClient` and it works with the vault's secrets on your machine. When you delete the vault, its endpoint stops serving it.

Every vault endpoint is a name under `vault.localhost`, on the Key Vault listener's scheme and port. [RFC 6761, section 6.3](https://www.rfc-editor.org/rfc/rfc6761#section-6.3) reserves names under `localhost` for the loopback address, so a client never reaches a real Azure host and you don't edit a hosts file. Your resolver has to apply that rule, though. On Linux, glibc's `myhostname` module does it when `/etc/nsswitch.conf` lists it, as in `hosts: files myhostname`. A minimal container image may not have that file at all. If a client reports that it can't resolve the vault's name, check this setting first.

## Before you start

1. Start Azure Double with HTTPS origins for Resource Manager, the sign-in authority and Key Vault. Released clients refuse bearer tokens over plain HTTP. For example:

   ```bash
   azure-double start --resource-manager-origin https://localhost:7401 \
     --authority-origin https://localhost:7402 --key-vault-origin https://localhost:7404
   ```

   Azure Double refuses a wildcard Key Vault origin such as `https://*.vault.localhost:7404`. Vault endpoints use the listener's port whatever host its origin names.

2. Trust Azure Double's installation root in the shell that runs your client, so the client accepts the HTTPS listeners' certificates with its normal checks. In Bash, run `eval "$(azure-double certificate env)"`. See [Trust the root in one shell](../../manage-installation-root.md#trust-the-root-in-one-shell).

3. Import a tenant that owns a subscription and has the Key Vault service principal. List `https://vault.localhost:7404`, the Key Vault listener's scheme, name and port, among the service principal's `servicePrincipalNames`, so the authority issues tokens for it. The service principal's entry in the tenant document's `servicePrincipals` looks like this:

   ```json
   {"id": "55555555-5555-4555-8555-555555555555", "appId": "cfa8b339-82a2-471a-a3c9-0fc0be7a4093",
    "servicePrincipalNames": ["cfa8b339-82a2-471a-a3c9-0fc0be7a4093", "https://vault.localhost:7404"]}
   ```

   See [Configure the vault](configure.md) for the rest of the tenant document.

4. Get a Resource Manager token from the local authority, with the scope `797f4846-ba00-4fd7-ba43-dac1f8f63013/.default` or the Resource Manager origin followed by `/.default`.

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
    "vaultUri": "https://sample-vault.vault.localhost:7404/",
    "provisioningState": "Succeeded"
  }
}
```

The vault's access policies decide which secret operations each caller may run, as they do for the [configured vault](configure.md). If you leave out `enableRbacAuthorization`, a new vault uses Azure role-based access control, as [vaults created at api-version 2026-02-01 and later do](https://learn.microsoft.com/en-us/azure/key-vault/general/access-control-default). Azure Double doesn't model role assignments, so such a vault refuses every secret request until you update it with `enableRbacAuthorization` set to `false` and an access policy.

Once a vault has `enablePurgeProtection` set to `true`, it stays on. The [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) describes the property this way: "Enabling this functionality is irreversible - that is, the property does not accept false as its value." [Key Vault recovery management](https://learn.microsoft.com/en-us/azure/key-vault/general/key-vault-recovery) says: "When purge protection is enabled, it cannot be disabled or overridden by anyone including Microsoft." An update that sends `false` answers `400 BadRequest` and leaves the vault as it was. An update that leaves the property out keeps it on. Neither source gives the error code or message, so Azure Double defines them.

## Read and delete a vault

`GET` on the same address, at the same api-version, returns `200 OK` with the vault as shown above ([Vaults - Get](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/get)).

`DELETE` on the same address removes the vault and its secrets ([Vaults - Delete](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/delete)). It answers `200 OK` when the vault existed and `204 No Content` when it didn't, both with an empty body. After that, a `GET` answers `404`, and the vault's endpoint answers every request with `404 VaultNotFound`. A new vault with the same name starts empty.

## Use the vault's endpoint

Pass `properties.vaultUri` to the client as the vault URL. The first request without a token gets a challenge that names the parent of every vault name, which the released clients accept for any vault under it:

```http
HTTP/1.1 401 Unauthorized
WWW-Authenticate: Bearer authorization="https://localhost:7402/11111111-1111-4111-8111-111111111111", resource="https://vault.localhost:7404", scope="https://vault.localhost:7404/.default"
```

The client then gets a token for `https://vault.localhost:7404/.default` and repeats the request. Secret operations work as they do on the [configured vault](README.md#what-it-emulates), and each identifier starts with the vault's own address, for example `https://sample-vault.vault.localhost:7404/secrets/sample-secret/99d5ce0269034a1d8b22e2d06180d4dc`.

Requests to the listener's own origin, such as `https://localhost:7404/`, still reach the configured vault. They don't reach a created vault. If that origin is itself a name under `vault.localhost`, such as `https://contoso.vault.localhost:7404`, you can't create a vault named `contoso`: its endpoint would be the listener's own host.

## Answers and their sources

Each answer below comes from a local test run. The Source column links the Microsoft page that describes it, or says Azure Double defines it where Microsoft documents no answer for that case.

| Request | Answer | Source |
|---|---|---|
| `PUT` a new vault | `201` with the vault | [Vaults - Create Or Update](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update), [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) |
| `PUT` an existing vault | `200` with the vault | [Vaults - Create Or Update](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update) |
| `PUT` the vault in its final state | `201` or `200` at once, with no `Location` or `Azure-AsyncOperation` header | Defined by Azure Double. The specification marks the operation as long-running; Azure Double finishes it before answering. |
| `PUT` a name another resource group or subscription holds | `409 Conflict` | Defined by Azure Double. Vault names are [globally unique](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault); the code `Conflict` is from [common deployment errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/common-deployment-errors). Azure may use a more specific code. |
| `PUT` a name whose endpoint would be the Key Vault listener's own host | `409 Conflict`, and no vault is created | Defined by Azure Double. Azure has no such host. |
| `PUT` a name that breaks the naming rules | `400 BadRequest` | [Resource name rules](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault). The message is defined by Azure Double. |
| `PUT` without `location`, `properties.tenantId` or `properties.sku`, or with a tenant other than the subscription's | `400 BadRequest` | Required properties from the [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json). The tenant check and messages are defined by Azure Double. |
| `PUT` with `enablePurgeProtection` set to `false` for a vault that has it on | `400 BadRequest`, and the vault is unchanged | The [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) and [Key Vault recovery management](https://learn.microsoft.com/en-us/azure/key-vault/general/key-vault-recovery) say the setting can't be turned off. The code and message are defined by Azure Double. |
| `GET` a vault | `200` with the vault | [Vaults - Get](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/get) |
| `GET` a vault that doesn't exist | `404 ResourceNotFound` | [Resolve resource not found errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-not-found) |
| `DELETE` a vault | `200`, empty body | [Vaults - Delete](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/delete) |
| `DELETE` a vault that doesn't exist | `204`, empty body | [Vaults - Delete](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/delete) |
| Any vault request without a valid Resource Manager token | `401 InvalidAuthenticationToken` | Defined by Azure Double. Azure Double sends no `WWW-Authenticate` header here. |
| Any vault request with a missing, repeated or other api-version | `400 UnsupportedApiVersion` | Defined by Azure Double, as for the [metadata route](../arm/README.md#what-the-cli-discovers). |
| Any vault request for a subscription outside the token's tenant | `404 SubscriptionNotFound` | [Common deployment errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/common-deployment-errors) |
| A secret request to a vault endpoint without a token | `401` with the challenge shown above | [Key Vault authentication](https://learn.microsoft.com/en-us/azure/key-vault/general/authentication-requests-and-responses) |
| A secret request to the endpoint of a vault that doesn't exist | `404 VaultNotFound` | Defined by Azure Double. |

The [HTTP tests](../../../crates/azure-double/tests/key_vault_endpoint.rs) start Azure Double and check these answers. The [released-client check](../../../tests/acceptance/key-vault-endpoint/README.md) creates, reads and deletes a vault with `Azure.ResourceManager.KeyVault` 1.5.0 and sets and reads a secret at its endpoint with `Azure.Security.KeyVault.Secrets` 4.12.0. Azure.Identity 1.21.0 with default options sent 4 instance-discovery requests to login.microsoftonline.com; in the offline test container they failed and the credential then used the local authority.

## Differences from Azure

- Azure Double doesn't model resource groups for vaults. A vault can name any resource group.
- Resource Manager role assignments aren't checked. Any valid Resource Manager token from the subscription's tenant can create, read and delete vaults.
- Deleting a vault removes it at once. Azure keeps a deleted vault for its retention period so you can recover or purge it; Azure Double serves no deleted-vault operations.
- Listing vaults, updating access policies and the other vault operations still answer `501`.
- A vault that uses Azure role-based access control refuses every secret request.
