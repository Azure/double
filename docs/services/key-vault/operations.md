# Operations

[Azure Key Vault](README.md) / Operations

What each request does and what it answers. The Key Vault listener serves the secrets data plane, and the Azure Resource Manager listener creates, reads, and deletes vaults at api-version `2026-05-15`.

## Secrets data plane

The vault implements the request and response fields of the pinned [secrets contract](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json) at API versions `7.4`, `7.5`, and `2026-04-01`. Each instance serves its configured vault and the vaults created through Resource Manager.

| Operation | What it does |
|---|---|
| [Set Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/set-secret/set-secret?view=rest-keyvault-secrets-2025-07-01) | Stores a new version of a secret. |
| [Get Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/get-secret/get-secret?view=rest-keyvault-secrets-2025-07-01) | Reads the latest or a named version. |
| [Get Secrets](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/get-secrets/get-secrets?view=rest-keyvault-secrets-2025-07-01) | Lists the secrets' metadata, without values. |
| [Get Secret Versions](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/get-secret-versions/get-secret-versions?view=rest-keyvault-secrets-2025-07-01) | Lists a secret's versions, without values. |
| [Update Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/update-secret/update-secret?view=rest-keyvault-secrets-2025-07-01) | Changes a version's properties and keeps its value. |
| [Delete Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/delete-secret/delete-secret?view=rest-keyvault-secrets-2025-07-01) | Soft-deletes a secret and keeps every version. |
| [Get Deleted Secrets](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/get-deleted-secrets/get-deleted-secrets?view=rest-keyvault-secrets-2025-07-01) | Lists the deleted secrets. |
| [Get Deleted Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/get-deleted-secret/get-deleted-secret?view=rest-keyvault-secrets-2025-07-01) | Reads a deleted secret. |
| [Recover Deleted Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/recover-deleted-secret/recover-deleted-secret?view=rest-keyvault-secrets-2025-07-01) | Restores every version of a deleted secret. |
| [Purge Deleted Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/purge-deleted-secret/purge-deleted-secret?view=rest-keyvault-secrets-2025-07-01) | Removes a deleted secret, so its name can be used again. |
| [Backup Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/backup-secret/backup-secret?view=rest-keyvault-secrets-2025-07-01) | Backs up a secret with its versions, in a local format. |
| [Restore Secret](https://learn.microsoft.com/en-us/rest/api/keyvault/secrets/restore-secret/restore-secret?view=rest-keyvault-secrets-2025-07-01) | Restores a secret from a backup into the same vault. |

### Secrets and versions

- Setting a secret creates a version. Version identifiers are 32 lowercase hexadecimal digits drawn from the instance's seeded identifier source.
- Reading selects the latest or the requested version. A `GET` or `PATCH` with a trailing slash, as the Python client sends, addresses only the latest version.
- Property updates preserve the value and omitted properties, including when a released Python client addresses the latest version with a trailing slash. An update preserves the creation time and sets the update time.
- Secret attributes include integer UTC `created` and `updated` times from the [service clock](../../management.md#service-time).
- Disabled versions deny retrieval. Secret `exp` and `nbf` properties alone don't deny retrieval, following [About Azure Key Vault secrets](https://learn.microsoft.com/en-us/azure/key-vault/secrets/about-secrets).

### Lists

- Metadata lists omit values and keep the requested API version in local continuation links. A list's last page has `"nextLink":null`.
- The vault percent-decodes each query parameter's name and value before reading it, so `maxresults=%31` asks for one item a page, `continuation=%31` starts after the first item, and `api%2Dversion=7%2E5` asks for `7.5`.

### Deleted secrets

- Deletion keeps every version and returns recovery metadata using service time. `scheduledPurgeDate` is 90 days after deletion. Recovery restores those versions. Purge removes the deleted name.
- Attributes of secrets and deleted secrets carry `recoveryLevel` and `recoverableDays`, following [the deletion recovery levels in the 7.5 contract](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/7.5/secrets.json).
- Deleted responses keep the secret's `/secrets/` identifier and expose the `/deletedsecrets/` recovery URI separately, following the [published deleted-secret example](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetDeletedSecret-example.json). A deleted-secret read returns the versioned identifier.
- The deleted-secrets list returns each identifier without a version, following the [published list example](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetDeletedSecrets-example.json).

### Backups

Backup bytes use an opaque local format. Restoring them into the same vault preserves version identifiers, values, and properties. Restore refuses bytes that don't use the local format with `400` and `Malformed backup blob`.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Request | `api-version` | None | `7.4`<br>`7.5`<br>`2026-04-01` |
| List | `maxresults` | 25 | 1 to 25 |
| Deleted secret | `recoverableDays` | 90 | 90 only |
| Deleted secret | `recoveryLevel` | `Recoverable+Purgeable` | `Recoverable` with purge protection |
| Vault | `purgeProtection` | Off | While on, deleted secrets can't be purged |

[Configure the vault](connect.md#configure-the-vault) lists the configured vault's fields.

### Tokens

A request carries a bearer token that the configured authority signs, and the vault's grants decide which secret operations each caller may run.

| Check | Accepted |
|---|---|
| Audience | The challenge resource, or the cloud's Key Vault audience<br>The Key Vault application ID `cfa8b339-82a2-471a-a3c9-0fc0be7a4093` |
| Metadata | The v1.0 or v2.0 discovery document at the authority, by the `ver` claim |
| Metadata host | `localhost`, `127.0.0.1`, or Azure Double's sign-in authority |
| Signature and claims | RS256, the issuer, the audience, the tenant, and the lifetime |
| Caller | `appid` in a v1.0 token, `azp` in a v2.0 token |
| Lifetime | The shared service clock |

- The vault reads the token's version from its `ver` claim and gets discovery for that version at the configured authority: `/{tenant}/.well-known/openid-configuration` for a v1.0 token and `/{tenant}/v2.0/.well-known/openid-configuration` for a v2.0 token. It then fetches that document's `jwks_uri`.
- It caches both for a short time, so repeated requests don't fetch them again, and picks up key rotation once the cache expires.
- Both targets must be at `localhost`, `127.0.0.1`, or the origin of the sign-in authority Azure Double serves. The vault refuses any other host before it connects.
- A vault created through Resource Manager has no configured authority and trusts that sign-in authority. Under `--addressing named` it reads the metadata at `login.<suffix>` by default, or at the address that `--authority-port` or `--authority-origin` gives the sign-in authority.
- The vault validates the RS256 signature, the issuer, the audience, the tenant, and the token's lifetime before resolving the caller through the shared directory. V1 tokens use `appid` and the v1.0 document's issuer; v2 tokens use `azp` and the v2.0 document's issuer, following [the access token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference).
- The cloud's Key Vault audience has no port: `https://vault.azure.net` by default, and `https://vault.<suffix>` with `--addressing named`. A client that asks for a Key Vault token without a challenge, such as `az account get-access-token --resource https://vault.azure.net` by default, gets a token that every vault accepts. With `--addressing named` the vault rejects `https://vault.azure.net`. [`each_clouds_vaults_accept_its_key_vault_audience_only`](../../../crates/azure-double/tests/addressing.rs#L445) checks both setups.
- The vault rejects any other audience. A missing or rejected token gets a `401` bearer challenge, and a missing operation grant gets `403`.

### Challenge

A `401` has Azure's `AKV10000` message, and its bearer challenge names an authority and a resource but no scope. The resource comes from the Key Vault listener's origin:

- For a vault whose name is under the name suffix, it's the vault's name without its first label, with the vault's port: a vault at `contoso.vault.azure-double.localhost:7404` gets `https://vault.azure-double.localhost:7404`, as a public vault at `<vault>.vault.azure.net` challenges for `https://vault.azure.net`.
- Under a wildcard origin every vault shares the origin without its `*.` label, the same value for `https://*.vault.azure-double.localhost:7404`. That's the Key Vault DNS suffix a client registers for a wildcard origin.
- A `vault.azure-double.localhost` origin gets `https://azure-double.localhost:7404`. Any other origin gets its scheme and host, such as `https://localhost`.

[Client settings](connect.md#client-settings) lists which origins pass released clients' default challenge-resource verification.

### Answer headers and bodies

An answer has the form of Azure's answer to the same request, which the [acceptance suite's recording](../../../tests/acceptance/key-vault/README.md) holds for the released .NET client.

| Header | Value |
|---|---|
| `x-ms-request-id` | A seeded GUID |
| `x-ms-client-request-id` | Returned whenever the request has one |
| `x-ms-keyvault-region` | `eastus` for the configured vault<br>A created vault's location, lowercase without spaces, such as `westus2` |
| `x-ms-keyvault-network-info` | The address family and the caller's IPv4 address<br>None for an IPv6 caller |
| `x-ms-keyvault-rbac-assignment-id` | The object ID of the grant that allowed the request, 32 hexadecimal digits |
| `x-ms-keyvault-service-version` | The service's version |
| `Cache-Control`, `Pragma`, `Expires` | `no-cache`, `no-cache`, `-1` |
| `Strict-Transport-Security` | Present |
| `X-Content-Type-Options` | `nosniff` |
| `Content-Type` | A JSON body's content type with `charset=utf-8` |

- The recorded .NET requests ask for `x-ms-client-request-id` with `x-ms-return-client-request-id: true`. The recorded Python requests don't ask and get it too.
- [`AZURE_DOUBLE_NETWORK_ADDRESS`](../../start-azure-double.md#choose-the-callers-address-that-services-report) sets the caller's address in `x-ms-keyvault-network-info` for every answer.
- Resource Manager's answers about a vault have none of the `x-ms-keyvault-*` headers.
- A JSON object's members are in Azure's order, such as `value`, `contentType`, `id`, `attributes`, and `tags` for a secret, and a deleted secret's recovery members first. The members of `tags` are in name order.
- A request without a token gets Azure's `AKV10000` message. A read or a purge of a secret that the vault doesn't have, a read of a deleted secret that it doesn't have, a read of a disabled secret, and a restore of a malformed backup get Azure's error messages. Other errors have Azure Double's own words, as [Differences from Azure](differences.md#error-messages) says.

### Refused requests

For a supported route at the configured vault name or a created vault's name, the vault checks the token and the permission before the API version. So a request without a valid token gets the bearer challenge, and a caller without the permission gets `403`, whatever the API version.

| Request | Answer |
|---|---|
| A name that no vault on the listener serves | `421`, plain text, before the token check |
| An unsupported method | `405 Method Not Allowed` |
| A keys, certificates, or unknown path | `501 Not Implemented` |
| No valid token | `401` with a bearer challenge and no `scope` |
| A caller without the permission | `403` |
| Any caller of a vault that uses Azure RBAC | `403` |
| Another API version or none | `400 BadParameter`; nothing read or changed |
| `maxresults` outside 1 to 25 | `400 BadParameter` |
| A read of a disabled version | `Forbidden` |
| A set or restore of a name whose deleted secret is recoverable | `409 Conflict`, `innererror.code` `ObjectIsDeletedButRecoverable` |
| A restore or recover while a live secret has the name | `409 Conflict`, no inner code; the live secret stays |
| A purge that purge protection refuses | `Forbidden`, no inner code |
| A restore of bytes in another format | `400` `Malformed backup blob`; nothing created |

- An authorized request at another API version, or without one, gets Azure Double's own `400` before any operation runs, so it reads and changes nothing. Its code is `BadParameter`, and its message names the requested version and the served ones, such as `Azure Double doesn't serve api-version 7.1. It serves 7.4, 7.5 and 2026-04-01, the newest.`
- The `409` for a recoverable deleted secret follows [the .NET error-response sample](https://github.com/Azure/azure-sdk-for-net/blob/main/sdk/keyvault/Azure.Security.KeyVault.Secrets/samples/Sample4_ErrorResponse.md).
- For requests routed to Key Vault, an unsupported method gets `405` and an unknown path gets `501` before Key Vault checks the configured vault name, and neither reaches the vault. Keys and certificates requests get the `501` that every unrouted request gets.

### Misdirected requests

Each instance serves one configured vault name, and the vaults created through Resource Manager. A concrete origin such as `https://localhost:7404` names the vault by its host. Under a wildcard origin such as `https://*.vault.azure-double.localhost:7404`, the configuration's `vaultName` takes the place of the `*`.

Two parts can answer a request for a supported route that names another host, each with `421 Misdirected Request` and a plain-text body:

- **The listener answers first.** A listener that serves only Key Vault at a concrete origin passes every request to the vault. A wildcard listener, or a listener that other services share, answers a request itself when it doesn't serve the request's target, such as an IP address, a name outside the wildcard, or a name other than the one the client sent in the TLS handshake. Its body names only the requested host, such as `Misdirected request: this listener doesn't serve 127.0.0.1.` The request never reaches the vault.
- **The vault answers** a request that reaches it for another vault name before the request is authorized, so it reads and changes nothing. Its body names the requested host and the vault host the instance serves, so the client knows which URL to use, such as `Misdirected request: this listener doesn't serve fabrikam.vault.azure-double.localhost. It serves contoso.vault.azure-double.localhost.`
- Under a wildcard origin, every name under the wildcard gets the vault's answer until the configuration names the vault, and the body then names only the requested host.
- A request that targets an IP address reaches the vault only through a concrete-origin listener, and the vault serves it.

## Vaults through Resource Manager

The Resource Manager listener serves these operations at api-version `2026-05-15`, the only version the vault routes accept. A request at another version, such as `2023-07-01`, answers `400 UnsupportedApiVersion`. The Key Vault listener doesn't serve Resource Manager vault operations. [Seed test data](seed.md#create-a-vault-through-resource-manager) shows how to create a vault.

| Operation | What it does |
|---|---|
| [Vaults - Create Or Update](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update) | Creates or updates a vault, at once. |
| [Vaults - Get](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/get) | Reads a vault. |
| [Vaults - Delete](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/delete) | Deletes a vault and its secrets. |

These vault and Resource Manager operations aren't served by the Key Vault listener. [Tested clients](clients.md#cases-by-client) says which listener answers each request and which return `501`:

| Operation | What it does |
|---|---|
| [Vaults - List By Resource Group](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/list-by-resource-group) | Lists a resource group's vaults. |
| [Vaults - List By Subscription](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/list-by-subscription) | Lists a subscription's vaults. |
| [Vaults - Get Deleted](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/get-deleted) | Reads a deleted vault. |
| [Vaults - Purge Deleted](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/purge-deleted) | Purges a deleted vault. |
| [Vaults - Update Access Policy](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/update-access-policy) | Updates a vault's access policies. |
| [Vaults - List](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/list) | Lists the subscription's vault resources. |
| [Client credentials access token request](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow#first-case-access-token-request-with-a-shared-secret) | `POST /{tenant}/oauth2/v2.0/token` requests a token. |
| [Fetch the OpenID configuration document](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc#fetch-the-openid-configuration-document) | `GET /{tenant}/v2.0/.well-known/openid-configuration` |
| [Validate tokens](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens#validate-tokens) | `GET /{tenant}/.well-known/openid-configuration` |
| [Azure CLI clouds](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli) | `GET /metadata/endpoints` reads the cloud's endpoints. |
| [Resource Groups - Create Or Update](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/create-or-update) | Creates or updates a resource group. |
| [Resource Groups - Get](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/get) | Reads a resource group. |
| [Subscriptions - List](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/list?view=rest-resources-2022-12-01) | Lists the subscriptions. |
| [Tenants - List](https://learn.microsoft.com/en-us/rest/api/resources/tenants/list?view=rest-resources-2022-12-01) | Lists the tenants. |
| [Resources - List](https://learn.microsoft.com/en-us/rest/api/resources/resources/list) | Lists a subscription's resources. |

Cloud discovery, `GET /metadata/endpoints`, and the resource group, subscription, and tenant operations are provided by [Azure Resource Manager](../arm/README.md). Registering a cloud doesn't create a vault.

### Vault settings

A vault keeps only settings whose behavior Azure Double provides. A create or update that asks for anything else answers `400 BadRequest` with a message that names the property, and leaves the vault, its access policies, and its secrets as they were. A `null` value counts as leaving a property out.

| Property | Accepted |
|---|---|
| `tenantId` | The subscription's tenant, in any letter case |
| `sku` | Family `A`, name `standard` or `premium` |
| `accessPolicies` | Required on every create and update; at most 1,024 |
| `enableRbacAuthorization` | `true` or `false` |
| `enablePurgeProtection` | `true` or `false`; once `true`, stays on |
| `enableSoftDelete` | `true`; every vault keeps deleted secrets |
| `softDeleteRetentionInDays` | `90`, the retention every vault uses |
| `enabledForDeployment`<br>`enabledForDiskEncryption`<br>`enabledForTemplateDeployment` | `false`; no other service reads a vault here |
| `createMode` | `default`; Azure Double keeps no deleted vaults to recover |
| `publicNetworkAccess` | `Enabled` |
| `networkAcls` | `defaultAction` `Allow`, with no IP or virtual network rules |
| `tags` | An object of strings; `null` refused |
| `vaultUri`<br>`provisioningState`<br>`privateEndpointConnections`<br>`hsmPoolResourceId` | Any; they're read-only |

- `tenantId`: the vault stores and reports the directory's spelling of the tenant ID.
- `accessPolicies` is required, as the published `VaultProperties` requires outside recovery: an array of at most 1,024 policies, the limit `VaultProperties` publishes, and `[]` for no policies. An omitted or `null` value, or a longer array, is refused.
- Each policy needs a string `tenantId`, a string `objectId`, and a `permissions` object. A policy can't have an `applicationId`: one that does grants a user only through that application (a compound identity), and a secret request here is checked by its caller's object ID alone, so it's refused.
- Every policy's `tenantId` must be the vault's tenant, and each `objectId` may appear in only one policy, as the published `AccessPolicyEntry` requires. A policy that breaks either rule is refused, even while `enableRbacAuthorization` is `true`.
- Object IDs are GUIDs, so two spellings that differ only in letter case name the same object, and a policy grants its object whichever case the directory uses.
- `permissions.secrets` can be left out, but `null` is refused. When sent, it's an array that may name `all`, `get`, `list`, `set`, `delete`, `backup`, `restore`, `recover`, and `purge`, in any letter case, the values of the published `SecretPermissions` enum. Secret permissions apply while `enableRbacAuthorization` is `false`.
- A vault here serves only secrets, so `permissions.keys`, `permissions.certificates`, and `permissions.storage` must be left out, `null`, or an empty array. Any other entry is refused rather than stored, so the policy a `GET` returns grants exactly what the vault applies.
- `networkAcls` takes `ipRules` and `virtualNetworkRules` each left out, `null`, or an empty array. Any `bypass` is accepted, because no rule applies.
- The vault reports its own `vaultUri` and `provisioningState` and leaves the other read-only properties out. `vaultUri` is a name under `vault.azure-double.localhost`, or `vault.<suffix>`, on the Key Vault listener's scheme and port.
- `tags` can be left out. When sent, they must be an object whose values are strings. Any other `tags`, or a body that isn't JSON, answers `400 BadRequest` with a message that says what to send, and an existing vault stays as it was.
- An update replaces the vault's resource and the access its secrets are served with in one step, so a secret request sees either the old settings or the new ones, never a mix.

Once a vault has `enablePurgeProtection` set to `true`, it stays on. The [specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) says: "Enabling this functionality is irreversible - that is, the property does not accept false as its value." [Key Vault recovery management](https://learn.microsoft.com/en-us/azure/key-vault/general/key-vault-recovery) says: "When purge protection is enabled, it cannot be disabled or overridden by anyone including Microsoft."

An update that sends `false` answers `400 BadRequest` and leaves the vault as it was. An update that leaves the property out keeps it on. Neither source gives the error code or message, so Azure Double defines them.

### Read and delete a vault

- `GET` on the vault's address, at the same api-version, returns `200 OK` with the vault as [Create a vault](seed.md#create-a-vault) shows.
- `DELETE` on the same address removes the vault and its secrets. It answers `200 OK` when the vault existed and `204 No Content` when it didn't, both with an empty body. After that, a `GET` answers `404`, and a new vault with the same name starts empty.
- After a delete, under a concrete listener origin, the vault's endpoint answers every request with `421 Misdirected Request`, as a name that no vault ever held does.
- Under a wildcard origin that matches the name, such as `https://*.vault.azure-double.localhost:7404`, the endpoint is answered as the configured vault answers any name: it reaches the configured vault when the name is its `vaultName`, and answers `421` otherwise.

### Use a vault's endpoint

Pass `properties.vaultUri` to the client as the vault URL. The first request without a token gets a challenge that names the parent of every vault name, which the released clients accept for any vault under it:

```http
HTTP/1.1 401 Unauthorized
WWW-Authenticate: Bearer authorization="https://localhost:7402/11111111-1111-4111-8111-111111111111", resource="https://vault.azure-double.localhost:7404"
```

The client then gets a token for `https://vault.azure-double.localhost:7404/.default` and repeats the request. Secret operations work as they do on the configured vault, including the `400 BadParameter` answer to an authorized request at a data-plane api-version the vault doesn't serve, or without one. Each identifier starts with the vault's own address, such as `https://sample-vault.vault.azure-double.localhost:7404/secrets/sample-secret/99d5ce0269034a1d8b22e2d06180d4dc`.

- Requests to the listener's own origin, such as `https://localhost:7404/`, still reach the configured vault. They don't reach a created vault.
- A name under `vault.azure-double.localhost` that no created vault holds answers `421 Misdirected Request` with a plain-text body that names the host, before any token check, because no vault on the listener serves it ([RFC 9110, section 15.5.20](https://www.rfc-editor.org/rfc/rfc9110#section-15.5.20)).
- Under a wildcard origin such as `https://*.vault.azure-double.localhost:7404`, a created vault's name reaches the created vault. Any other name the wildcard matches is answered as the configured vault answers it: the configured `vaultName` reaches the configured vault, and every other name answers `421`.
- A vault's host never moves to another vault. Creating a vault with the configured vault's `vaultName` answers `409 VaultAlreadyExists`, and configuring `vaultName` as the name of a created vault answers `400 InvalidInput`, so each keeps serving its own secrets under its own access.
- If the listener's origin is itself a name under `vault.azure-double.localhost`, such as `https://contoso.vault.azure-double.localhost:7404`, you can't create a vault named `contoso`: its endpoint would be the listener's own host.

### Vault answers

Resource Manager checks a vault request before Key Vault reads it, in this order. The first check that fails gives the answer, so a row in the table below applies only when every earlier check passes:

1. The api-version. A repeated one, or one the vault routes don't serve, gets `400 UnsupportedApiVersion` whatever the token, as test [`a_vault_api_version_is_checked_before_the_token`](../../../crates/azure-double/tests/arm_resource_groups.rs#L2428) shows.
2. The token, checked for the tenant that holds the subscription. A missing, expired, or other-tenant token gets Resource Manager's `401`. Any token that fails otherwise, a missing or expired token for a subscription no tenant holds, and a failed token on a request without an api-version get Azure Double's `501`, as the [Resource Manager tests](../../../crates/azure-double/tests/arm_resource_groups.rs) show.
3. The authorization point, which by default keeps the token check's verdict.
4. A request with a valid token and no api-version gets `400 UnsupportedApiVersion`, as test [`resource_manager_answers_api_versions_tokens_and_unserved_vault_operations`](../../../crates/azure-double/tests/key_vault_endpoint.rs#L1448) shows.
5. The subscription. With a valid token, a subscription no tenant holds gets `404 SubscriptionNotFound`, as test [`resource_manager_checks_the_caller_the_subscription_and_the_vault_document`](../../../crates/azure-double/tests/key_vault_endpoint.rs#L697) shows. The subscription's state can refuse the request.
6. The resource group. A group that doesn't exist gets `404 ResourceGroupNotFound`, and a `PUT` creates no vault.
7. Key Vault's own checks of the name and the document.

| Request | Answer | Source |
|---|---|---|
| `PUT` a new vault | `201` with the vault | [Create Or Update](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update) |
| `PUT` an existing vault | `200` with the vault | [Create Or Update](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update) |
| `PUT` the vault in its final state | At once, with no `Location` or `Azure-AsyncOperation` | Azure Double |
| `PUT` a name another group or subscription holds | `409 VaultAlreadyExists` | [Name rules](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault)<br>[Error codes](https://learn.microsoft.com/en-us/azure/key-vault/general/common-error-codes) |
| `PUT` a name whose endpoint is a listener's or the configured vault's host | `409 VaultAlreadyExists`; the configured vault keeps its endpoint | [Error codes](https://learn.microsoft.com/en-us/azure/key-vault/general/common-error-codes) |
| `PUT` a vault whose endpoint the Key Vault listener can't serve | `400 BadRequest` naming the endpoint; no vault | Azure Double |
| `PUT` a name that breaks the naming rules | `400 BadRequest` | [Name rules](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault) |
| `PUT` without `location`, `properties.tenantId`, or `properties.sku` | `400 BadRequest` | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) |
| `PUT` with a tenant other than the subscription's | `400 BadRequest` | Azure Double |
| `PUT` with `enablePurgeProtection` back to `false` | `400 BadRequest`; the vault is unchanged | [Recovery management](https://learn.microsoft.com/en-us/azure/key-vault/general/key-vault-recovery) |
| `PUT` with a setting outside [Vault settings](#vault-settings) | `400 BadRequest` naming the property; unchanged | Azure Double |
| `PUT` with a body that isn't JSON, or malformed `tags` | `400 BadRequest`; an existing vault is unchanged | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) |
| `GET` a vault | `200` with the vault | [Vaults - Get](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/get) |
| `GET` a vault that doesn't exist | `404 ResourceNotFound` | [Resource not found](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-not-found) |
| `DELETE` a vault | `200`, empty body | [Vaults - Delete](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/delete) |
| `DELETE` a vault that doesn't exist | `204`, empty body | [Vaults - Delete](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/delete) |
| A repeated or unsupported api-version | `400 UnsupportedApiVersion`, whatever the token | Azure Double |
| No api-version, with a valid token | `400 UnsupportedApiVersion` | Azure Double |
| No token, for a subscription a tenant holds | `401 AuthenticationFailed` with a challenge | [Resource Manager](../arm/operations.md#create-and-read-resource-groups) |
| An expired token, for a subscription a tenant holds | `401 ExpiredAuthenticationToken` with a challenge | [Resource Manager](../arm/operations.md#create-and-read-resource-groups) |
| A token from a tenant other than the subscription's | `401 InvalidAuthenticationTokenTenant` | [Resource Manager](../arm/operations.md#create-and-read-resource-groups) |
| A valid token for a subscription no tenant holds | `404 SubscriptionNotFound` | [Deployment errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/common-deployment-errors) |
| A missing resource group | `404 ResourceGroupNotFound`; a `PUT` creates no vault | [Resource Manager](../arm/operations.md#create-and-read-resource-groups) |
| A vault `PUT` or `DELETE` in a `Disabled` subscription | `409 ReadOnlyDisabledSubscription` | [Resource Manager](../arm/operations.md#create-and-read-resource-groups) |
| A refusal without a more specific answer | Azure Double's `501` | [Resource Manager](../arm/operations.md#create-and-read-resource-groups) |
| A token for application `797f4846-ba00-4fd7-ba43-dac1f8f63013` | Azure Double's `501` | Azure Double |
| A vault `PUT` while its group is being deleted | `409 ResourceGroupBeingDeleted`<br>`404 ResourceGroupNotFound` if the delete ends first | [Resource Manager](../arm/operations.md#delete-resource-groups) |
| Deleting a group that holds a vault | `501` until the vault is deleted | Azure Double |
| Listing vaults, deleted vaults, access policy updates | `501` | Azure Double |
| A secret request to a vault endpoint without a token | `401` with the challenge above | [Authentication](https://learn.microsoft.com/en-us/azure/key-vault/general/authentication-requests-and-responses) |
| A name under `vault.azure-double.localhost` that no vault holds | `421`, plain text naming the host, under a concrete origin | [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-15.5.20) |

- A `PUT` of the vault in its final state finishes before it answers, though the specification marks the operation as long-running.
- Vault names are [globally unique](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault), and the code `VaultAlreadyExists` is from [Azure Key Vault error codes](https://learn.microsoft.com/en-us/azure/key-vault/general/common-error-codes). The status and message are Azure Double's. A name that takes a listener's host is Azure Double's own case: Azure has no listener host or configured vault.
- The Key Vault listener can't serve a vault's endpoint when it shares its port with another host under concrete names, or when its wildcard origin isn't for `vault.azure-double.localhost`, such as `https://*.keys.localhost:7404`.
- The messages of the naming, required-property, tenant, purge-protection, and `tags` refusals are Azure Double's. The required properties and the type of `tags` come from the specification.
- Azure honors the settings outside [Vault settings](#vault-settings); Azure Double refuses them rather than report a setting it ignores.
- Azure Double's `501` also answers a write in a `Warned` subscription and any request in a `Deleted` subscription. The api-version answers are Azure Double's, as for the [metadata route](../arm/operations.md#what-the-cli-discovers).
- A vault's group segment names the group decoded and in any letter case, so a vault created under `Demo%2DGroup` keeps `demo-group` from being deleted.
- While a group's delete runs, a vault `PUT` into the group gets `409 ResourceGroupBeingDeleted` before Key Vault writes anything. A vault whose `PUT` finishes before the delete's end keeps the group, and the delete's poll gets `501`. A vault `PUT` still in progress at the delete's end gets `404 ResourceGroupNotFound`, and no vault from it stays.

The [HTTP tests](../../../crates/azure-double/tests/key_vault_endpoint.rs) start Azure Double and check these answers. The [Resource Manager coverage table](../arm/clients.md#cases-by-client) shows which released clients reach each of Resource Manager's answers on these routes, and which can't send the request.
