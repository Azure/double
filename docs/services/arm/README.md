# Azure Resource Manager

The [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) listener lets the [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli) discover local service addresses when you register Azure Double as a cloud. Registration changes the CLI configuration. It does not sign you in or create any resources. With a Resource Manager token, you can also [create, read and delete Key Vault vaults](../key-vault/vaults.md).

## Register a local cloud

In a disposable container with outbound networking disabled, [start Azure Double](../../start-azure-double.md) with the default ports. Open another Bash terminal in the same container. The subshell uses a fresh Azure CLI configuration, restores the previous selection and removes the test cloud.

```bash
(
  set -e
  AZURE_CONFIG_DIR=$(mktemp -d)
  export AZURE_CONFIG_DIR
  export AZURE_CORE_COLLECT_TELEMETRY=false AZURE_CORE_CHECK_VERSION=false
  export AZURE_EXTENSION_USE_DYNAMIC_INSTALL=no
  arm=http://localhost:7401
  curl -fsS -o /dev/null -w 'Metadata: %{http_code}\n' "$arm/metadata/endpoints?api-version=2022-09-01"
  previous=$(az cloud show --query name -o tsv)
  az cloud register --name AzureDouble --endpoint-resource-manager "$arm"
  az cloud set --name AzureDouble --only-show-errors
  az cloud show --query endpoints.resourceManager -o tsv
  az cloud set --name "$previous" --only-show-errors
  az cloud unregister --name AzureDouble
)
```

The first line shows the HTTP status from `curl`. The second shows the Resource Manager address of the selected cloud:

```console
Metadata: 200
http://localhost:7401
```

If you choose a different port, use the address from startup without its final slash. Azure CLI 2.94.1 appends `/metadata/endpoints`; a trailing slash gives it `//metadata/endpoints`, which returns `501`.

For HTTPS, use the HTTPS address and set `REQUESTS_CA_BUNDLE` in the subshell to the file from `azure-double certificate export`. Pass the same file to `curl` with `--cacert`. No change to the system trust store is necessary.

## What the CLI discovers

`GET /metadata/endpoints?api-version=2022-09-01` needs no token. The response contains the cloud name `AzureDouble` and the running Resource Manager, sign-in authority and [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) addresses. The [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview) suffix includes the listener port, for example `vault.localhost:7404`. The CLI adds a leading dot.

Azure CLI 2.94.1 keeps the address you pass to `az cloud register` in `endpoints.resourceManager`, without a trailing slash. Azure Double returns the same local address with a trailing slash as the only token audience. The CLI copies that value into `endpoints.management` and `endpoints.activeDirectoryResourceId`.

Specify `api-version=2022-09-01` exactly once. Azure Double returns `400 UnsupportedApiVersion` for a missing, empty, repeated or unsupported version. A `POST` to this path returns `405`. Azure Double defines both errors locally. Look for `route:metadata` in the [request log](../../management.md#request-log).

## Key Vault vaults

The listener serves `PUT`, `GET` and `DELETE` on `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}` at api-version `2026-05-15`. Each request needs a bearer token from the local authority for the Resource Manager, from the tenant that owns the subscription. Look for `route:vault-create-or-update`, `route:vault-get` and `route:vault-delete` in the request log. [Vaults created through Resource Manager](../key-vault/vaults.md) shows the requests, the answers and their sources. Every other Resource Manager path still answers `501`.

## Scope and evidence

The [Azure CLI registration command](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/custom.py#L38) and [endpoint mapping](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L254-L290) define the client behavior. The [recorded metadata example](../../client-endpoints.md#how-the-stand-in-answers) supplies the wire format.

The [registration test](../../../tests/acceptance/arm/cloud_registration.py) covers `cloud-registration-offline`. In an Azure Linux 4 container with only the loopback interface and `azure-double` and Azure CLI 2.94.1 on `PATH`, run `python3 tests/acceptance/arm/cloud_registration.py https` or use `http` for plain HTTP. The test checks the request, the local addresses and the selected cloud. After cleanup, it compares the cloud list and saved settings with their original values. The [HTTP tests](../../../crates/azure-double/tests/request.rs) also check routing and version errors.

Registration covers one of the 33 required Resource Manager scenarios. The other 25 scenarios with fixed expectations cover tenant, subscription, resource group, provider and resource operations, including error responses. Seven required scenarios and one optional scenario have unresolved expectations. Registration alone establishes neither sign-in nor vault access.
