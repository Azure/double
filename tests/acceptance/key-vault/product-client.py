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
