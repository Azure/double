#!/usr/bin/env python3
"""Stand in for the `azure-double` executable in a client image.

It sends the launch commands of the location tests to the adapter in the product image,
`product.py`, and stops the product when the test ends this process.
"""

import json
import signal
import sys
from urllib.request import ProxyHandler, Request, build_opener

ADAPTER = "http://localhost:18445"
opener = build_opener(ProxyHandler({}))


def send(path, value):
    request = Request(ADAPTER + path, data=json.dumps(value).encode(),
                      headers={"Content-Type": "application/json"})
    with opener.open(request, timeout=30) as response:
        return json.load(response)


if sys.argv[1:] == ["certificate", "export"]:
    with opener.open(ADAPTER, timeout=30) as response:
        print(json.load(response)["root"])
elif sys.argv[1:2] == ["start"]:
    signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGTERM})
    print(json.dumps(send("/start", {"args": sys.argv[1:]})), flush=True)
    signal.sigwait({signal.SIGTERM})
    send("/stop", {})
else:
    raise SystemExit("The acceptance adapter supports start and certificate export.")
