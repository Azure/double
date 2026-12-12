# Azure Key Vault

Azure Double serves the documented Azure Key Vault secrets data-plane routes over the configured Key Vault listener. The provider keeps secret values in the running process and returns versioned secret identifiers under the configured Key Vault origin.

## Supported operations

The provider accepts set, get, update, list, version-list, delete, recover, purge, backup, and restore requests for secrets. Set creates a distinct version, update preserves that version, and list responses omit secret values. Deleted secrets expose recovery and purge dates, and a local backup restores the captured versions.

The request and response shapes follow the pinned Azure Key Vault Secrets specification at [Azure/azure-rest-api-specs](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json).

## Not implemented

- Vault management and Azure CLI scenarios belong to the Key Vault vaults and ARM units.
- End-to-end released-client HTTPS acceptance remains open until the acceptance step runs.
- Token validation and authorization scenarios remain open until the authority and shared-directory fixtures are available to acceptance tests.
