# Configure the Key Vault listener

Import a synthetic tenant through [the shared tenant management API](../../management.md). Then configure the vault with `azure-double key vault configure --document vault.json --portal http://localhost:7400/ --output json`. The document has these fields:

<!-- table:configure-the-key-vault-listener:start -->
| Field | Summary | Details |
| --- | --- | --- |
| `tenant` | The imported tenant's synthetic ID. | [Details](configure.yaml#L20) |
| `authority` | The test issuer's loopback origin or Azure Double's sign-in origin. | [Details](configure.yaml#L23) |
| `grants` | Maps user, service principal or group IDs to secret permissions. | [Details](configure.yaml#L26) |
| `purgeProtection` | Optional; prevents purging deleted secrets while `true`. | [Details](configure.yaml#L29) |
| `vaultName` | The one vault name the instance serves; required under a wildcard origin. | [Details](configure.yaml#L32) |
<!-- table:configure-the-key-vault-listener:end -->

Key Vault has no per-vault time override: service time and token validation always follow the shared service clock, the same clock every other provider uses. Set the shared service clock to a Key Vault token's and a Graph token's expiration time (`exp`) or later with one `azure-double time set` command to make both Key Vault and [Microsoft Graph](https://learn.microsoft.com/graph/overview) reject them. The [service time test](../../../crates/azure-double/tests/key_vault_service_time.rs) checks it.

Read the configuration with `azure-double key vault show`. Supply the returned version through `--if-match` when replacing it. Configuration changes affect subsequent requests without creating another directory store. These commands configure the emulator. See [provider differences](README.md#differences-from-azure) for the boundary between local configuration and Azure Resource Manager.

For an HTTPS authority, the provider trusts what Azure Double trusts, as [Call another host](../../providers.md#call-another-host) describes. The vault configuration has no certificate setting of its own. A document with an `authorityCertificate` field is refused with `400` and a message that says to remove it and start Azure Double with `--trust-root` naming the authority's root, and that `--trust-root` needs at least one HTTPS listener. On an instance whose listeners all serve HTTP, also choose one with an origin option, such as `--key-vault-origin`. The HTTPS authority test runs without an environment root and checks discovery, signing-key retrieval and a released-client secret request.

The provider reads the token's version from its `ver` claim and obtains discovery for that version at the configured authority, `/{tenant}/.well-known/openid-configuration` for a v1.0 token and `/{tenant}/v2.0/.well-known/openid-configuration` for a v2.0 token, then fetches that document's `jwks_uri`, caching both for a short time-to-live so repeated requests don't refetch them, while still picking up key rotation once the cache expires. Both targets must be at `localhost`, `127.0.0.1` or the origin of the sign-in authority Azure Double serves; the provider refuses any other host before it connects. A vault created through the Resource Manager has no configured authority and trusts that sign-in authority, so under `--addressing named` it reads the metadata at `login.<suffix>` by default, or at the address `--authority-port` or `--authority-origin` gives the sign-in authority. It validates RS256 signatures, the issuer, the vault resource audience, tenant and token lifetime before resolving the caller through the shared directory. Missing or rejected tokens receive a `401` Bearer challenge; missing operation grants receive `403`. V1 tokens use `appid` and the v1.0 document's issuer; v2 tokens use `azp` and the v2.0 document's issuer, following [the access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference). Microsoft.IdentityModel's `AadIssuerValidator` makes the same split for the issuer only: it [reads the token's version from its issuer](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L477-L488) and [reads v1.0 metadata at the authority without `/v2.0`](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L362-L368). Which metadata Azure Key Vault itself reads isn't published, so this choice, reading the version from `ver`, taking the signing keys from the same document, and reading it from the configured authority are the emulator's own. Local issuer substitution is for emulator tests only.

## Client settings

`Azure.Security.KeyVault.Secrets` 4.12.0 and `azure-keyvault-secrets` 4.12.0 keep their default challenge-resource verification against a `vault.azure-double.localhost` origin. Against a vault named under a wildcard origin, `azure-keyvault-secrets` 4.12.0 keeps it too; that case isn't tested with the .NET client. Both clients accept a challenge only when the vault's host ends with a dot followed by the challenge resource's host:

<!-- table:client-settings:start -->
| Vault origin | Summary | Details |
| --- | --- | --- |
| `https://vault.azure-double.localhost:7404` | Challenge resource `https://azure-double.localhost:7404`; accepted. | [Details](configure.yaml#L38) |
| `https://*.vault.azure-double.localhost:7404`, `vaultName` `contoso` | Challenge resource is the wildcard's host without `*.`; tested in Python only. | [Details](configure.yaml#L42) |
| `https://localhost:7404` or `https://127.0.0.1:7404` | Challenge resource `https://localhost` or `https://127.0.0.1`; refused. | [Details](configure.yaml#L47) |
<!-- table:client-settings:end -->

To use the accepted form, start the listener with `--key-vault-origin https://vault.azure-double.localhost:7404` and a `--host-certificate` whose certificate covers `vault.azure-double.localhost`, and trust that certificate in the client. The client must connect that name to the loopback address. The acceptance tests supply a socket transport for this, as the [provider guide](README.md#point-a-client-at-the-emulator) describes. Whether a client's default transport resolves the name is platform-dependent and isn't tested. Under the default wildcard origin `https://*.vault.azure-double.localhost` with no `--host-certificate` for it, the listener presents a leaf from the installation root, so [trust the installation root](../../cli.md#manage-the-installation-root) and use the vault name in place of the `*`; the Python test `test_python_wildcard_vault_names` checks it with default verification. Any other wildcard, such as `https://*.keys.localhost`, and any wildcard you give a `--host-certificate`, presents that certificate instead, so trust its issuer, as [the host certificate instructions](../../start-azure-double.md#serve-a-listener-over-https) describe.

Leave `DisableChallengeResourceVerification` (.NET) and `verify_challenge_resource` (Python) at their defaults. The acceptance tests don't set them.

The Python client-secret tests use the released `ClientSecretCredential` with a synthetic local OpenID Connect authority at `https://localhost:<port>/dstsv2/<tenant>`. MSAL Python 1.40.0 recognizes that authority path and retrieves its local discovery document, then validates the document's issuer before using the token endpoint, as its [authority selection](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/application.py) and [issuer validation](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py) implement. The credential still uses the client-credentials grant. Neither `disable_instance_discovery` nor a replacement credential is used. A mismatched issuer, an untrusted certificate root and a wrong TLS hostname each fail before a token request.

This configuration validates the local OpenID Connect authority's issuer. MSAL Python doesn't run Microsoft Entra instance discovery for an OpenID Connect authority, so those tests don't show membership in Microsoft's cloud authority list. The .NET client-secret tests don't record whether MSAL.NET 4.90.0 uses its instance-discovery fallback.

The [certificate tests](../entra/README.md#certificate-client-credentials) use Azure Double's sign-in listener. They record a discovery attempt with no response before MSAL.NET continues. Python stops during discovery. Neither result establishes Microsoft cloud instance validation.

See [the certificate commands](../../cli.md#manage-the-installation-root) for process-local certificate setup.
