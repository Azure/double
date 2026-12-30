#!/usr/bin/env bash
# Probes that point the released Azure CLI at plain-HTTP endpoints.
#
# Each probe uses its own configuration directory, registers the stand-in as
# a custom cloud through its cloud metadata endpoint, and runs one command.
# A probe reports "accepted" when the command succeeds, "refused" with the
# CLI's error line when it fails, and "unauthenticated" when the request
# reached the stand-in without a token. Prints the CLI and bundled package
# versions, then one JSON line per probe.

set -u

declare -A ENDPOINTS=(
  [loopback]="http://127.0.0.1:${PROBE_PORT}"
  [named]="http://${PROBE_NAMED_HOST}:${PROBE_PORT}"
)
export AZURE_CORE_COLLECT_TELEMETRY=false AZURE_CORE_NO_COLOR=true AZURE_CORE_ONLY_SHOW_ERRORS=true

emit() {
  jq -cn --arg id "$1" --arg outcome "$2" --arg detail "$3" '{id: $id, outcome: $outcome, detail: $detail}'
}

# Reports the CLI version and the versions of the client libraries it bundles.
# The image installs the CLI's Python packages under this directory. Some
# package metadata files end lines with a carriage return.
report_versions() {
  local site=/usr/lib64/az/lib/python3.12/site-packages packages=() name
  for name in msal azure-core azure-mgmt-core azure-mgmt-resource azure-keyvault-secrets; do
    packages+=(--arg "$name" "$(tr -d '\r' <"$(echo "$site/${name//-/_}"-*.dist-info)/METADATA" | sed -n 's/^Version: //p')")
  done
  jq -cn --arg azure-cli "$(az version --query '"azure-cli"' --output tsv)" "${packages[@]}" '{versions: $ARGS.named}'
}
report_versions

# Runs one CLI command and reports its outcome. Arguments: probe ID, success
# detail, then the command.
run_case() {
  local id="$1" success="$2"
  shift 2
  local output status line
  output="$("$@" 2>&1)"
  status=$?
  if [ "$status" -eq 0 ]; then
    emit "$id" accepted "$success"
    return
  fi
  line="$(printf '%s\n' "$output" | grep -E '^(ERROR: |[A-Za-z.]+(Error|Exception): )' | tail -n 1)"
  [ -n "$line" ] || line="$(printf '%s\n' "$output" | tail -n 1)"
  # Azure Resource Manager answers a request without an Authorization header
  # with this message, and the stand-in returns the same recorded body.
  if [[ "$line" == *"Authentication failed. The 'Authorization' header is missing."* ]]; then
    emit "$id" unauthenticated "$line"
  else
    emit "$id" refused "$line"
  fi
}

# Starts a fresh configuration directory with the stand-in registered and
# selected as the active cloud.
use_cloud() {
  export AZURE_CONFIG_DIR
  AZURE_CONFIG_DIR="$(mktemp -d)"
  az cloud register --name StandIn --endpoint-resource-manager "$1" >/dev/null 2>&1 &&
    az cloud set --name StandIn >/dev/null 2>&1 &&
    # WARNING: Don't keep this setting in production code. It turns off authority
    # validation, so the client doesn't confirm that its sign-in server is a genuine
    # Microsoft one. It's off here only because the client can't validate Azure
    # Double's authority:
    # https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
    # and https://github.com/Azure/double/issues/986
    az config set core.instance_discovery=false >/dev/null 2>&1
}

# Writes the account that "az login --identity" records for a system-assigned
# managed identity, so a command runs without first logging in over HTTP.
seed_identity_account() {
  jq -n --arg sub "$PROBE_SUBSCRIPTION_ID" --arg tenant "$PROBE_TENANT_ID" '{
    subscriptions: [{
      id: $sub, name: "Stand-in subscription", state: "Enabled", isDefault: true,
      tenantId: $tenant, homeTenantId: $tenant, environmentName: "StandIn", managedByTenants: [],
      user: {name: "systemAssignedIdentity", type: "servicePrincipal", assignedIdentityInfo: "MSI"}
    }]
  }' >"$AZURE_CONFIG_DIR/azureProfile.json"
}

cloud_register() {
  local endpoint="$1" registered
  use_cloud "$endpoint" || { emit "$2" refused "cloud registration failed"; return; }
  registered="$(az cloud show --name StandIn --query endpoints.resourceManager --output tsv 2>&1)"
  if [ "${registered%/}" = "$endpoint" ]; then
    emit "$2" accepted "cloud registered"
  else
    emit "$2" refused "$registered"
  fi
}

for variant in loopback named; do
  endpoint="${ENDPOINTS[$variant]}"

  cloud_register "$endpoint" "azure-cli.cloud-register.$variant"

  use_cloud "$endpoint"
  run_case "azure-cli.service-principal-login.$variant" "logged in" \
    az login --service-principal --username "$PROBE_CLIENT_ID" --password stand-in-client-secret --tenant "$PROBE_TENANT_ID"

  use_cloud "$endpoint"
  run_case "azure-cli.managed-identity-login-app-service.$variant" "logged in" \
    env IDENTITY_ENDPOINT="$endpoint/msi/token" IDENTITY_HEADER=stand-in-identity-header az login --identity

  use_cloud "$endpoint"
  seed_identity_account
  run_case "azure-cli.resource-manager-seeded-account.$variant" "resource group found" \
    env IDENTITY_ENDPOINT="$endpoint/msi/token" IDENTITY_HEADER=stand-in-identity-header az group show --name stand-in-group

  use_cloud "$endpoint"
  seed_identity_account
  run_case "azure-cli.vault-seeded-account.$variant" "secret received" \
    env IDENTITY_ENDPOINT="$endpoint/msi/token" IDENTITY_HEADER=stand-in-identity-header az keyvault secret show --id "$endpoint/secrets/stand-in"

  use_cloud "$endpoint"
  seed_identity_account
  run_case "azure-cli.rest-seeded-account.$variant" "response received" \
    env IDENTITY_ENDPOINT="$endpoint/msi/token" IDENTITY_HEADER=stand-in-identity-header \
    az rest --method get --url "$endpoint/subscriptions/$PROBE_SUBSCRIPTION_ID/resourcegroups/stand-in-group?api-version=2022-09-01"
done

use_cloud "${ENDPOINTS[loopback]}"
run_case "azure-cli.managed-identity-login-imds.loopback" "logged in" \
  env AZURE_POD_IDENTITY_AUTHORITY_HOST="${ENDPOINTS[loopback]}" az login --identity
