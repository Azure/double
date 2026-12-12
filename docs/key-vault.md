# Azure Key Vault

Azure Double serves the documented Key Vault secrets data-plane routes that the current build can reach over its plain HTTP listener. The provider keeps secret values in the running process and returns versioned secret identifiers under the configured Key Vault origin.

## Supported operations

The provider accepts `PUT /secrets/{name}`, `GET /secrets/{name}`, `GET /secrets/{name}/{version}`, and `GET /secrets`. Set and get responses include the secret value and identifier. List responses include metadata without secret values.

The request and response shapes follow the pinned Azure Key Vault Secrets specification at [Azure/azure-rest-api-specs](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json).

## Not implemented

- Released-client scenarios that require HTTPS remain unavailable because the base has no HTTPS listener.
- Secret update, deletion, recovery, purge, backup, and restore remain unavailable.
- Azure CLI scenarios remain unavailable because the base has no Entra authority or custom-cloud HTTPS path.
- Vault management scenarios remain unavailable because ARM provider registration and the ARM front end are supplied by the ARM run.
- Fault scenarios remain unavailable because Key Vault fault rules are not in the base.
