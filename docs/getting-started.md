# Getting Started

Start Azure Double in a container with the [README's Podman command](../README.md#installation). Then use the [Azure CLI](https://learn.microsoft.com/cli/azure/) to sign in as a fictional test app and list its subscription. You can use Microsoft's Azure CLI container or an Azure CLI installed on your machine.

![Terminal recording showing how to replace the Azure Double container, add a fictional tenant, and list the Contoso Test subscription with the Azure CLI.](images/getting-started.gif)

## Add a Test Tenant

With Azure Double running, run these commands in Bash or PowerShell to create and import the sample tenant:

```shell
podman exec double azure-double init --directory /tmp/seed
podman exec double azure-double tenant import --document /tmp/seed/tenant.json
```

## Sign In with the Azure CLI Container

This example starts an Azure CLI container named `az` on Azure Double's network. It replaces any container with that name and leaves your installed Azure CLI unchanged. The example turns off instance discovery, which turns off authority validation for the Azure CLI inside the container only (see [Instance discovery](services/entra/README.md#instance-discovery)).

```shell
podman run --detach --replace --name az --network container:double -e AZURE_CORE_INSTANCE_DISCOVERY=false -e REQUESTS_CA_BUNDLE=/tmp/root.pem mcr.microsoft.com/azure-cli:2.94.1@sha256:32a819682322c5479caff119b47bf5d74ee2c745f779220b719046560c37903a sleep infinity
podman exec double azure-double certificate export | podman exec -i az sh -c 'cat > /tmp/root.pem'
podman exec az az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery
podman exec az az cloud set --name AzureDouble
podman exec az az login --service-principal --username 33333333-3333-4333-8333-333333333333 --password not-a-real-secret --tenant 11111111-1111-4111-8111-111111111111 --output none
podman exec az az account list --output table
```

The last command prints the subscription `Contoso Test`. Run other commands in the same container, such as `podman exec az az account show`. Remove the Azure CLI container with `podman rm -f az`.

## Use an Azure CLI on Your Machine

To use an Azure CLI you installed, [add the test tenant](#add-a-test-tenant), then paste this in Bash. The block makes a temporary Azure CLI profile, so your own sign-in stays unchanged, and sets variables that last until you close the shell. In that shell, `az` trusts only Azure Double's certificate, so it can't reach other HTTPS hosts. The block also turns off instance discovery, which turns off authority validation (see [Instance discovery](services/entra/README.md#instance-discovery)):

```bash
podman exec double azure-double certificate export --out /tmp/root.pem
podman cp double:/tmp/root.pem azure-double-root.pem
export AZURE_CONFIG_DIR="$(mktemp -d)"
export REQUESTS_CA_BUNDLE="$PWD/azure-double-root.pem"
export AZURE_CORE_INSTANCE_DISCOVERY=false
az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery
az cloud set --name AzureDouble
az login --service-principal --username 33333333-3333-4333-8333-333333333333 --password not-a-real-secret --tenant 11111111-1111-4111-8111-111111111111 --output none
az account list --output table
```

In PowerShell:

```powershell
podman exec double azure-double certificate export --out /tmp/root.pem
podman cp double:/tmp/root.pem azure-double-root.pem
$env:AZURE_CONFIG_DIR = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
$env:REQUESTS_CA_BUNDLE = Join-Path $PWD azure-double-root.pem
$env:AZURE_CORE_INSTANCE_DISCOVERY = 'false'
az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery
az cloud set --name AzureDouble
az login --service-principal --username 33333333-3333-4333-8333-333333333333 --password not-a-real-secret --tenant 11111111-1111-4111-8111-111111111111 --output none
az account list --output table
```

Both print the subscription `Contoso Test`. Delete the folder that `AZURE_CONFIG_DIR` names to remove the sign-in. For your own tenant, or the steps one at a time, see [Sign in with the Azure CLI](clients/azure-cli.md#sign-in).

## Use Your Own Application

To use Azure Double from your own application, open the [guide of the service](services.md) it calls.
