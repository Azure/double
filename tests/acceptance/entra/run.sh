#!/usr/bin/env bash
set -euo pipefail

# Run inside a fresh, egress-blocked browser container, with the built product and suite mounted.
state=$(mktemp -d)
product_pid=
cleanup() {
  if [ -n "$product_pid" ]; then
    kill "$product_pid" 2>/dev/null || true
    wait "$product_pid" 2>/dev/null || true
  fi
  rm -rf "$state"
}
trap cleanup EXIT
export XDG_DATA_HOME="$state/data"
export HOME="$state/home"
mkdir -p "$HOME" "$state/trust"
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=Acceptance-root \
  -keyout "$state/root.key" -out "$state/root.pem" >/dev/null 2>&1
openssl req -newkey rsa:2048 -nodes -subj /CN=login.microsoftonline.com \
  -keyout "$state/authority.key" -out "$state/authority.csr" >/dev/null 2>&1
printf 'subjectAltName=DNS:login.microsoftonline.com,DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n' > "$state/extensions"
openssl x509 -req -in "$state/authority.csr" -CA "$state/root.pem" -CAkey "$state/root.key" \
  -CAcreateserial -days 1 -extfile "$state/extensions" -out "$state/authority.pem" >/dev/null 2>&1
cp "$state/root.pem" "$state/trust/root.pem"
openssl rehash "$state/trust"
mkdir -p "$HOME/.pki/nssdb"
certutil -N --empty-password -d "sql:$HOME/.pki/nssdb"
certutil -A -d "sql:$HOME/.pki/nssdb" -n acceptance-root -t 'C,,' -i "$state/root.pem"
export SSL_CERT_DIR="$state/trust:/etc/ssl/certs"
export SSL_CERT_FILE="$state/root.pem"
export AUTHORITY_ORIGIN="${AUTHORITY_ORIGIN:-https://login.microsoftonline.com}"
export PORTAL_ORIGIN=http://localhost:18080
export CHROMIUM_EXECUTABLE=/ms-playwright/chromium-1255/chrome-linux64/chrome
export PLAYWRIGHT_BROWSERS_PATH=/ms-playwright
export PLAYWRIGHT_NODEJS_PATH=/runner/.playwright/node/linux-x64/node
export AUTHORITY_CERT="$state/authority.pem"
export AUTHORITY_KEY="$state/authority.key"
"${PRODUCT:?Set PRODUCT to the built azure-double binary.}" start \
  --authority-origin "$AUTHORITY_ORIGIN" --portal-port 18080 --graph-port 18081 \
  --resource-manager-port 18082 --key-vault-port 18083 \
  --host-certificate "login.microsoftonline.com=$state/authority.pem,$state/authority.key" \
  --output json > "$state/product.log" 2> "$state/product.err" &
product_pid=$!
for attempt in $(seq 1 100); do
  if curl --silent --fail "$PORTAL_ORIGIN/api/management/tenants" >/dev/null; then break; fi
  if ! kill -0 "$product_pid" 2>/dev/null; then
    cat "$state/product.err"
    exit 1
  fi
  sleep 0.1
done
curl --silent --fail "$PORTAL_ORIGIN/api/management/tenants" >/dev/null
"$PRODUCT" certificate export > "$state/trust/installation.pem"
openssl rehash "$state/trust"
certutil -A -d "sql:$HOME/.pki/nssdb" -n installation-root -t 'C,,' -i "$state/trust/installation.pem"
dotnet "${SUITE:?Set SUITE to the compiled Entra.Acceptance.dll.}" "$@"
