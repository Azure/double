# Connect a client

[Azure Key Vault](README.md) / Connect a client

Start the vault over HTTPS, configure it, and point a released secrets, keys, or certificates client at it.

## Shared setup

The Key Vault listener speaks plain HTTP at `http://localhost:7404/` by default, and released clients refuse to send a token over plain HTTP. Start it with an HTTPS origin through `--key-vault-origin`, as [Serve a listener over HTTPS](../../start-azure-double.md#serve-a-listener-over-https) describes. Keep certificate validation enabled. The client packages are unmodified.

A client's vault URL is the listener's origin, such as `https://vault.azure-double.localhost:7404/`. Under a wildcard origin, replace the `*` with the `vaultName`, keeping the scheme and port, such as `https://contoso.vault.azure-double.localhost:7404`. A [vault created through Resource Manager](operations.md#vaults-through-resource-manager) has its own address in `properties.vaultUri`.

### Configure the vault

Import a tenant that holds the caller's service principal through [the shared tenant management API](../../management.md), as [Tenants](../../management.md#tenants) describes. Then save a vault document such as `vault.json`, and configure the vault:

```sh
azure-double key vault configure --document vault.json --portal http://localhost:7400/ --output json
```

| Field | Value |
|---|---|
| `tenant` | The imported tenant's synthetic ID. |
| `authority` | The test issuer's loopback origin, or Azure Double's sign-in origin. |
| `grants` | Maps user, service principal, or group IDs to the object permissions they have. |
| `purgeProtection` | Optional. While `true`, deleted secrets, keys, and certificates can't be purged. |
| `vaultName` | The one vault name the instance serves; required under a wildcard origin. |

- `authority` is the test issuer's HTTP or HTTPS origin at `localhost` or `127.0.0.1`, or the origin of the sign-in authority Azure Double serves, such as `https://login.team.localhost:7402/` under [`--addressing named`](../../start-azure-double.md#choose-the-addressing), with a trailing slash. Discovery and signing-key requests use IPv4 loopback or the address of the authority's own listener. The vault rejects every other host at configuration time, including another name under the same suffix and IPv6 origins such as `http://[::1]:7402/`.
- `grants` maps user, service-principal object, or direct-member group IDs, in any letter case, to arrays of `set`, `get`, `list`, `delete`, `recover`, `purge`, `backup`, or `restore` permissions for secrets. Key permissions start with `keys/`: `keys/create`, `keys/import`, `keys/get`, `keys/list`, `keys/update`, `keys/delete`, `keys/recover`, `keys/purge`, `keys/sign`, `keys/verify`, `keys/wrapKey`, `keys/unwrapKey`, `keys/encrypt`, and `keys/decrypt`. Certificate permissions start with `certificates/`: `certificates/get`, `certificates/list`, `certificates/create`, `certificates/import`, `certificates/update`, `certificates/delete`, `certificates/recover`, and `certificates/purge`. A permission grants nothing on the other kinds, so a client that downloads a certificate with its private key needs `get` and `certificates/get`. For example, `["get", "keys/get", "keys/sign"]` reads secrets, reads keys, and signs.
- `vaultName` follows [Azure's vault naming rules](https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault): 3 to 24 letters, digits, and hyphens that start with a letter, end with a letter or digit, and have no consecutive hyphens, in any case. Under a wildcard origin such as `https://*.vault.azure-double.localhost:7404`, it's required and takes the place of the `*`, so `contoso` serves `contoso.vault.azure-double.localhost`.
- Under a concrete origin the origin's host names the vault, so `vaultName` is optional and, when given, equals the host's first label, such as `localhost` for `https://localhost:7404`. A name whose host a [vault created through Resource Manager](operations.md#vaults-through-resource-manager) serves is refused with `400 InvalidInput`, and that vault keeps its endpoint.

Read the configuration with `azure-double key vault show`. To replace it, supply the version that `show` returns through `--if-match`. A change affects the next request without creating another directory store. These commands configure the emulator, not Azure Resource Manager, as [Differences from Azure](differences.md#vault-names) describes.

Key Vault has no per-vault time override. Service time and token validation follow the shared service clock that every other provider uses. One `azure-double time set` to a Key Vault token's and a Microsoft Graph token's expiration time (`exp`) or later makes both services reject them, as the [service time test](../../../crates/azure-double/tests/key_vault_service_time.rs#L147) checks.

### Trust an HTTPS authority

For an HTTPS authority, the vault trusts what Azure Double trusts, as [Call another host](../../providers.md#call-another-host) describes. The vault document has no certificate setting of its own.

- A document with an `authorityCertificate` field is refused with `400`. The message says to remove it and start Azure Double with `--trust-root` naming the authority's root, and that `--trust-root` needs at least one HTTPS listener.
- On an instance whose listeners all serve HTTP, also choose one with an origin option, such as `--key-vault-origin`.
- The HTTPS authority test runs without an environment root and checks discovery, signing-key retrieval, and a released-client secret request.

[Tokens](operations.md#tokens) describes how the vault reads the authority's metadata and checks a token.

### Client settings

`Azure.Security.KeyVault.Secrets` 4.12.0 and `azure-keyvault-secrets` 4.12.0 accept a challenge only when the vault's host ends with a dot followed by the challenge resource's host. The listener's origin decides the resource that the vault's challenge names:

| Vault origin | Challenge resource | Default client check |
|---|---|---|
| `https://vault.azure-double.localhost:7404` | `https://azure-double.localhost:7404` | Accepts the challenge |
| `https://*.vault.azure-double.localhost:7404`<br>with `vaultName` `contoso` | `https://vault.azure-double.localhost:7404`<br>The wildcard's host without `*.` | Accepts the challenge<br>Tested with Python only |
| `https://localhost:7404` or `https://127.0.0.1:7404` | `https://localhost` or `https://127.0.0.1` | Refuses the challenge |

Leave `DisableChallengeResourceVerification` (.NET) and `verify_challenge_resource` (Python) at their defaults. The acceptance tests don't set them.

- **A `vault.azure-double.localhost` origin.** Start the listener with `--key-vault-origin https://vault.azure-double.localhost:7404` and a `--host-certificate` that covers `vault.azure-double.localhost`, and trust that certificate in the client.
- **A wildcard origin.** Under the default wildcard origin `https://*.vault.azure-double.localhost` with no `--host-certificate` for it, the listener presents a leaf from the installation root, so [trust the installation root](../../cli.md#manage-the-installation-root) and use the vault name in place of the `*`. The Python test [`test_python_wildcard_vault_names`](../../../tests/acceptance/key-vault/run.py#L656) checks it with default verification.
- **Another wildcard,** such as `https://*.keys.localhost`, or any wildcard you give a `--host-certificate`, presents that certificate instead, so trust its issuer, as [the host certificate instructions](../../start-azure-double.md#serve-a-listener-over-https) describe.
- **Name resolution.** The client must connect the vault's name to the loopback address. The acceptance tests give each client a socket transport for it. Whether a client's default transport resolves the name depends on the platform and isn't tested. Names under `vault.azure-double.localhost` resolve to loopback without a custom transport where the resolver follows RFC 6761, as [Seed test data](seed.md#before-you-create-a-vault) describes.

[The certificate commands](../../cli.md#manage-the-installation-root) set up certificates for one process.

### Sign-in

- The Python client-secret tests use the released `ClientSecretCredential` with a synthetic local OpenID Connect authority at `https://localhost:<port>/dstsv2/<tenant>`. MSAL Python 1.40.0 recognizes that authority path and retrieves its local discovery document, then validates the document's issuer before using the token endpoint, as its [authority selection](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/application.py) and [issuer validation](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py) implement.
- The credential still uses the client-credentials grant. Neither `disable_instance_discovery` nor a replacement credential is used. A mismatched issuer, an untrusted certificate root, and a wrong TLS hostname each fail before a token request.
- This configuration validates the local OpenID Connect authority's issuer. MSAL Python doesn't run Microsoft Entra instance discovery for an OpenID Connect authority, so those tests don't show membership in Microsoft's cloud authority list. The .NET client-secret tests don't record whether MSAL.NET 4.90.0 uses its instance-discovery fallback.
- The [certificate tests](../entra/certificate-credentials.md) use Azure Double's sign-in listener. They record a discovery attempt with no response before MSAL.NET continues. Python stops during discovery. Neither result establishes Microsoft cloud instance validation, as [Differences from Azure](differences.md#certificate-sign-in) says.

## Connect a released client

### .NET

**Sample:** [`test_secret_version_lifecycle_stable`](../../../tests/acceptance/key-vault/dotnet/Program.cs#L247) sets, reads, updates, and lists secret versions with `Azure.Security.KeyVault.Secrets` 4.12.0. Run it with [`cargo xtask acceptance-suite key-vault`](../../xtask.md#cargo-xtask-acceptance-suite).

**Configure the client.** The packages and their settings:

- `Azure.Identity` 1.21.0: set the credential's [`AuthorityHost` option](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to the authority's origin, so token requests go to the local authority. Give `ClientSecretCredential` the tenant, client ID, and secret of an application in that tenant.
- `Azure.Security.KeyVault.Secrets` 4.12.0: pass the vault URL as the `vaultUri` argument of the [`SecretClient` constructor](https://learn.microsoft.com/en-us/dotnet/api/azure.security.keyvault.secrets.secretclient.-ctor). The sample gives the credential and the client an `HttpClient` that trusts the installation root and the issuer's root and connects the vault's name to the loopback address. It sets `Retry.MaxRetries` to 3.
- `Azure.Security.KeyVault.Keys` 4.11.0: pass the vault URL to the [`KeyClient` constructor](https://learn.microsoft.com/en-us/dotnet/api/azure.security.keyvault.keys.keyclient.-ctor), and a key's `Id` to the [`CryptographyClient` constructor](https://learn.microsoft.com/en-us/dotnet/api/azure.security.keyvault.keys.cryptography.cryptographyclient.-ctor), with the same credential and transport. It checks the challenge as the secrets client does.
- `Azure.Security.KeyVault.Certificates` 4.10.0: pass the vault URL to the [`CertificateClient` constructor](https://learn.microsoft.com/en-us/dotnet/api/azure.security.keyvault.certificates.certificateclient.-ctor), with the same credential and transport. It checks the challenge as the secrets client does.
- `Azure.Core` 1.64.0 has no endpoint setting of its own. It carries the requests of the clients built on it, through their [client options](https://learn.microsoft.com/en-us/dotnet/api/azure.core.clientoptions).
- `Azure.ResourceManager` 1.14.0: create an [`ArmEnvironment`](https://learn.microsoft.com/en-us/dotnet/api/azure.resourcemanager.armenvironment) with the local Resource Manager origin and the audience `https://management.azure.com/`, and pass it in `ArmClientOptions.Environment`. The client asks the authority for a token for that audience, so the tenant's Resource Manager service principal must list it, as the [tenant document](seed.md#before-you-create-a-vault) does.
- [`Azure.ResourceManager.KeyVault`](https://learn.microsoft.com/en-us/dotnet/api/overview/azure/resourcemanager.keyvault-readme) 1.5.0: through that `ArmClient`, creates, reads, and deletes [vaults](operations.md#vaults-through-resource-manager) at api-version `2026-05-15`.

**What the sample does:**

1. Starts Azure Double with `--key-vault-origin https://vault.azure-double.localhost:0`, a synthetic `--host-certificate` for that name, and `--trust-root` naming the test issuer's root.
2. Imports a tenant and configures the vault with the issuer as its authority and all eight permissions for the caller.
3. Sets `sample-secret` twice, with content type `text/plain` and the tag `purpose=test`. Each set returns a new version.
4. Calls `GetSecretAsync("sample-secret")`, which returns the second version.
5. Calls `UpdateSecretPropertiesAsync` on the first version with content type `application/json`. Reading the first version returns its value and tag with the new content type, and the second version is unchanged.
6. Lists both versions with `GetPropertiesOfSecretVersionsAsync`.

The suite runs the sample at API versions `7.4`, `7.5`, and `2026-04-01`. [Tested clients](clients.md) lists the other .NET cases.

### Python

**Sample:** [`test_python_latest_property_update`](../../../tests/acceptance/key-vault/run.py#L382) updates the properties of a secret's latest version with `azure-keyvault-secrets` 4.12.0. Run it with [`cargo xtask acceptance-suite key-vault`](../../xtask.md#cargo-xtask-acceptance-suite).

**Configure the client.** The packages and their settings:

- `azure-identity` 1.27.1: pass the authority to the credential through its `authority` keyword, as [`ClientSecretCredential`](https://learn.microsoft.com/en-us/python/api/azure-identity/azure.identity.clientsecretcredential) documents, and the trusted roots through `connection_verify`. The sample's authority is a local OpenID Connect authority at `https://localhost:<port>/dstsv2/<tenant>`.
- `azure-keyvault-secrets` 4.12.0: pass the vault URL as the `vault_url` argument of [`SecretClient`](https://learn.microsoft.com/en-us/python/api/azure-keyvault-secrets/azure.keyvault.secrets.secretclient), and the trusted roots through `connection_verify`. The sample also passes a transport that connects the vault's name to the loopback address, and `retry_total=3`.
- [`azure-core`](https://learn.microsoft.com/en-us/python/api/azure-core/) 1.41.0 has no endpoint setting of its own. It carries the requests of the clients built on it.

The sample starts the test issuer from the .NET test project, so it needs that project built with the .NET 10 SDK.

**What the sample does:**

1. Starts the test issuer, then Azure Double with the same options as the .NET sample.
2. Imports a tenant and configures the vault, then creates the credential and the client.
3. Sets `sample-secret` twice, with content type `text/plain` and the tag `purpose=test`.
4. Calls `get_secret("sample-secret")`, which returns the second version.
5. Calls `update_secret_properties("sample-secret", tags={"purpose": "changed"})` without a version. The client sends `PATCH /secrets/sample-secret/` with a trailing slash. The latest version gets the new tag, and the first version is unchanged.
6. Lists both versions with `list_properties_of_secret_versions`.

[Tested clients](clients.md) lists the other Python cases.

## Clients without a verified setting

No documented setting of these packages is verified against the vault:

- [`azure-cli`](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli) 2.94.1, [`azure-mgmt-resource`](https://learn.microsoft.com/en-us/python/api/azure-mgmt-resource/) 24.0.0, and [`azure-mgmt-core`](https://learn.microsoft.com/en-us/python/api/azure-mgmt-core/) 1.6.0, against the vault routes, the provider's only Azure Resource Manager routes.
- [`azure-mgmt-keyvault`](https://learn.microsoft.com/en-us/python/api/azure-mgmt-keyvault/) 14.1.0, against the vault routes, which accept api-version `2026-05-15` only.
- [MSAL for Python](https://learn.microsoft.com/en-us/entra/msal/python/) 1.40.0, the version in the suite's [lock file](../../../tests/acceptance/key-vault/requirements-lock.txt), has no endpoint setting that reaches the vault. It requests tokens from an authority.
- `azure-core` 1.39.0 has no endpoint setting of its own.
