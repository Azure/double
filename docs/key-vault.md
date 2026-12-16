# Azure Key Vault

Azure Double provides a local [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) secrets data plane on the `--key-vault-origin` HTTPS listener. Use synthetic data for development and testing only, never in production.

## Configure the listener

Import a synthetic tenant through [the shared tenant management API](management.md). Then configure the vault with `azure-double key vault configure --document vault.json --portal http://localhost:7400/ --output json`. The document has these fields:

| Field | Value |
| --- | --- |
| `tenant` | The imported tenant's synthetic ID. |
| `authority` | The test issuer's HTTP or HTTPS origin at `localhost` or `127.0.0.1`, with a trailing slash. Discovery and signing-key requests use IPv4 loopback. IPv6 origins such as `http://[::1]:7402/` are rejected at configuration time. |
| `authorityCertificate` | The PEM-encoded root certificate for an HTTPS authority. The provider uses this value when it fetches discovery metadata and signing keys. |
| `grants` | An object mapping user, service-principal object or direct-member group IDs to arrays of `set`, `get`, `list`, `delete`, `recover`, `purge`, `backup` or `restore` permissions. |
| `purgeProtection` | An optional Boolean that prevents purging deleted secrets while it is `true`. |

Key Vault has no per-vault time override: service time and token validation always follow the shared service clock, the same clock every other provider uses.

Read the configuration with `azure-double key vault show`. Supply the returned version through `--if-match` when replacing it. Configuration changes affect subsequent requests without creating another directory store. These commands configure the emulator. Azure Double serves no Azure Resource Manager vault operations: the Resource Manager listener answers `501` to every request, as [the service catalog](supported-functionality.md#services) shows.

The provider reads the authority's public certificate only from `authorityCertificate`. The HTTPS authority test runs without an environment root and checks discovery, signing-key retrieval and a released-client secret request.

The provider obtains discovery from `/{tenant}/v2.0/.well-known/openid-configuration` at the configured authority, then fetches that document's `jwks_uri`, caching both for a short time-to-live so repeated requests don't refetch them, while still picking up key rotation once the cache expires. Both targets must be local. It validates RS256 signatures, the issuer, the vault resource audience, tenant and token lifetime before resolving the caller through the shared directory. Missing or rejected tokens receive a `401` Bearer challenge; missing operation grants receive `403`. V1 tokens use `appid` and the `https://sts.windows.net/{tenant}/` issuer; v2 tokens use `azp` and the discovery issuer, following [the access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference). Local issuer substitution is for emulator tests only.

The 401 Bearer challenge's `resource` and `scope`, and the audience the vault accepts, come from the `--key-vault-origin` listener origin rather than a fixed `https://vault.azure.net`. For an origin under `azure-double.localhost`, such as `https://vault.azure-double.localhost:7404`, the resource is the parent origin, `https://azure-double.localhost:7404`. For any other origin, such as `https://localhost:7404`, the resource is the origin's scheme and host, `https://localhost`. [Client settings](#client-settings) explains which origins pass a released client's default challenge-resource verification.

## Secret state

The provider implements the request and response fields in the pinned [secrets contract](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json) for API versions `7.4`, `7.5` and `2026-04-01`. Setting a secret creates a version; reading selects the latest or requested version. Version identifiers are 32 lowercase hexadecimal digits drawn from the instance's seeded identifier source. Property updates preserve the value and omitted properties, including when a released Python client addresses the latest version with a trailing slash. Metadata lists omit values and retain the requested API version in local continuation links. A list request's `maxresults` must be from 1 to 25. Any other value gets `400` with code `BadParameter`.

Disabled versions deny retrieval. Secret `exp` and `nbf` properties alone do not deny retrieval, following [About Azure Key Vault secrets](https://learn.microsoft.com/en-us/azure/key-vault/secrets/about-secrets). Deletion retains every version and returns recovery metadata using service time. Recovery restores those versions. Purge removes the deleted name. Attributes of secrets and deleted secrets carry `recoveryLevel` and `recoverableDays`: `Recoverable` with purge protection enabled and `Recoverable+Purgeable` otherwise, and `90` days, following [the deletion recovery levels in the 7.5 contract](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/7.5/secrets.json). While a deleted secret is recoverable, setting or restoring a secret with its name returns `409 Conflict` with `innererror.code` `ObjectIsDeletedButRecoverable`, as [the .NET error-response sample](https://github.com/Azure/azure-sdk-for-net/blob/main/sdk/keyvault/Azure.Security.KeyVault.Secrets/samples/Sample4_ErrorResponse.md) describes. Backup bytes use an opaque local emulator format; restoring them into the same vault preserves version identifiers, values and properties. Restoring a backup, or recovering a name, while a live secret has that name returns `409 Conflict` and leaves the live secret unchanged. Azure backup interoperability is not implemented.

Secret attributes include integer UTC `created` and `updated` times from the service clock. Property updates preserve creation time and set update time. Deleted responses retain the secret's `/secrets/` identifier and expose the `/deletedsecrets/` recovery URI separately, following the [published deleted-secret example](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetDeletedSecret-example.json). A deleted-secret read returns the versioned identifier. The deleted-secrets list returns each identifier without a version, following the [published list example](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetDeletedSecrets-example.json).

The provider accepts the listener-derived audience and its application ID alias in signed v1 and v2 bearer tokens, the same alias the real service accepts alongside its own audience. Invalid signatures, issuers, tenants, audiences and lifetimes receive `401` without changing secret state. Restore rejects bytes that do not use the local backup format with `400` and `Malformed backup blob`.

The tests under `tests/acceptance/key-vault/` target `azure-keyvault-secrets` `4.12.0` and `Azure.Security.KeyVault.Secrets` `4.12.0`. Their issuer generates RSA keys in memory, serves discovery and signing keys over HTTP, and serves the SDK's token endpoint over HTTPS. The issuer validates its SDK tokens with `Microsoft.IdentityModel.JsonWebTokens` `8.23.0`, fetching discovery and its `jwks_uri` before checking signatures, issuer, audience and lifetime. The tests keep token validity within host-time bounds against the shared service clock, with no per-vault time override. HTTPS tests export the product's installation root and keep certificate validation enabled. The Python tests start the .NET test project's issuer, so they need that project built with the .NET 10 SDK. The HTTP backup tests in [key_vault_backup.rs](../crates/azure-double/tests/key_vault_backup.rs) take their tokens from the product's own authority and don't need .NET.

The acceptance tests start the listener at `https://vault.azure-double.localhost:0` with a synthetic `--host-certificate` for that name. Each client gets a socket transport that connects only to the loopback address and keeps the URL, `Host` header, TLS server name and certificate validation unchanged. The transport refuses names outside `localhost` and `.localhost` and addresses outside loopback before any DNS lookup. The tests make no hosts-file or DNS change.

The .NET permission test uses separate caller and observer principals. For each secret operation it seeds independent state, checks the denied request, compares every active version and deleted-secret response through the observer, then grants the required permission and checks the result. It repeats the operations for a direct user and a service principal, and checks a direct-group GET grant. The missing-secret test checks an absent name, sets it, then reads its value and the successful GET's request ID. Retry tests create rules through `azure-double fault set` with `Retry-After: 1`, clear the fault during the pending client call, and compare the returned version, value and properties.

The .NET lifecycle, deletion, backup and pagination tests run independently with API versions `7.4`, `7.5` and `2026-04-01`. Default metadata pages contain at most 25 items; the .NET test seeds 30 matching items to exercise continuations. The Python pagination test requests `maxresults=2`, checks metadata-only pages, and follows local continuations until termination. Separate .NET tests exercise disabled-secret updates, the listener-derived audience and the Key Vault application ID alias for v1 and v2 tokens, malformed backups, and rejection of invalid bearer tokens without state changes.

The released Python and .NET clients refuse bearer authentication over an HTTP vault origin. Successful client scenarios use the local HTTPS listener with certificate validation enabled.

## Client settings

`Azure.Security.KeyVault.Secrets` 4.12.0 and `azure-keyvault-secrets` 4.12.0 keep their default challenge-resource verification against a `vault.azure-double.localhost` origin. Both clients accept a challenge only when the vault's host ends with a dot followed by the challenge resource's host:

| Vault origin | Challenge resource | Default verification |
| --- | --- | --- |
| `https://vault.azure-double.localhost:7404` | `https://azure-double.localhost:7404` | Accepts the challenge |
| `https://localhost:7404` or `https://127.0.0.1:7404` | `https://localhost` or `https://127.0.0.1` | Refuses the challenge |

To use the accepted form, start the listener with `--key-vault-origin https://vault.azure-double.localhost:7404` and a `--host-certificate` whose certificate covers `vault.azure-double.localhost`, and trust that certificate in the client. The client must connect that name to the loopback address. The acceptance tests supply a socket transport for this, as the previous section describes. Whether a client's default transport resolves the name is platform-dependent and isn't tested.

Leave `DisableChallengeResourceVerification` (.NET) and `verify_challenge_resource` (Python) at their defaults. The acceptance tests don't set them.

The Python tests use the released `ClientSecretCredential` with a synthetic local OpenID Connect authority at `https://localhost:<port>/dstsv2/<tenant>`. MSAL Python 1.40.0 recognizes that authority path and retrieves its local discovery document, then validates the document's issuer before using the token endpoint, as its [authority selection](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/application.py) and [issuer validation](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py) implement. The credential still uses the client-credentials grant. Neither `disable_instance_discovery` nor a replacement credential is used. A mismatched issuer, an untrusted certificate root and a wrong TLS hostname each fail before a token request.

This configuration validates the local OpenID Connect authority's issuer. MSAL Python doesn't run Microsoft Entra instance discovery for an OpenID Connect authority, so the Python tests don't show membership in Microsoft's cloud authority list. The .NET run doesn't record whether MSAL.NET 4.90.0 used its instance-discovery fallback, so that run doesn't establish successful Microsoft cloud instance validation either.

## Not implemented

- Advanced group, overage, RBAC inheritance and cross-tenant authorization remain open: the shared directory API doesn't establish Key Vault's behavior for nested groups, group overage or role-based access control.
- Azure Key Vault's own metadata-selection algorithm for v1 and v2 tokens remains open: general Microsoft token-validation guidance doesn't establish it, so the vault validates against the configured authority's discovery metadata and signing keys instead. Audience-alias acceptance is tested separately.
- Vault management and resource groups aren't served: the Resource Manager listener answers `501`. The Azure CLI isn't a supported client of this provider.

## Unknown behavior

- An omitted or unsupported `api-version` has no documented, testable error contract. Rather than invent one, the vault accepts the request instead of rejecting it.

See [the certificate commands](cli.md#manage-the-installation-root) for process-local certificate setup.
