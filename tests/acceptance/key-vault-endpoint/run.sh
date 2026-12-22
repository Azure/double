#!/usr/bin/env bash
# Runs the released-client check for vault endpoints in one container whose only network interface
# is loopback; README.md lists what the image needs. It installs the locked clients from local
# package directories, starts Azure Double with HTTPS origins, imports a synthetic tenant, and runs
# the .NET check, which prints one PASS or FAIL line per case. Vault endpoints are names under
# vault.azure-double.localhost, so the container's resolver must answer them with loopback
# (RFC 6761, section 6.3), as glibc's myhostname module does with "hosts: files myhostname" in
# /etc/nsswitch.conf.
#
# Usage: run.sh <azure-double> <nuget-package-directory>
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
product=$1 packages=$2
work=$(mktemp -d)
export HOME="$work/home" DOTNET_CLI_HOME="$work/home" NUGET_PACKAGES="$work/nuget"
export DOTNET_NOLOGO=1 DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1
mkdir -p "$HOME"

. /etc/os-release
interfaces=$(ls /sys/class/net | tr '\n' ' ')
echo "environment: $ID $VERSION_ID, uid $(id -u), network interfaces: $interfaces"
if [ "$interfaces" != "lo " ]; then
  echo "FAIL setup: the check needs a container whose only network interface is loopback"
  exit 2
fi

resolved=$(getent ahosts probe.vault.azure-double.localhost | cut -d' ' -f1 | sort -u | tr '\n' ' ')
echo "probe.vault.azure-double.localhost resolves to: ${resolved:-nothing}"
case "$resolved" in
  ""|*[!0-9a-f.:\ ]*) echo "FAIL setup: names under vault.azure-double.localhost must resolve to loopback"; exit 2 ;;
esac
for address in $resolved; do
  case "$address" in 127.*|::1) ;; *) echo "FAIL setup: $address is not loopback"; exit 2 ;; esac
done

cp -R "$here/dotnet" "$work/dotnet"
cat > "$work/dotnet/nuget.config" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<configuration><packageSources><clear /><add key="local" value="$packages" /></packageSources></configuration>
EOF
(cd "$work/dotnet" && dotnet restore --locked-mode --configfile nuget.config >"$work/restore.log" 2>&1 \
  && dotnet build --no-restore -c Release >"$work/build.log" 2>&1) \
  || { cat "$work/restore.log" "$work/build.log" 2>/dev/null | tail -30; echo "FAIL setup: .NET build"; exit 2; }
python3 -c 'import json, sys; d = json.load(open(sys.argv[1]))["dependencies"]["net10.0"]; print(".NET SDK", sys.argv[2] + "; packages:", ", ".join(n + " " + v["resolved"] for n, v in sorted(d.items()) if n.startswith(("Azure.", "Microsoft.Identity.Client"))))' \
  "$here/dotnet/packages.lock.json" "$(dotnet --version)"

"$product" --version
# Every listener takes a free port; the readiness line names the ports it got.
"$product" start --portal-port 0 --resource-manager-origin https://localhost:0 \
  --authority-origin https://localhost:0 --graph-port 0 \
  --key-vault-origin https://localhost:0 --output json >"$work/ready.json" 2>"$work/product.log" &
pid=$!
trap 'kill $pid 2>/dev/null; wait $pid 2>/dev/null' EXIT
for _ in $(seq 1 600); do grep -q '"ready":true' "$work/ready.json" 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.1; done
if ! grep -q '"ready":true' "$work/ready.json" 2>/dev/null; then tail -20 "$work/product.log"; echo "FAIL setup: Azure Double did not start"; exit 2; fi
echo "ready: $(head -c 800 "$work/ready.json")"
read -r portal resource_manager authority vault_port < <(python3 -c 'import json, sys, urllib.parse; e = json.load(open(sys.argv[1]))["endpoints"]; print(e["portal"], e["resourceManager"], e["authority"], urllib.parse.urlsplit(e["keyVault"]).port)' "$work/ready.json")
if [ -z "$vault_port" ]; then echo "FAIL setup: no Key Vault port in the readiness line"; exit 2; fi
export PORTAL="$portal" VAULT_PORT="$vault_port"
"$product" certificate export >"$work/root.pem"
export SSL_CERT_FILE="$work/root.pem" CLIENT_SECRET=synthetic-client-secret

python3 - <<'EOF' || { echo "FAIL setup: tenant import"; exit 2; }
import json, os, urllib.request
tenant = "11111111-1111-4111-8111-111111111111"
document = {"document": {
    "organization": {"id": tenant, "displayName": "Synthetic Tenant"},
    "subscriptions": [{"subscriptionId": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "displayName": "Synthetic Subscription"}],
    "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": "22222222-2222-4222-8222-222222222222",
        "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666", "secretText": "synthetic-client-secret",
            "startDateTime": "2020-01-01T00:00:00Z", "endDateTime": "2099-01-01T00:00:00Z"}]}],
    "servicePrincipals": [
        {"id": "3333cccc-3333-4333-8333-33333333cccc", "appId": "22222222-2222-4222-8222-222222222222"},
        {"id": "55555555-5555-4555-8555-555555555555", "appId": "cfa8b339-82a2-471a-a3c9-0fc0be7a4093",
         "servicePrincipalNames": ["cfa8b339-82a2-471a-a3c9-0fc0be7a4093", "https://vault.azure-double.localhost:" + os.environ["VAULT_PORT"]]},
        {"id": "77777777-7777-4777-8777-777777777777", "appId": "797f4846-ba00-4fd7-ba43-dac1f8f63013",
         "servicePrincipalNames": ["797f4846-ba00-4fd7-ba43-dac1f8f63013", "https://management.azure.com/", "https://management.azure.com"]}]}}
request = urllib.request.Request(os.environ["PORTAL"] + "api/management/tenants",
    data=json.dumps(document).encode(), headers={"Content-Type": "application/json"}, method="POST")
print("tenant import:", urllib.request.urlopen(request, timeout=10).status)
EOF

rc=0
dotnet "$work/dotnet/bin/Release/net10.0/EndpointAcceptance.dll" "$resource_manager" "$authority" || rc=1
echo "result: $([ $rc -eq 0 ] && echo passed || echo failed)"
exit $rc
