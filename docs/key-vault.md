# Azure Key Vault

Azure Double provides a local [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) secrets data plane on the `--key-vault-origin` HTTPS listener. Use synthetic data for development and testing only, never in production.

## Configure the listener

Import a synthetic tenant through [the shared tenant management API](management.md). Then configure the vault with `azure-double key vault configure --document vault.json --portal http://localhost:7400/ --output json`. The document has these fields:

| Field | Value |
| --- | --- |
| `tenant` | The imported tenant's synthetic ID. |
| `authority` | The test issuer's HTTP or HTTPS loopback origin, with a trailing slash. |
| `authorityCertificate` | The issuer's public PEM root certificate when its origin uses HTTPS. |
| `grants` | An object mapping user, service-principal object or direct-member group IDs to arrays of `set`, `get`, `list`, `delete`, `recover`, `purge`, `backup` or `restore` permissions. |
| `time` | An optional fixed UTC epoch integer for service time and token validation. Without it, the provider follows the host clock. |

Read the configuration with `azure-double key vault show`. Supply the returned version through `--if-match` when replacing it. Configuration changes affect subsequent requests without creating another directory store. These operations configure the emulator; the vaults unit supplies Azure Resource Manager operations.

The provider obtains discovery from `/{tenant}/v2.0/.well-known/openid-configuration` at the configured authority, then fetches that document's `jwks_uri`. Both targets must be local. It validates RS256 signatures, the issuer, the vault resource audience, tenant and token lifetime before resolving the caller through the shared directory. Missing or rejected tokens receive a `401` Bearer challenge; missing operation grants receive `403`. V1 tokens use `appid` and the `https://sts.windows.net/{tenant}/` issuer; v2 tokens use `azp` and the discovery issuer, following [the access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference). Local issuer substitution is for emulator tests only.

## Secret state

The provider implements the request and response fields in the pinned [secrets contract](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json) for API versions `7.4`, `7.5` and `2026-04-01`. Setting a secret creates a version; reading selects the latest or requested version. Property updates preserve the value and omitted properties. Metadata lists omit values and retain the requested API version in local continuation links.

Disabled versions deny retrieval. Secret `exp` and `nbf` properties alone do not deny retrieval, following [About Azure Key Vault secrets](https://learn.microsoft.com/en-us/azure/key-vault/secrets/about-secrets). Deletion retains every version and returns recovery metadata using service time. Recovery restores those versions. Purge removes the deleted name. Backup bytes use an opaque local emulator format; restoring them into the same vault preserves version identifiers, values and properties. Azure backup interoperability is not implemented.

The tests under `tests/acceptance/key-vault/` use `azure-keyvault-secrets` `4.7.0` and `4.12.0`, and `Azure.Security.KeyVault.Secrets` `4.12.0`. Their issuer generates RSA keys in memory and serves discovery and signing keys over HTTP. HTTPS tests export the product's installation root and keep certificate validation enabled. The public HTTP backup regressions also need the .NET 10 SDK for their test issuer.

## Client settings

For this data-plane unit, local HTTPS clients may use the documented [`verify_challenge_resource=False` option](https://github.com/Azure/azure-sdk-for-python/blob/9030ffbf15e91548d736952546a2d881a77f2e36/sdk/keyvault/azure-keyvault-secrets/azure/keyvault/secrets/_shared/client_base.py) or [`DisableChallengeResourceVerification` option](https://github.com/Azure/azure-sdk-for-net/blob/fb1d070c608ad8b8696470024a2bb100e3565142/sdk/keyvault/Azure.Security.KeyVault.Secrets/src/SecretClientOptions.cs). These tests do not establish compatibility with default vault-host verification. Keep the exception confined to local tests.

## Not implemented

- The .NET `secret-version-lifecycle-stable` and `soft-delete-lifecycle-stable` expectations need scenario review: the pinned client's [secret collection](https://github.com/Azure/azure-sdk-for-net/blob/fb1d070c608ad8b8696470024a2bb100e3565142/sdk/keyvault/Azure.Security.KeyVault.Secrets/src/Generated/CollectionResults/KeyVaultSecretsClientGetSecretsAsyncCollectionResultOfT.cs) and [deleted-secret collection](https://github.com/Azure/azure-sdk-for-net/blob/fb1d070c608ad8b8696470024a2bb100e3565142/sdk/keyvault/Azure.Security.KeyVault.Secrets/src/Generated/CollectionResults/KeyVaultSecretsClientGetDeletedSecretsAsyncCollectionResultOfT.cs) ignore `pageSizeHint`, so they do not send the required `maxresults=1`. The tests retain their fixed expectations.
- `version-one-token-metadata-selection` remains open because its validation record leaves metadata selection undetermined; the separate v1 regression does not resolve that record.
- `vault-application-id-audience` remains open because application-ID audience acceptance is not tested by the locked v2 case.
- `unsupported-api-version-error` remains open because the validation record does not establish the service's proprietary error details.
- `rbac-and-transitive-grant-semantics` remains open because nested groups and RBAC role mapping remain open questions in the scenario.
- `portal-cli-api-state-agreement` remains open because Azure CLI and portal composition belongs to the Key Vault vaults unit.
- `proprietary-errors-and-request-identifiers` remains open because the scenario leaves exact proprietary error and request-ID behavior undetermined.
- Released-client acceptance and reference validation against Azure remain open. No Azure reference run is authorized.
- Vault management, Azure CLI composition, default vault-host verification, RBAC, nested-group policy evaluation, keys and certificates are outside this data-plane unit.

See [the certificate commands](cli.md#manage-the-installation-root) for process-local certificate setup.
