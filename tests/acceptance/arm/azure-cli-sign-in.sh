#!/bin/sh
# Signs the Azure CLI in to a running Azure Double and lists the tenant's subscriptions.
#
# Set AZURE_CONFIG_DIR to a new folder for the Azure CLI's profile, REQUESTS_CA_BUNDLE to a file
# with Azure Double's root certificate, RESOURCE_MANAGER to the Resource Manager address without
# its final slash, and TENANT_ID, CLIENT_ID and CLIENT_SECRET to those of a service principal.
set -eu
: "${AZURE_CONFIG_DIR:?}" "${REQUESTS_CA_BUNDLE:?}" "${RESOURCE_MANAGER:?}"
: "${TENANT_ID:?}" "${CLIENT_ID:?}" "${CLIENT_SECRET:?}"

# WARNING: Don't keep this setting in production code. It turns off authority validation, so the
# client doesn't confirm that its sign-in server is a genuine Microsoft one. It's off here only
# because the client can't validate Azure Double's authority:
# https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
# and https://github.com/Azure/double/issues/986
export AZURE_CORE_INSTANCE_DISCOVERY=false

az cloud register --name AzureDouble --endpoint-resource-manager "$RESOURCE_MANAGER"
az cloud set --name AzureDouble
# A generated secret can start with "-", which the CLI reads as an option without the "=".
az login --service-principal --username "$CLIENT_ID" --password="$CLIENT_SECRET" \
  --tenant "$TENANT_ID" --output none
az account list --output table
