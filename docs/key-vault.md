# Azure Key Vault

Azure Double provides a local [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) secrets data plane on the `--key-vault-origin` HTTPS listener. Use synthetic data for development and testing only, never in production.

## Configure the listener

Import a synthetic tenant through [the shared tenant management API](management.md). Then configure the vault with `azure-double key vault configure --document vault.json --portal http://localhost:7400/ --output json`. The document has these fields:

| Field | Value |
| --- | --- |
| `tenant` | The imported tenant's synthetic ID. |
| `authority` | The test issuer's HTTP or HTTPS loopback origin, with a trailing slash. |
| `grants` | An object mapping user, service-principal object or direct-member group IDs to arrays of `set`, `get`, `list`, `delete`, `recover`, `purge`, `backup` or `restore` permissions. |
| `time` | An optional fixed UTC epoch integer for service time and token validation. Without it, the provider follows the host clock. |
| `purgeProtection` | An optional Boolean that prevents purging deleted secrets while it is `true`. |

Read the configuration with `azure-double key vault show`. Supply the returned version through `--if-match` when replacing it. Configuration changes affect subsequent requests without creating another directory store. These operations configure the emulator; the vaults unit supplies Azure Resource Manager operations.

The provider obtains discovery from `/{tenant}/v2.0/.well-known/openid-configuration` at the configured authority, then fetches that document's `jwks_uri`. Both targets must be local. It validates RS256 signatures, the issuer, the vault resource audience, tenant and token lifetime before resolving the caller through the shared directory. Missing or rejected tokens receive a `401` Bearer challenge; missing operation grants receive `403`. V1 tokens use `appid` and the `https://sts.windows.net/{tenant}/` issuer; v2 tokens use `azp` and the discovery issuer, following [the access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference). Local issuer substitution is for emulator tests only.

## Secret state

The provider implements the request and response fields in the pinned [secrets contract](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json) for API versions `7.4`, `7.5` and `2026-04-01`. Setting a secret creates a version; reading selects the latest or requested version. Property updates preserve the value and omitted properties. Metadata lists omit values and retain the requested API version in local continuation links.

Disabled versions deny retrieval. Secret `exp` and `nbf` properties alone do not deny retrieval, following [About Azure Key Vault secrets](https://learn.microsoft.com/en-us/azure/key-vault/secrets/about-secrets). Deletion retains every version and returns recovery metadata using service time. Recovery restores those versions. Purge removes the deleted name. Backup bytes use an opaque local emulator format; restoring them into the same vault preserves version identifiers, values and properties. Azure backup interoperability is not implemented.

The tests under `tests/acceptance/key-vault/` target `azure-keyvault-secrets` `4.7.0` and `4.12.0`, and `Azure.Security.KeyVault.Secrets` `4.12.0`. Their issuer generates RSA keys in memory, serves discovery and signing keys over HTTP, and serves the SDK's token endpoint over HTTPS. The issuer validates its SDK tokens with `Microsoft.IdentityModel.JsonWebTokens` `8.23.0`, fetching discovery and its `jwks_uri` before checking signatures, issuer, audience and lifetime. The tests keep token validity within host-time bounds and set service time explicitly. HTTPS tests export the product's installation root and keep certificate validation enabled. The public HTTP backup regressions also need the .NET 10 SDK for their test issuer.

The .NET permission test uses separate application principals for the caller and an observer. For each secret operation it seeds independent state, checks the denied request, compares every active version and deleted-secret response through the observer, then grants the required permission and checks the result. The deleted-secret error test deletes 2 versions before checking `RequestFailedException`. Retry tests create rules through `azure-double fault set` with `Retry-After: 0` and check 4 status attempts without imposing a delay.

## Client settings

For this data-plane unit, local HTTPS clients may use the documented [`verify_challenge_resource=False` option](https://github.com/Azure/azure-sdk-for-python/blob/9030ffbf15e91548d736952546a2d881a77f2e36/sdk/keyvault/azure-keyvault-secrets/azure/keyvault/secrets/_shared/client_base.py) or [`DisableChallengeResourceVerification` option](https://github.com/Azure/azure-sdk-for-net/blob/fb1d070c608ad8b8696470024a2bb100e3565142/sdk/keyvault/Azure.Security.KeyVault.Secrets/src/SecretClientOptions.cs). These tests do not establish compatibility with default vault-host verification. Keep the exception confined to local tests.

## Not implemented

- `dotnet-secret-lifecycle-current` and `dotnet-secret-lifecycle-seven-five` await review of their page-size requirement. The pinned client's [collection result](https://github.com/Azure/azure-sdk-for-net/blob/fb1d070c608ad8b8696470024a2bb100e3565142/sdk/keyvault/Azure.Security.KeyVault.Secrets/src/Generated/CollectionResults/KeyVaultSecretsClientGetSecretsAsyncCollectionResultOfT.cs) accepts `pageSizeHint` but builds requests with `_maxresults`, which [SecretClient](https://github.com/Azure/azure-sdk-for-net/blob/fb1d070c608ad8b8696470024a2bb100e3565142/sdk/keyvault/Azure.Security.KeyVault.Secrets/src/SecretClient.cs) sets to `default`. A hint of 1 does not request `maxresults=1`.
- `python-secret-lifecycle-current` and `python-secret-lifecycle-seven-four` await review of `results_per_page=1`. Both pinned releases consume `max_page_size`, not `results_per_page`: see the [4.12.0 client source](https://github.com/Azure/azure-sdk-for-python/blob/9030ffbf15e91548d736952546a2d881a77f2e36/sdk/keyvault/azure-keyvault-secrets/azure/keyvault/secrets/_client.py) and [4.7.0 client source](https://github.com/Azure/azure-sdk-for-python/blob/365232a9df78dbe84911fb717e0687d4363495b2/sdk/keyvault/azure-keyvault-secrets/azure/keyvault/secrets/_client.py). A result from `max_page_size` does not establish the locked action.
- `token-version-and-audience-matrix` remains open because its validation record leaves the complete audience and issuer matrix undetermined. The v1 resource and application-ID audiences required by the operator are covered by the named regression test.
- `disabled-secret-error-and-reenable` remains open because its validation record does not establish the disabled-secret HTTP error or latest-version selection behavior.
- `missing-and-unsupported-api-version-errors` remains open because its validation record does not establish the proprietary error responses.
- `rbac-and-transitive-group-authorization` remains open because its validation record does not establish group evaluation or RBAC role mapping.
- `backup-portability-and-invalid-backup-errors` remains open because its validation record does not establish backup interoperability or the complete malformed-input contract.
- `portal-cli-and-sdk-share-secret-state` remains open because its validation record does not establish local portal and CLI controls.

See [the certificate commands](cli.md#manage-the-installation-root) for process-local certificate setup.
