# Azure Resource Manager: cloud metadata, sign-in, and resource groups

This use case keeps the items one scenarios step dropped or narrowed without listing them as open.

## Required coverage

Every item below is required and locks as a required scenario, unless a cited source shows it
can't be.

### Cloud metadata

- The CLI maps the response in `_arm_to_cli_mapper` (`src/azure-cli-core/azure/cli/core/cloud.py`
  from line 254): it reads `name`, `authentication.loginEndpoint`, `authentication.audiences[0]`,
  `resourceManager`, `microsoftGraphResourceId`, and the `suffixes` (including `keyVaultDns`).

### Sign-in path into Resource Manager

- Azure.Identity `ClientSecretCredential` (.NET) getting a token from the local authority and calling
  Resource Manager through Azure.ResourceManager.
- azure-identity `ClientSecretCredential` (Python) getting a token from the local authority and
  calling Resource Manager through azure-mgmt-resource.

### Resource groups

- Create or update, get, head (check existence), update, list with `$filter` and `$top` where the
  specification or docs define them, and delete.

### Cross-cutting behavior

- The documented unsupported-api-version error body.
- `x-ms-request-id` on every response, and `x-ms-correlation-request-id`, echoed when the client
  sends one.

| Header | Sent by |
|---|---|
| `x-ms-correlation-request-id` | the client, echoed in the response |

## References to cite

- Microsoft Learn: the Resource Manager REST reference for resource groups.
- `Azure/azure-rest-api-specs` at a pinned commit.
