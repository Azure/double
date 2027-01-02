# Azure Double Key Vault

Users read [Azure Key Vault](../../docs/services/key-vault/README.md); this page is for changing the code. It holds the implementation notes and the open questions behind the Key Vault emulator.

## Secret store

- The vault keeps each secret name's versions and its active or deleted state in one record.
- Set creates a record only if the name is absent.
- To replace an existing record, Set, Update, Delete, and Recover check that it hasn't changed since they read it. If another write changes it first, the operation reads it again and retries, so a stale write never drops an acknowledged version.
- Purge is the one write that removes versions. It removes only a deleted record, with every version in it.
- The [interleaving tests](src/store/tests.rs#L70) run a competing write at each point where the state store lets two writes interleave. They check that every acknowledged version remains, that a Delete whose record is recovered and given a newer version before it lands deletes that newer record, and that a Recover racing a Purge finds nothing.

## Key store

- The vault keeps each key name's versions, with their private keys, and its active or deleted state in memory. Keys and secrets have separate names, unless a certificate made them. Every name ignores letter case, and answers use the spelling of its first create.
- `RS256` signatures are deterministic, so the vault verifies one by signing the digest again and comparing the bytes.
- Key routes use the same token check, challenge, answer headers, and API versions as secret routes.

## Certificate store

- The certificate store holds each certificate's versions, policy, and pending operation. The certificate's key and secret are read from it, so they can't disagree with it.
- While the vault holds the certificate, live or deleted, the key and secret stores hold a marker under its name. So each store still decides a name by itself, without a transaction across stores. The tests in [src/certificates/tests.rs](src/certificates/tests.rs) race these writes.
- A name that is being taken gets `409`, and a write to a certificate's key or secret gets `403`.
- A self-signed certificate is signed on the first read of its pending operation. Nothing runs in the background.
- A field that the policy parser doesn't take gets `501`, so a new field of the specification is never ignored.

## Request details

| Detail | Behavior |
|---|---|
| Query parameters | Each name and value is percent-decoded, so `maxresults=%31` asks for one item and `api%2Dversion=7%2E5` asks for `7.5`. |
| Trailing slash | A `GET` or `PATCH` with a trailing slash, as the Python client sends, addresses only the latest version. |
| Deleted secret IDs | A deleted secret keeps its `/secrets/` ID and gives the `/deletedsecrets/` recovery URI separately. A list gives each ID without a version. |
| Token metadata cache | The vault caches discovery documents and signing keys for a short time. |
| `421` body from the listener | Names only the requested host, such as `Misdirected request: this listener doesn't serve 127.0.0.1.` |
| `421` body from the vault | Names the requested host and the vault's host. Under a wildcard origin without `vaultName`, names only the requested host. |
| API version refusal | The message names the requested version and the served ones, such as `It serves 7.4, 7.5 and 2026-04-01, the newest.` |
| JSON member order | A secret's members are `value`, `contentType`, `id`, `attributes`, `tags`; a deleted secret's recovery members come first; `tags` are in name order. |
| Purge protection turned off | The `400` code and message are Azure Double's own. |

## Vaults and resource groups

- A vault update replaces the vault's resource and the access its secrets are served with in one step. Concurrent updates apply in the order they land.
- A vault `PUT` that finishes before a group's delete ends keeps the group, and the delete's poll gets `501`. A vault that another `PUT` replaced before the first one marked it confirmed keeps the group only if the other `PUT` confirms it with the group before the end.
- Key Vault publishes a vault through the resource index, which asks the group before and after the write. A `PUT` allowed before the delete started that reaches its publish while the delete runs gets `409 ResourceGroupBeingDeleted`, and one that reaches it after the delete finished gets `404 ResourceGroupNotFound`, without writing a vault.
- The delete doesn't wait for a vault `PUT`. A write admitted under a group that has since been deleted is refused with `404`, and its vault is never readable, even if a group with the same name exists now. Key Vault removes only the version that write stored, so a newer write of the same vault stays.
- Such a write that finds the vault already created in the group writes nothing, so that vault stays as its write left it.
- A vault is readable once a write confirmed it with the group. An update of a confirmed vault keeps it readable and confirms it with the group itself, even while the write that confirmed it is still in progress.

## Token metadata

The vault reads a token's version from its `ver` claim and takes both the issuer and the signing keys from that version's discovery document at the configured authority. Microsoft.IdentityModel's [`AadIssuerValidator`](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L477-L488) reads the version from the issuer and selects only the issuer, so this choice for Key Vault is the emulator's own.

The crate test [`each_token_version_takes_its_issuer_and_signing_keys_from_its_own_discovery_document`](src/routing/tests.rs#L285) covers it with distinct key sets at the two documents.

## Answers checked against the recording

The [recording from Azure](../../tests/acceptance/key-vault/azure-exchanges.json) is the source of the answer form. HTTP tests check each part without a client:

| Part | Test |
|---|---|
| Headers and their order, and the client request ID returned without being asked for | [`an_answer_has_the_form_of_azures_recorded_answer`](../azure-double/tests/key_vault_authorization.rs#L264) |
| Recorded refusal messages | [`a_refusal_has_the_message_of_azures_recorded_refusal`](../azure-double/tests/key_vault_authorization.rs#L371)<br>[`a_disabled_version_is_refused_as_azure_refuses_it`](../azure-double/tests/key_vault_authorization.rs#L420)<br>[`malformed_backup_does_not_create_a_secret`](../azure-double/tests/key_vault_backup.rs#L403) |
| The whole `401` challenge | [`a_request_without_a_valid_token_gets_the_documented_401_and_challenge`](../azure-double/tests/key_vault_authorization.rs#L123) |

The recording holds no key or certificate cases. These tests check keys against answers that Azure gave elsewhere:

| Part | Source | Test |
|---|---|---|
| The form of a key and its default operations | [Sessions the Azure SDK recorded](https://github.com/Azure/azure-sdk-assets/tree/cc9d54ed836f9129df63e6c73f02aedac8c20d61/net/sdk/keyvault/Azure.Security.KeyVault.Keys/tests/SessionRecords) | [`a_key_has_the_form_and_the_default_operations_of_azures_recorded_answer`](../azure-double/tests/key_vault_authorization.rs#L975) |
| The `KeyNotFound` message | The same sessions | [`a_missing_key_has_the_message_of_azures_recorded_refusal`](../azure-double/tests/key_vault_authorization.rs#L1020) |
| A disabled key, and an operation outside `key_ops` | [Support article](https://github.com/Azure/SelfHelpContent/blob/1a8c3632f1744628abd9330b85fb9c0251026b0a/articles/apollo/16b14503-756a-4048-bbde-89fd051952ea.md#L90)<br>[SDK troubleshooting guide](https://github.com/Azure/azure-sdk-for-net/blob/beb3c185ad8170f7459f53e51564f755995965d0/sdk/keyvault/TROUBLESHOOTING.md#L107-L119) | [`a_disabled_key_and_an_operation_outside_key_ops_are_refused_as_azure_refuses_them`](../azure-double/tests/key_vault_authorization.rs#L1047) |

## Answers not checked against Azure

- No certificate answer is compared with Azure. Their form follows [the sessions that the .NET SDK recorded](https://github.com/Azure/azure-sdk-assets/tree/716989a4a0ba44a509a7b66b5b81ed92fcd778fe/net/sdk/keyvault/Azure.Security.KeyVault.Certificates), which replace most error messages.
- These certificate answers are Azure Double's own choice:
  - `409` for a merge or a cancel of an operation that isn't in progress, and for a name that a key or a secret has.
  - `403` for a change to a certificate's key or secret, and `404` for reading either of them once the certificate is deleted.
  - `404 PendingCertificateNotFound` for another `request_id`.
  - `400` for an issuer that the vault doesn't have.
- These certificate settings get `501`, which Azure doesn't answer: contacts, issuers, backup, restore, HSM keys, curves other than `P-256`, `nbf` and `exp` in a request, a subject with a repeated or multi-valued attribute, and `preserveCertOrder` with the leaf not first. So do PKCS#12 files in BER or with an encryption that Azure Double can't read.
- Azure's answer to a `pwd` for an import that isn't encrypted isn't checked. Azure Double ignores it.
- Azure's messages for a key type, size, curve, algorithm, option, or `key_ops` that Azure Double refuses, and its answer to an attribute of the wrong JSON type or `null`, aren't checked.
- Azure's answers to an update with an empty `key_ops`, and to an elliptic curve key whose `key_ops` names `encrypt` or `wrapKey`, aren't checked. Azure Double refuses the first. It stores the second and refuses the operation itself.
- Azure's answer to recovering a key that isn't deleted, and the inner code of a purge that purge protection refuses, aren't checked.
- Azure's status, error code, and message for a request without `api-version`, or at a version Azure Key Vault doesn't serve, are unknown. The [pinned Secrets specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json) marks `api-version` required with a minimum length of 1 and gives no error for either case. The `400` `BadParameter` is Azure Double's own, and [`omitted_api_version_is_rejected_and_changes_nothing`](../azure-double/tests/key_vault_backup.rs#L1162) checks it.
- No recorded result settles nested groups, group overage, inherited role-based access control, or how soon a grant or membership change takes effect. Case `advanced-authorization-evidence` is excluded in [suite.toml](../../tests/acceptance/key-vault/suite.toml) for that reason.

## Test harness

- Each client gets a socket transport that connects only to the loopback address and keeps the URL, `Host` header, Transport Layer Security (TLS) server name, and certificate validation unchanged.
- The test issuer generates RSA keys in memory and serves the token endpoint over HTTPS. It serves discovery and signing keys over HTTP by default, and over HTTPS in the `https-authority-metadata` case.
- The issuer validates its tokens with `Microsoft.IdentityModel.JsonWebTokens` 8.23.0, fetching discovery and its `jwks_uri` before checking signatures, issuer, audience, and lifetime.
