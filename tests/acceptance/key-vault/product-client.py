#!/usr/bin/env python3
"""Connect test launch commands to the separately packaged product."""

import json
import sys
import time
from urllib.request import ProxyHandler, Request, build_opener

opener = build_opener(ProxyHandler({}))
if sys.argv[1:3] == ["certificate", "export"]:
  with opener.open("http://localhost:18445/", timeout=30) as response:
    print(json.load(response)["root"])
elif sys.argv[1:2] == ["start"]:
  # The product creates its own certificate. Never send client paths or key material.
  if (sys.argv[2:13] != ["--portal-port", "0", "--resource-manager-port", "0",
                         "--authority-origin", "https://localhost:0", "--graph-port", "0",
                         "--key-vault-origin", "https://vault.azure-double.localhost:0",
                         "--host-certificate"]
      or sys.argv[14:] != ["--output", "json"]
      or not sys.argv[13].startswith("vault.azure-double.localhost=")):
    raise SystemExit("Expected the Key Vault acceptance launch options.")
  with opener.open(Request("http://localhost:18445/start", data=b""), timeout=30) as response:
    print(json.dumps({"endpoints": json.load(response)["endpoints"]}), flush=True)
  while True:
    time.sleep(3600)
elif sys.argv[1:3] == ["fault", "set"]:
  request = Request("http://localhost:18445/command",
            data=json.dumps({"args": sys.argv[1:]}).encode(),
            headers={"Content-Type": "application/json"})
  with opener.open(request, timeout=30) as response:
    result = json.load(response)
  sys.stdout.write(result["stdout"])
  sys.stderr.write(result["stderr"])
  raise SystemExit(result["exit_code"])
else:
  raise SystemExit("The acceptance adapter supports start, certificate export and fault set.")
