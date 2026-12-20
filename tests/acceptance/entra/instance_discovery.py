"""Validate the local authority through its own instance discovery with released MSAL for Python.

MSAL for Python validates an authority whose host isn't a Microsoft cloud's by asking an instance
discovery endpoint about it before it reads the authority's metadata. By default that endpoint is
on login.microsoftonline.com. With instance_discovery set to the authority's own discovery
address, MSAL asks Azure Double instead and keeps authority validation on.

Run it in an Azure Linux container with only the loopback interface, with azure-double on PATH
and the packages in requirements.txt installed. It starts Azure Double with an HTTPS authority,
then checks four clients:

- instance_discovery names the authority's discovery address: MSAL validates the authority and
  gets a token;
- the same address with an authority on another host: Azure Double answers invalid_instance and
  MSAL refuses the authority, so the validation is real;
- default instance discovery: MSAL asks login.microsoftonline.com, which a machine without a
  network can't reach, and Azure Double receives no request;
- the discovery address with a wrong client secret: after Azure Double refuses the token
  request, MSAL looks up the authority's aliases on login.microsoftonline.com and raises a
  connection error instead of returning the refusal.
"""

import json
import logging
import os
from pathlib import Path
import re
import secrets
import select
import subprocess
import tempfile
import uuid

import msal
import requests

TENANT = str(uuid.uuid4())
CLIENT = str(uuid.uuid4())
MANAGEMENT = "797f4846-ba00-4fd7-ba43-dac1f8f63013"
SCOPE = ["https://management.core.windows.net//.default"]
WORLD_WIDE = "login.microsoftonline.com"


class Connections(logging.Handler):
    """Collects the hosts urllib3 opens connections to, as its DEBUG log names them."""

    def __init__(self):
        super().__init__(logging.DEBUG)
        self.hosts = []

    def emit(self, record):
        found = re.match(r"Starting new HTTPS connection \(\d+\): ([^:]+):(\d+)", record.getMessage())
        if found:
            self.hosts.append(f"{found[1]}:{found[2]}")


def tenant(secret):
    return {
        "organization": {
            "id": TENANT,
            "displayName": "Fabrikam",
            "verifiedDomains": [{"name": "fabrikam.example", "isDefault": True, "isInitial": True, "type": "Managed"}],
        },
        "applications": [{
            "id": str(uuid.uuid4()), "appId": CLIENT, "displayName": "Discovery Checker",
            "passwordCredentials": [{"keyId": str(uuid.uuid4()), "displayName": "test", "secretText": secret}],
        }],
        "servicePrincipals": [
            {"id": str(uuid.uuid4()), "appId": CLIENT, "displayName": "Discovery Checker"},
            {
                "id": str(uuid.uuid4()), "appId": MANAGEMENT,
                "displayName": "Windows Azure Service Management API",
                "servicePrincipalNames": [MANAGEMENT, "https://management.core.windows.net/"],
            },
        ],
    }


class Log:
    """Reads the requests Azure Double logged since the last read."""

    def __init__(self, path):
        self.path, self.seen = path, 0

    def read(self):
        lines = self.path.read_text().splitlines() if self.path.exists() else []
        new, self.seen = lines[self.seen:], len(lines)
        return [(e["method"], e["path"], e["status"]) for e in map(json.loads, new) if e["host"] == "authority"]


def check(authority, root, secret, log, connections):
    origin = authority.removesuffix("/")
    port = origin.rsplit(":", 1)[1]
    discovery = f"{origin}/common/discovery/instance"

    def client(address=f"{origin}/{TENANT}", credential=secret, **options):
        connections.hosts.clear()
        return msal.ConfidentialClientApplication(
            CLIENT, client_credential=credential, authority=address, verify=root, **options)

    app = client(instance_discovery=discovery)
    result = app.acquire_token_for_client(SCOPE)
    assert "access_token" in result, {k: v for k, v in result.items() if k != "access_token"}
    print("discovery address:", result["token_type"], "expires_in", result["expires_in"])
    assert result["token_type"] == "Bearer" and result["expires_in"] > 0
    assert log.read() == [
        ("GET", "/common/discovery/instance", 200),
        ("GET", f"/{TENANT}/v2.0/.well-known/openid-configuration", 200),
        ("POST", f"/{TENANT}/oauth2/v2.0/token", 200),
    ]
    assert set(connections.hosts) == {f"localhost:{port}"}, connections.hosts

    try:
        client(address=f"https://login.fabrikam.example/{TENANT}", instance_discovery=discovery)
    except ValueError as refused:
        print("another host:", str(refused).split(":")[0])
        assert str(refused).startswith("invalid_instance:")
    else:
        raise AssertionError("MSAL accepted an authority that Azure Double doesn't serve")
    assert log.read() == [("GET", "/common/discovery/instance", 400)]

    try:
        client()
    except requests.exceptions.ConnectionError:
        print("default discovery: connection error to", *sorted(set(connections.hosts)))
    else:
        raise AssertionError("MSAL reached instance discovery without a network")
    assert set(connections.hosts) == {f"{WORLD_WIDE}:443"}, connections.hosts
    assert log.read() == []

    app = client(credential="not-the-secret", instance_discovery=discovery)
    try:
        app.acquire_token_for_client(SCOPE)
    except requests.exceptions.ConnectionError:
        print("wrong secret: connection error to", connections.hosts[-1])
    else:
        raise AssertionError("MSAL returned the refusal without looking up aliases")
    assert connections.hosts[-1] == f"{WORLD_WIDE}:443", connections.hosts
    assert log.read() == [
        ("GET", "/common/discovery/instance", 200),
        ("GET", f"/{TENANT}/v2.0/.well-known/openid-configuration", 200),
        ("POST", f"/{TENANT}/oauth2/v2.0/token", 401),
    ]


def main():
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    assert msal.__version__ == "1.40.0", msal.__version__
    connections = Connections()
    logging.getLogger("urllib3.connectionpool").addHandler(connections)
    logging.getLogger("urllib3.connectionpool").setLevel(logging.DEBUG)
    with tempfile.TemporaryDirectory() as home:
        env = {"PATH": os.environ["PATH"], "HOME": home, "XDG_STATE_HOME": home}
        secret = secrets.token_urlsafe(24)
        seed = Path(home, "tenant.json")
        seed.write_text(json.dumps(tenant(secret)))
        log = Path(home, "requests.jsonl")
        command = [
            "azure-double", "start", "--output", "json", "--seed", str(seed), "--request-log", str(log),
            "--portal-port", "0", "--resource-manager-port", "0", "--graph-port", "0", "--key-vault-port", "0",
            "--authority-origin", "https://localhost:0",
        ]
        with subprocess.Popen(command, env=env, stdout=subprocess.PIPE) as server:
            try:
                if not select.select([server.stdout], [], [], 10)[0]:
                    raise TimeoutError("Azure Double did not report readiness")
                authority = json.loads(server.stdout.readline())["endpoints"]["authority"]
                root = Path(home, "root.pem")
                root.write_bytes(subprocess.check_output(
                    ["azure-double", "certificate", "export"], env=env, timeout=10))
                check(authority, str(root), secret, Log(log), connections)
            finally:
                server.terminate()
    print("MSAL for Python", msal.__version__, "validated the local authority through its own instance discovery.")


if __name__ == "__main__":
    main()
