"""Reports what a container in the product's network namespace can reach, as one JSON object.

Arguments are a mode, a wait in seconds, and loopback ports. Both modes wait for each port to
accept a connection. `boundary` also tries external addresses and a public name lookup, then
looks up MARKER so the name recorder's log shows where client lookups begin.
"""
import json, socket, sys, time

MARKER = "boundary.acceptance.invalid"
mode, seconds, ports = sys.argv[1], float(sys.argv[2]), [int(p) for p in sys.argv[3:]]
deadline = time.monotonic() + seconds


def connect(address, port):
    try:
        with socket.socket(socket.AF_INET6 if ":" in address else socket.AF_INET) as s:
            s.settimeout(5)
            s.connect((address, port))
        return "connected"
    except OSError as error:
        return error.strerror or repr(error)


def lookup(name):
    try:
        return "resolved to " + socket.getaddrinfo(name, 443)[0][4][0]
    except socket.gaierror as error:
        return error.strerror


local, findings = {}, []
for port in ports:
    while (result := connect("127.0.0.1", port)) != "connected" and time.monotonic() < deadline:
        time.sleep(0.5)
    local[str(port)] = result
    if result != "connected":
        findings.append(f"no listener on 127.0.0.1:{port} after {seconds:g} s: {result}")
observed = {"local": local}
if mode == "boundary":
    # Until the recorder answers, lookups fail as temporary.
    while (name := lookup("example.com")).startswith("Temporary") and time.monotonic() < deadline:
        time.sleep(0.5)
    external = {a: connect(a, 443) for a in ("1.1.1.1", "2606:4700:4700::1111")}
    observed |= {"external": external, "public name example.com": name}
    findings += [f"external connection to {a} succeeded" for a, r in external.items() if r == "connected"]
    if not name.endswith("not known"):
        findings.append(f"looking up example.com gave: {name}")
    lookup(MARKER)
print(json.dumps({"observed": observed, "findings": findings}))
