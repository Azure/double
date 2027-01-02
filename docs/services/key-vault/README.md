# Azure Key Vault

Test applications that use [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) secrets and keys locally, signed in with a bearer token from a local authority:

- A released secrets client sets, reads, lists, updates, deletes, recovers, purges, backs up, and restores secrets.
- A released keys client creates, imports, reads, lists, updates, deletes, recovers, and purges keys, and signs, verifies, wraps, and encrypts with them.
- A test can create a vault through Azure Resource Manager and use its endpoint for secrets.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Start an HTTPS listener, configure the vault, and connect each released client. |
| [Seed test data](seed.md) | Seed a secret with plain HTTP, and create a vault through Resource Manager. |

## Emulated scenarios

Each scenario links to the released-client tests that run it, named with the file extension, so you can read working code for the calls your test makes. A ⚠️ links to a difference from Azure.

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Versions and properties | Each set creates a version, and a read without a version gets the latest.<br>An update changes a version's properties and keeps its value. | [`test_secret_version_lifecycle_stable.cs`](../../../tests/acceptance/key-vault/dotnet/Program.cs#L247)<br>[`test_python_latest_property_update.py`](../../../tests/acceptance/key-vault/run.py#L382) | |
| Listing | Secrets, versions, and deleted secrets come in pages of metadata.<br>Pages hold no values, and every item appears once. | [`test_dotnet_enumerate_secret_pages.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L118)<br>[`test_python_enumerate_secret_pages.py`](../../../tests/acceptance/key-vault/run.py#L422) | |
| Delete, recover, and purge | A deleted secret keeps its versions until a purge; recover restores them.<br>Purge protection refuses the purge and keeps the secret recoverable. | [`test_soft_delete_lifecycle_stable.cs`](../../../tests/acceptance/key-vault/dotnet/Program.cs#L321)<br>[`test_dotnet_purge_protection_preserves_recovery.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L290) | [⚠️](differences.md#deleted-secrets) |
| Backup and restore | A restore into the same vault brings back every version and property.<br>A malformed backup is refused and creates nothing. | [`test_backup_restore_stable.cs`](../../../tests/acceptance/key-vault/dotnet/Program.cs#L361)<br>[`test_dotnet_malformed_backup_error.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L81) | [⚠️](differences.md#backups) |
| Disabled and expired secrets | A read of a disabled version gets `Forbidden`; enabling it restores it.<br>Expiry and not-before dates alone don't block a read. | [`test_dotnet_disabled_secret_transition.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L38)<br>[`test_dotnet_get_outside_secret_validity_window.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L101) | |
| Missing secrets | A read of a missing secret fails with `SecretNotFound`.<br>A successful read carries a request ID. | [`test_dotnet_missing_secret_client_error.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L90) | |
| Keys and versions | Creating a key returns its public key and never the private one.<br>Creating it again adds a version, and older versions stay readable. | [`test_dotnet_keys_create_and_read.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L112)<br>[`test_dotnet_keys_versions.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L151) | [⚠️](differences.md#key-types) |
| Key listing | Keys and versions come in pages of properties, without key material.<br>Every item appears once. | [`test_dotnet_keys_list_paged.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L179) | |
| Key properties | An update changes the allowed operations, dates, tags, and enabled state.<br>The key material stays the same. | [`test_dotnet_keys_update.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L197) | |
| Sign and verify | The cryptography client signs with RSA and elliptic curve keys.<br>A changed digest or signature fails to verify. | [`test_dotnet_crypto_sign_and_verify.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L230) | [⚠️](differences.md#key-types) |
| Wrap and encrypt | A wrapped key unwraps, and encrypted data decrypts, with RSA-OAEP. | [`test_dotnet_crypto_wrap_and_encrypt.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L259) | [⚠️](differences.md#key-types) |
| Imported keys | An imported RSA key signs, and its own public key verifies the signature. | [`test_dotnet_import_key_and_sign.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L290) | [⚠️](differences.md#key-import) |
| Delete, recover, and purge keys | A deleted key can be read, recovered with its versions, or purged. | [`test_dotnet_key_soft_delete_lifecycle.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L312) | [⚠️](differences.md#deleted-secrets) |
| Refused key requests | A missing key fails with `KeyNotFound`.<br>A caller without a grant gets `403`.<br>So does a disabled key, or an operation the key doesn't allow. | [`test_dotnet_key_not_found.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L340)<br>[`test_dotnet_key_forbidden.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L347)<br>[`test_dotnet_key_disabled_and_not_permitted.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L363) | [⚠️](differences.md#key-dates) |
| Key sign-in | A keys request without a token gets a bearer challenge.<br>The client signs in and resends. | [`test_dotnet_key_challenge_probe.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L493)<br>[`test_dotnet_key_bearer_after_challenge.cs`](../../../tests/acceptance/key-vault/dotnet/Keys.cs#L510) | |
| Permissions | A caller without a grant for an operation gets `403`, and nothing changes.<br>Users, service principals, and direct-member groups can hold grants. | [`test_access_policy_secret_permissions.cs`](../../../tests/acceptance/key-vault/dotnet/Permissions.cs#L94) | [⚠️](differences.md#authorization) |
| Sign-in and tokens | The first request gets a bearer challenge; the client signs in and resends.<br>An invalid, expired, or wrong-audience token gets `401`, changing nothing. | [`test_dotnet_https_bearer_challenge.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L170)<br>[`test_dotnet_token_validation.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L247)<br>[`test_dotnet_key_vault_audience_alias.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L266)<br>[`test_python_https_and_http_authentication.py`](../../../tests/acceptance/key-vault/run.py#L859) | [⚠️](differences.md#challenge) |
| Plain HTTP | The released clients refuse to send a token over plain HTTP. | [`test_dotnet_refuses_http_authentication.cs`](../../../tests/acceptance/key-vault/dotnet/Program.cs#L429)<br>[`test_python_https_and_http_authentication.py`](../../../tests/acceptance/key-vault/run.py#L859) | |
| Certificate sign-in | The .NET client signs in with a registered certificate and uses the vault.<br>An unregistered certificate is refused.<br>The Python client stops before it requests a token. | [`test_dotnet_certificate_client_credentials.cs`](../../../tests/acceptance/key-vault/dotnet/Certificates.cs#L17)<br>[`test_dotnet_unregistered_certificate.cs`](../../../tests/acceptance/key-vault/dotnet/Certificates.cs#L53)<br>[`test_python_certificate_needs_instance_discovery.py`](../../../tests/acceptance/key-vault/run.py#L1014) | [⚠️](differences.md#certificate-sign-in) |
| HTTPS authority | The vault reads an HTTPS authority's metadata with Azure Double's trusted roots. | [`test_https_authority_certificate.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L308) | |
| API versions | A client at an API version the vault doesn't serve gets `400` `BadParameter`.<br>Nothing is stored. | [`test_dotnet_unsupported_api_version_error.cs`](../../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L57)<br>[`test_python_unsupported_api_version_error.py`](../../../tests/acceptance/key-vault/run.py#L624) | [⚠️](differences.md#api-versions) |
| Vault names | Under a wildcard origin, the configured vault name reaches the vault.<br>Any other name gets `421 Misdirected Request` and stores nothing. | [`test_python_unconfigured_vault_name_is_misdirected.py`](../../../tests/acceptance/key-vault/run.py#L638)<br>[`test_python_wildcard_vault_names.py`](../../../tests/acceptance/key-vault/run.py#L656) | [⚠️](differences.md#vault-names) |
| Retries | A read that gets `429` or `503` with `Retry-After` is retried.<br>It returns the same version. | [`test_dotnet_retries_transient_reads.cs`](../../../tests/acceptance/key-vault/dotnet/Program.cs#L386)<br>[`test_python_retry_read_without_mutation.py`](../../../tests/acceptance/key-vault/run.py#L856) | |
| Vaults through Resource Manager | A vault created through Resource Manager serves secrets at its `vaultUri`.<br>It stops when the vault is deleted. | [`a_created_vault_grants_only_what_its_access_policies_name.rs`](../../../crates/azure-double/tests/key_vault_endpoint.rs#L773)<br>[`resource_manager_answers_vault_writes_reads_and_deletes_with_fixed_documents.rs`](../../../crates/azure-double/tests/key_vault_endpoint.rs#L521) | [⚠️](differences.md#deleted-vaults) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
