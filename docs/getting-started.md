# Getting Started

The [README](../README.md#usage) starts Azure Double in a container and signs in with the Azure CLI from Microsoft's container image. This page covers what to do next.

![Terminal recording of the README's Installation block downloading and starting the latest build, then its Usage block adding the fictional tenant, starting the Azure CLI from Microsoft's image and signing in, which lists the subscription Contoso Test. No user data shown.](images/getting-started.gif)

## Run Other Azure CLI Commands

The last command of the README's Usage prints the subscription `Contoso Test`. Run other `az` commands in the same container with `podman exec az az`, such as `podman exec az az account show`. The container turns off instance discovery, which turns off authority validation, for the Azure CLI inside it only (see [Instance discovery](services/entra/README.md#instance-discovery)). Remove it with `podman rm -f az`.

## Use an Azure CLI on Your Machine

To use an Azure CLI you installed, run the first two commands of the [README's Usage](../README.md#usage), then paste this in Bash. The block makes a temporary Azure CLI profile, so your own sign-in stays unchanged, and sets variables that last until you close the shell. In that shell, `az` trusts only Azure Double's certificate, so it can't reach other HTTPS hosts. The block also turns off instance discovery, which turns off authority validation (see [Instance discovery](services/entra/README.md#instance-discovery)):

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

Both print the subscription `Contoso Test`. Delete the folder that `AZURE_CONFIG_DIR` names to remove the sign-in. For your own tenant, or the steps one at a time, see [Sign in with the Azure CLI](services/arm/README.md#sign-in-with-the-azure-cli).

## Use Your Own Application

To use Azure Double from your own application, open the [guide of the service](services.md) it calls.
