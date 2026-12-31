# Azure CLI

The [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli) reaches Azure Double as a [registered cloud](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli). The [client index](README.md) gives the tested version and the services that a test uses it with.

The Azure CLI signs in to Azure Double only with instance discovery turned off. **Turning instance discovery off also turns off authority validation**: the Azure CLI then signs in at the authority it's given without checking it. The setting stays in the test environment, outside the application's code, so [Work with the clients customers ship](../design/principles.md#p4-work-with-the-clients-customers-ship) accepts it; [#389](https://github.com/Azure/double/issues/389) reviews that decision, and [Instance discovery](../services/entra/README.md#instance-discovery) explains it.

## Sign In

The Azure CLI lists subscriptions when it signs in, so `az login` works against Azure Double once a tenant holds a subscription. These steps use HTTPS listeners, such as those of the [container image](../container-image.md). For a running instance, [`azure-double cloud settings`](../cli.md#print-client-settings) prints the environment and the `az cloud` commands with that instance's addresses.

1. [Import a tenant](../management.md#tenants) with an application that has a password credential and service principals for the application and Resource Manager, as in the [build guide's seed](../building.md), plus a [subscription](../management.md#subscriptions). `azure-double init` writes such a tenant, as [Create a seed for the Azure CLI](../cli.md#create-a-seed-for-the-azure-cli) describes.
2. Give the Azure CLI its own profile folder, a bundle of the public roots and Azure Double's root, as in [Export the root certificate](../container-image.md#export-the-root-certificate), and turn off instance discovery. [MSAL 1.39.0's instance discovery](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/authority.py#L157-L175) asks the public sign-in service about any authority it doesn't know, and the Azure CLI has no setting that points it at the authority's own discovery address. The [Azure CLI reads `core.instance_discovery`](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L983-L991) as an on/off switch, which `AZURE_CORE_INSTANCE_DISCOVERY` sets.

   ```bash
   export AZURE_CONFIG_DIR="$PWD/azure-double-cli" REQUESTS_CA_BUNDLE="$PWD/azure-double-bundle.pem" AZURE_CORE_INSTANCE_DISCOVERY=false
   ```

3. Register the cloud with the command that `azure-double start` prints, select it, sign in as the application, and list the subscriptions. Replace the fictional IDs and password with your tenant's.

   ```bash
   az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery
   az cloud set --name AzureDouble
   az login --service-principal --username f89f4970-a34c-4772-b37d-6d3a55269bdc --password not-a-real-secret --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941 --output table
   az account list --output table
   ```

`az account list` shows the tenant's subscriptions:

```console
Name          CloudName    SubscriptionId                        TenantId                              State    IsDefault
------------  -----------  ------------------------------------  ------------------------------------  -------  -----------
Contoso Test  AzureDouble  f0c2d8a4-6c1e-4a52-9a43-2a4b0d1c7e01  975b7a10-c962-476d-89ce-5bbafa8c8941  Enabled  True
```

For a tenant without subscriptions, add `--allow-no-subscriptions` to `az login`. The separate `AZURE_CONFIG_DIR` keeps your own Azure CLI profile unchanged. Remove that folder to forget the sign-in.

## Register the Cloud Through Discovery

Without `--skip-endpoint-discovery`, `az cloud register` needs only the Resource Manager address and reads the others from [Resource Manager's metadata](../services/arm/README.md#what-the-cli-discovers). Registration changes the Azure CLI's configuration. It doesn't sign you in or create any resources.

In a disposable container with outbound networking disabled, [start Azure Double](../start-azure-double.md) with the default ports. Open another Bash terminal in the same container. The subshell uses a fresh Azure CLI configuration, restores the previous selection and removes the test cloud.

```bash
(
  set -e
  AZURE_CONFIG_DIR=$(mktemp -d)
  export AZURE_CONFIG_DIR
  export AZURE_CORE_COLLECT_TELEMETRY=false AZURE_CORE_CHECK_VERSION=false
  export AZURE_EXTENSION_USE_DYNAMIC_INSTALL=no
  azure-double certificate export > "$AZURE_CONFIG_DIR/root.pem"
  export REQUESTS_CA_BUNDLE="$AZURE_CONFIG_DIR/root.pem"
  arm=https://localhost:7401
  curl -fsS --cacert "$REQUESTS_CA_BUNDLE" -o /dev/null -w 'Metadata: %{http_code}\n' "$arm/metadata/endpoints?api-version=2022-09-01"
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
https://localhost:7401
```

If you choose a different port, use the address from startup without its final slash. Azure CLI 2.94.1 appends `/metadata/endpoints`; a trailing slash gives it `//metadata/endpoints`, which returns `501`.

The Resource Manager listener speaks HTTPS by default, so the subshell sets `REQUESTS_CA_BUNDLE`, which the Azure CLI reads, to the installation root from `azure-double certificate export`, and passes the same file to `curl` with `--cacert`. No change to the system trust store is necessary. For a listener given `--resource-manager-port`, which speaks plain HTTP, use its `http://` address and leave out the root.

Azure CLI 2.94.1 keeps the address you pass to `az cloud register` in `endpoints.resourceManager`, without a trailing slash. It copies the first published audience, `https://management.core.windows.net/`, into `endpoints.management` and `endpoints.activeDirectoryResourceId`, the same audience the printed command gives. The response gives the sign-in authority's address with a trailing slash, as `azure-double start` prints it, and the printed command gives it without one. The Azure CLI drops that slash before it signs in ([`_get_authority_url`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/auth/identity.py#L416-L433)), so a cloud registered through discovery and one registered with the printed command sign in at the same authority.

## Read the List of Clouds

The Azure CLI's [guide for air-gapped clouds](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/doc/use_cli_in_airgapped_clouds.md#L58-L67) documents `ARM_CLOUD_METADATA_URL` with `api-version=2019-05-01`, which returns [two names for the same cloud](../services/arm/README.md#the-list-of-clouds):

```bash
export AZURE_CONFIG_DIR="$PWD/azure-double-cli"
export ARM_CLOUD_METADATA_URL='https://localhost:7401/metadata/endpoints?api-version=2019-05-01'
export SSL_CERT_FILE="$PWD/azure-double-bundle.pem"
az cloud list --output table
az cloud set -n AzureStack
```

`azure-double-bundle.pem` is the [bundle of the public roots and Azure Double's root](../container-image.md#export-the-root-certificate). The Azure CLI fetches `ARM_CLOUD_METADATA_URL` with Python's default trust, which `SSL_CERT_FILE` sets. With `ARM_CLOUD_METADATA_URL` set, `az cloud list` in a fresh configuration folder shows only the two clouds of the list.
