# Configure the Key Vault listener

Import a synthetic tenant through [the shared tenant management API](../../management.md). Then configure the vault with `azure-double key vault configure --document vault.json --portal http://localhost:7400/ --output json`. The document has these fields:

| Field | Value |
| --- | --- |
| `tenant` | The imported tenant's synthetic ID. |
| `authority` | The test issuer's HTTP or HTTPS origin at `localhost` or `127.0.0.1`, with a trailing slash. Discovery and signing-key requests use IPv4 loopback. IPv6 origins such as `http://[::1]:7402/` are rejected at configuration time. |
| `grants` | An object mapping user, service-principal object or direct-member group IDs to arrays of `set`, `get`, `list`, `delete`, `recover`, `purge`, `backup` or `restore` permissions. |
| `purgeProtection` | An optional Boolean that prevents purging deleted secrets while it is `true`. |
| `vaultName` | The one vault name the instance serves. Under a wildcard Key Vault origin such as `https://*.vault.azure-double.localhost:7404`, it's required and takes the place of the `*`, so `contoso` serves `contoso.vault.azure-double.localhost`. It follows [Azure's vault naming rules](https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault): 3 to 24 letters, digits and hyphens that start with a letter, end with a letter or digit, and have no consecutive hyphens, in any case. Under a concrete origin the origin's host names the vault, so `vaultName` is optional and, when given, equals the host's first label, such as `localhost` for `https://localhost:7404`. |

Key Vault has no per-vault time override: service time and token validation always follow the shared service clock, the same clock every other provider uses. Set the shared service clock to a Key Vault token's and a Graph token's expiration time (`exp`) or later with one `azure-double time set` command to make both Key Vault and [Microsoft Graph](https://learn.microsoft.com/graph/overview) reject them. The [service time test](../../../crates/azure-double/tests/key_vault_service_time.rs) checks it.

Read the configuration with `azure-double key vault show`. Supply the returned version through `--if-match` when replacing it. Configuration changes affect subsequent requests without creating another directory store. These commands configure the emulator. See [provider differences](README.md#differences-from-azure) for the boundary between local configuration and Azure Resource Manager.

For an HTTPS authority, the provider trusts what Azure Double trusts, as [Call another host](../../providers.md#call-another-host) describes. The vault configuration has no certificate setting of its own. A document with an `authorityCertificate` field is refused with `400` and a message that says to remove it and start Azure Double with `--trust-root` naming the authority's root, and that `--trust-root` needs at least one HTTPS listener. On an instance whose listeners all serve HTTP, also choose one with an origin option, such as `--key-vault-origin`. The HTTPS authority test runs without an environment root and checks discovery, signing-key retrieval and a released-client secret request.

The provider obtains discovery from `/{tenant}/v2.0/.well-known/openid-configuration` at the configured authority, then fetches that document's `jwks_uri`, caching both for a short time-to-live so repeated requests don't refetch them, while still picking up key rotation once the cache expires. Both targets must be local. It validates RS256 signatures, the issuer, the vault resource audience, tenant and token lifetime before resolving the caller through the shared directory. Missing or rejected tokens receive a `401` Bearer challenge; missing operation grants receive `403`. V1 tokens use `appid` and the `https://sts.windows.net/{tenant}/` issuer; v2 tokens use `azp` and the discovery issuer, following [the access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference). Local issuer substitution is for emulator tests only.

## Client settings

`Azure.Security.KeyVault.Secrets` 4.12.0 and `azure-keyvault-secrets` 4.12.0 keep their default challenge-resource verification against a `vault.azure-double.localhost` origin. Against a vault named under a wildcard origin, `azure-keyvault-secrets` 4.12.0 keeps it too; that case isn't tested with the .NET client. Both clients accept a challenge only when the vault's host ends with a dot followed by the challenge resource's host:

| Vault origin | Challenge resource | Default verification |
| --- | --- | --- |
| `https://vault.azure-double.localhost:7404` | `https://azure-double.localhost:7404` | Accepts the challenge |
| `https://*.vault.azure-double.localhost:7404` with `vaultName` `contoso`, at `https://contoso.vault.azure-double.localhost:7404` | `https://vault.azure-double.localhost:7404`, the wildcard's host without its `*.` label | Accepts the challenge; tested with the Python client only |
| `https://localhost:7404` or `https://127.0.0.1:7404` | `https://localhost` or `https://127.0.0.1` | Refuses the challenge |

To use the accepted form, start the listener with `--key-vault-origin https://vault.azure-double.localhost:7404` and a `--host-certificate` whose certificate covers `vault.azure-double.localhost`, and trust that certificate in the client. The client must connect that name to the loopback address. The acceptance tests supply a socket transport for this, as the [provider guide](README.md#point-a-client-at-the-emulator) describes. Whether a client's default transport resolves the name is platform-dependent and isn't tested. Under the default wildcard origin `https://*.vault.azure-double.localhost` with no `--host-certificate` for it, the listener presents a leaf from the installation root, so [trust the installation root](../../cli.md#manage-the-installation-root) and use the vault name in place of the `*`; the Python test `test_python_wildcard_vault_names` checks it with default verification. Any other wildcard, such as `https://*.keys.localhost`, and any wildcard you give a `--host-certificate`, presents that certificate instead, so trust its issuer, as [the host certificate instructions](../../start-azure-double.md#serve-a-listener-over-https) describe.

Leave `DisableChallengeResourceVerification` (.NET) and `verify_challenge_resource` (Python) at their defaults. The acceptance tests don't set them.

The Python client-secret tests use the released `ClientSecretCredential` with a synthetic local OpenID Connect authority at `https://localhost:<port>/dstsv2/<tenant>`. MSAL Python 1.40.0 recognizes that authority path and retrieves its local discovery document, then validates the document's issuer before using the token endpoint, as its [authority selection](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/application.py) and [issuer validation](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py) implement. The credential still uses the client-credentials grant. Neither `disable_instance_discovery` nor a replacement credential is used. A mismatched issuer, an untrusted certificate root and a wrong TLS hostname each fail before a token request.

This configuration validates the local OpenID Connect authority's issuer. MSAL Python doesn't run Microsoft Entra instance discovery for an OpenID Connect authority, so those tests don't show membership in Microsoft's cloud authority list. The .NET client-secret tests don't record whether MSAL.NET 4.90.0 uses its instance-discovery fallback.

The [certificate tests](../entra/README.md#certificate-client-credentials) use Azure Double's sign-in listener. They record a discovery attempt with no response before MSAL.NET continues. Python stops during discovery. Neither result establishes Microsoft cloud instance validation.

See [the certificate commands](../../cli.md#manage-the-installation-root) for process-local certificate setup.
