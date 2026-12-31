"""Start Azure Double and set up tenants for the location tests.

The client tests in `list_locations_sdk.py` and `list_locations_cli.py` share this setup, and so do
the `compute` and `entra` suites. It uses only the standard library, so it runs in the image of any
client.
"""

import argparse
import json
import os
from pathlib import Path
import select
import ssl
import subprocess
import tempfile
import traceback
from urllib.parse import urlencode
from urllib.request import HTTPSHandler, ProxyHandler, Request, build_opener
import uuid

REPOSITORY = Path(__file__).resolve().parents[3]
# The recorded regions that the scenarios compare with.
RECORDED = Path(os.environ.get(
    "ARM_LOCATIONS_FILE", REPOSITORY / "crates/azure-double-arm/src/public-locations.json"))
ARM_APP = "797f4846-ba00-4fd7-ba43-dac1f8f63013"
SCOPE = "https://management.azure.com/.default"
TENANT = "11111111-1111-4111-8111-111111111111"
OTHER_TENANT = "22222222-2222-4222-8222-222222222222"
SUBSCRIPTION = "aaaaaaaa-0000-4000-8000-000000000001"


class Tenant:
    """A tenant with one application, which can sign in, and the subscriptions it holds."""

    def __init__(self, tenant, subscriptions):
        self.id = tenant
        self.subscriptions = subscriptions
        self.client = str(uuid.uuid4())
        self.secret = None  # Product sets it from add-password, which returns it once.

    def document(self):
        return {
            "organization": {"id": self.id, "displayName": "Contoso",
                             "verifiedDomains": [{"name": f"{self.id[:8]}.example"}]},
            "applications": [{"id": self.client, "appId": self.client}],
            "servicePrincipals": [
                {"id": str(uuid.uuid4()), "appId": self.client},
                {"id": str(uuid.uuid4()), "appId": ARM_APP, "servicePrincipalNames": [
                    ARM_APP, "https://management.azure.com/", "https://management.azure.com",
                    "https://management.core.windows.net/", "https://management.core.windows.net"]},
            ],
            "subscriptions": [{"subscriptionId": subscription, "displayName": name}
                              for subscription, name in self.subscriptions.items()],
        }


class Product:
    """One running Azure Double with its own empty state."""

    def __init__(self, *tenants, options=()):
        self.tenants = tenants
        self.options = options

    def __enter__(self):
        self.folder = tempfile.TemporaryDirectory()
        self.home = Path(self.folder.name)
        self.env = {"PATH": os.environ["PATH"], "HOME": str(self.home),
                    "XDG_STATE_HOME": str(self.home)}
        binary = os.environ.get("AZURE_DOUBLE_BIN", "azure-double")
        command = [binary, "start", "--output", "json", "--portal-port", "0"]
        for service in ("resource-manager", "authority", "graph", "key-vault"):
            command.extend([f"--{service}-origin", "https://localhost:0"])
        command.extend(self.options)
        self.process = subprocess.Popen(command, env=self.env, stdout=subprocess.PIPE, text=True)
        try:
            if not select.select([self.process.stdout], [], [], 30)[0]:
                raise TimeoutError("Azure Double didn't report readiness.")
            self.endpoints = json.loads(self.process.stdout.readline())["endpoints"]
            self.root = self.home / "root.pem"
            self.root.write_text(subprocess.check_output(
                [binary, "certificate", "export"], env=self.env, text=True, timeout=30))
            self.arm = self.endpoints["resourceManager"].removesuffix("/")
            self.http = build_opener(ProxyHandler({}), HTTPSHandler(
                context=ssl.create_default_context(cafile=str(self.root))))
            for tenant in self.tenants:
                self.manage("POST", "tenants", {"document": tenant.document()})
                tenant.secret = self.manage(
                    "POST", f"tenants/{tenant.id}/applications/{tenant.client}/add-password",
                    {})["secretText"]
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        self.process.terminate()
        self.process.wait(timeout=15)
        self.process.stdout.close()
        self.folder.cleanup()

    def send(self, method, url, body=None, headers=None):
        request = Request(url, data=body, method=method, headers=headers or {})
        with self.http.open(request, timeout=30) as response:
            return response.status, json.load(response)

    def manage(self, method, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        return self.send(method, f"{self.endpoints['portal']}api/management/{path}", data,
                         {"Content-Type": "application/json"})[1]

    def token(self, tenant):
        """A Resource Manager access token from the local authority."""
        form = urlencode({"grant_type": "client_credentials", "client_id": tenant.client,
                          "client_secret": tenant.secret, "scope": SCOPE}).encode()
        _, answer = self.send(
            "POST", f"{self.endpoints['authority']}{tenant.id}/oauth2/v2.0/token", form,
            {"Content-Type": "application/x-www-form-urlencoded"})
        return answer["access_token"]

    def location_requests(self):
        """The location requests in the product's request log."""
        return [entry for entry in self.manage("GET", "requests?host=resourceManager")
                if entry["path"].endswith("/locations")]


def recorded():
    """The recorded regions by name."""
    document = json.loads(RECORDED.read_text(encoding="utf-8"))
    return {region["name"]: region for region in document["locations"]}


def by_name(entries):
    """Location entries by name, each of which occurs once."""
    found = {entry["name"]: entry for entry in entries}
    assert len(found) == len(entries), "a location name repeats"
    return found


def regions(entries):
    """The entries of type Region by name."""
    return by_name([entry for entry in entries if entry["type"] == "Region"])


def main(tests):
    """Run the named tests, or every test, and exit 1 when one fails."""
    names = {test.__name__: test for test in tests}
    parser = argparse.ArgumentParser()
    parser.add_argument("tests", nargs="*", metavar="test", help=", ".join(names))
    selected = parser.parse_args().tests or list(names)
    unknown = [name for name in selected if name not in names]
    if unknown:
        parser.error(f"unknown test: {', '.join(unknown)}")
    failed = False
    for name in selected:
        try:
            names[name]()
        except Exception:
            traceback.print_exc()
            failed = True
            print(f"FAIL {name}", flush=True)
        else:
            print(f"PASS {name}", flush=True)
    raise SystemExit(failed)
