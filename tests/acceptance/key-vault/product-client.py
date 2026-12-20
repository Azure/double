#!/usr/bin/env python3
"""Connect test launch commands to the separately packaged product."""

import json
from pathlib import Path
import sys
import time
from urllib.request import ProxyHandler, Request, build_opener

opener = build_opener(ProxyHandler({}))
if sys.argv[1:3] == ["certificate", "export"]:
  with opener.open("http://localhost:18445/", timeout=30) as response:
    print(json.load(response)["root"])
elif sys.argv[1:2] == ["start"]:
  args = sys.argv[1:]
  certificates = {}
  trust_roots = {}
  for index, arg in enumerate(args[:-1]):
    if arg == "--host-certificate":
      name, paths = args[index + 1].split("=", 1)
      certificate, key = paths.split(",", 1)
      certificates[name] = {"certificate": Path(certificate).read_text(encoding="ascii"),
                            "key": Path(key).read_text(encoding="ascii")}
      args[index + 1] = name
    elif arg == "--trust-root":
      name = f"trust-root-{index}"
      trust_roots[name] = Path(args[index + 1]).read_text(encoding="ascii")
      args[index + 1] = name
  body = json.dumps({"args": args, "hostCertificates": certificates,
                     "trustRoots": trust_roots}).encode()
  request = Request("http://localhost:18445/start", data=body,
                    headers={"Content-Type": "application/json"})
  with opener.open(request, timeout=30) as response:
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
