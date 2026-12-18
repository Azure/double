#!/usr/bin/env bash
# Runs the Contoso Expenses sample against a fresh Azure Double on this machine.
#
# The script starts Azure Double with its HTTPS sign-in authority, loads the sample's fictional
# Contoso tenant, and runs the app at http://localhost:5000. The users' password and the app's
# client secret are new for each run and stay in the sample's state directory. Ctrl+C stops the app
# and Azure Double.
set -euo pipefail

sample=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
state="${XDG_STATE_HOME:-$HOME/.local/state}/contoso-expenses-sample"
portal=http://127.0.0.1:7400
app_url=http://localhost:5000
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1

step() { printf '==> %s\n' "$*"; }
fail() {
    printf 'run.sh: %s\n' "$*" >&2
    exit 1
}

# Waits up to 60 seconds for a URL to answer, while the process with the given ID runs.
wait_for() {
    local url=$1 pid=$2 log=$3
    for _ in $(seq 120); do
        curl --noproxy '*' -fsS -o /dev/null "$url" 2>/dev/null && return 0
        kill -0 "$pid" 2>/dev/null || fail "the process stopped before $url answered; see $log"
        sleep 0.5
    done
    fail "$url didn't answer within 60 seconds; see $log"
}

for tool in azure-double dotnet openssl curl; do
    command -v "$tool" >/dev/null || fail "$tool isn't on PATH. Run the sample in its dev container, which has it."
done
if curl --noproxy '*' -fsS -o /dev/null "$portal/api/status" 2>/dev/null; then
    fail "an Azure Double is already running at $portal. Stop it and run the sample again: the sample starts its own."
fi
mkdir -p "$state"
chmod 700 "$state"
password="Contoso-$(openssl rand -hex 6)"
client_secret=$(openssl rand -hex 24)

step 'Building the app'
# The image's restore audited the locked packages; this build runs offline, so it skips the audit.
dotnet build "$sample/app/ContosoExpenses.csproj" --configuration Release --nologo --verbosity quiet -p:NuGetAudit=false

step "Starting Azure Double (its output goes to $state/azure-double.log)"
azure-double start --authority-origin https://localhost:7402 >"$state/azure-double.log" 2>&1 &
double_pid=$!
app_pid=
stop() {
    trap - EXIT INT TERM
    [ -n "$app_pid" ] && kill "$app_pid" 2>/dev/null || true
    kill "$double_pid" 2>/dev/null || true
    wait 2>/dev/null || true
}
trap stop EXIT
trap 'stop; exit 130' INT TERM
wait_for "$portal/api/status" "$double_pid" "$state/azure-double.log"

step 'Loading the fictional Contoso tenant from azure-double/tenant.json'
sed -e "s/{{USER_PASSWORD}}/$password/g" -e "s/{{CLIENT_SECRET}}/$client_secret/g" \
    "$sample/azure-double/tenant.json" >"$state/tenant.json"
chmod 600 "$state/tenant.json"
azure-double tenant import --document "$state/tenant.json" >"$state/tenant-import.log"

step 'Starting Contoso Expenses'
(
    cd "$sample/app"
    # The app trusts Azure Double's installation root, which issued the sign-in authority's
    # certificate, through SSL_CERT_DIR in this shell only.
    eval "$(azure-double certificate env)"
    export ASPNETCORE_URLS="$app_url" ASPNETCORE_ENVIRONMENT=Development
    export AzureAd__ClientCredentials__0__ClientSecret="$client_secret"
    exec dotnet bin/Release/net10.0/ContosoExpenses.dll
) &
app_pid=$!
wait_for "$app_url/" "$app_pid" 'the output above'

cat <<EOF

Sign in as either fictional user below, with the password $password
  adele.vance@contoso.example  Adele Vance
  alex.wilber@contoso.example  Alex Wilber
Contoso Expenses is ready at $app_url
Press Ctrl+C to stop the app and Azure Double.
EOF
wait "$app_pid"
