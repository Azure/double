#!/usr/bin/env bash
set -euo pipefail
variant=${1:?Choose standalone or web.}
printf '127.0.0.1 login.microsoftonline.com\n' >> /etc/hosts
export HOME=/tmp/client-home
mkdir -p "$HOME/.pki/nssdb" /tmp/trust
cp /certs/root.pem /tmp/trust/root.pem
openssl rehash /tmp/trust
certutil -N --empty-password -d "sql:$HOME/.pki/nssdb"
certutil -A -d "sql:$HOME/.pki/nssdb" -n acceptance-root -t 'C,,' -i /certs/root.pem
export SSL_CERT_DIR=/tmp/trust:/etc/ssl/certs
export SSL_CERT_FILE=/certs/root.pem
export AUTHORITY_ORIGIN=https://login.microsoftonline.com
export PORTAL_ORIGIN=http://localhost:18080
export AUTHORITY_CERT=/certs/authority.pem
export AUTHORITY_KEY=/certs/authority.key
export CHROMIUM_EXECUTABLE=/ms-playwright/chromium-1255/chrome-linux64/chrome
export PLAYWRIGHT_BROWSERS_PATH=/ms-playwright
export PLAYWRIGHT_NODEJS_PATH=/clients/$variant/.playwright/node/linux-x64/node
if [ "${2:-}" = serve ]; then
  mkdir -p /tmp/results
  export ACCEPTANCE_RESULTS=/tmp/results/results.json
  export ACCEPTANCE_RESULTS_PORT=${3:-18590}
  exec dotnet /clients/$variant/Entra.Acceptance.dll
fi
status=0
dotnet /clients/$variant/Entra.Acceptance.dll || status=$?
if [ -n "${GENERATED_RESULTS:-}" ] && [ -f "$GENERATED_RESULTS" ]; then
  cat "$GENERATED_RESULTS"
fi
exit "$status"
