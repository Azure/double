# Azure Key Vault

Azure Double has an experimental [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) secrets provider on the configured Key Vault listener. Released-client compatibility is not established. The provider accepts unauthenticated requests and does not enforce access policies. Use only synthetic data on an isolated local listener.

## HTTP prototype

The provider declares set, get, update, list, version-list, delete, recover, purge, backup, and restore routes. Route declarations alone do not establish service behavior.

The public HTTP regression test `backup_restores_each_version_and_its_optional_properties` checks local backup round trips with varied secret names, values, tags, content types and attributes. It deletes and purges each name before restoring and reading every captured version. The backup codec uses the existing JSON dependency without derive macros. Its opaque bytes use a local emulator format. Azure backup interoperability is not implemented. A malformed local backup is rejected before it changes the secret collection.

The behavior contract is the pinned [Azure Key Vault Secrets specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json). The HTTP regression test is not evidence of compatibility through a released Azure client.

## Not implemented

- The locked lifecycle, soft-delete and backup scenarios have no named released-client behavior tests.
- Bearer challenges, discovery-based signature validation, issuer, audience and lifetime validation, and shared-directory authorization are not implemented.
- Disabled-secret denial, documented missing-secret error messages, fault retry behavior and client polling have no released-client behavior evidence.
- The local HTTPS application scenario has no released-client behavior evidence.
- `version-one-token-metadata-selection` remains open because the validation record does not establish v1 token behavior.
- `vault-application-id-audience` remains open because application-ID audience acceptance is not tested by the locked v2 case.
- `unsupported-api-version-error` remains open because the validation record does not establish the service's proprietary error details.
- `rbac-and-transitive-grant-semantics` remains open because nested groups and RBAC role mapping remain open questions in the scenario.
- `portal-cli-api-state-agreement` remains open because Azure CLI and portal composition belongs to the Key Vault vaults unit.
- `proprietary-errors-and-request-identifiers` remains open because the scenario leaves exact proprietary error and request-ID behavior undetermined.
- Released-client acceptance and reference validation against Azure remain open. No Azure reference run is authorized.
