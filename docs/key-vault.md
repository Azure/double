# Azure Key Vault

Azure Double serves the documented Azure Key Vault secrets data-plane routes over the configured Key Vault listener. The provider keeps secret values in the running process and returns versioned secret identifiers under the configured Key Vault origin. The implementation covers versioned secret lifecycle, soft-delete, backup and restore, and the response shapes used by the selected released clients.

## Supported operations

The provider accepts set, get, update, list, version-list, delete, recover, purge, backup, and restore requests for secrets. Set creates a distinct version, update preserves that version, and list responses omit secret values. List requests honor `maxresults` and return a local continuation link when more items remain. Deleted secrets expose recovery and purge dates, recovery returns the restored latest secret, and a local backup restores the captured versions.

The request and response shapes follow the pinned Azure Key Vault Secrets specification at [Azure/azure-rest-api-specs](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json).

## Not implemented

- `version-one-token-metadata-selection` remains open because the validation record does not establish v1 token behavior.
- `vault-application-id-audience` remains open because application-ID audience acceptance is not tested by the locked v2 case.
- `unsupported-api-version-error` remains open because the validation record does not establish the service's proprietary error details.
- `rbac-and-transitive-grant-semantics` remains open because nested groups and RBAC role mapping remain open questions in the scenario.
- `portal-cli-api-state-agreement` remains open because Azure CLI and portal composition belongs to the Key Vault vaults unit.
- `proprietary-errors-and-request-identifiers` remains open because the scenario leaves exact proprietary error and request-ID behavior undetermined.
- Released-client HTTPS acceptance remains open because the acceptance step does not run in this build.
