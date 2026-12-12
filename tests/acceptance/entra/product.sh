#!/usr/bin/env bash
set -euo pipefail
export XDG_DATA_HOME=/state
exec /product start --authority-origin https://login.microsoftonline.com --portal-port 18080 --graph-port 18081 --resource-manager-port 18082 --key-vault-port 18083 --host-certificate login.microsoftonline.com=/certs/authority.pem,/certs/authority.key --output json
