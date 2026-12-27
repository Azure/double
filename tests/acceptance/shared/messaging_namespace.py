"""The messaging namespace that a suite's Python acceptance tests send to and receive from.

A host name belongs to one namespace, so a run creates one for all its tests, and each test creates
its own entities in it. `create` makes a synthetic tenant with one application and one subscription
through the management API, signs in as that application, and creates a namespace through Resource
Manager. Every identifier and secret is generated. The connections to the authority and Resource
Manager use HTTPS with certificate validation, and the root comes from `SSL_CERT_FILE`.
"""

import argparse
import json
import os
from pathlib import Path
import secrets
import ssl
import sys
import urllib.parse
import urllib.request
import uuid

from suite_runner import run_suite

PORTAL = "http://127.0.0.1:7400/"
RESOURCE_MANAGER = "https://localhost:7401/"
AUTHORITY = "https://localhost:7402/"
MANAGEMENT = "https://management.azure.com/"
# The application that stands for Azure Resource Manager in every tenant.
MANAGEMENT_APPLICATION = "797f4846-ba00-4fd7-ba43-dac1f8f63013"
# Gives the run's namespace to the process of each test, or why the run has none.
VARIABLE = "ACCEPTANCE_MESSAGING_NAMESPACE"
SETUP_ERROR = "ACCEPTANCE_MESSAGING_SETUP_ERROR"


def send(method, url, body=None, headers=None):
    request = urllib.request.Request(url, data=body, headers=headers or {}, method=method)
    # Loopback only: never a proxy.
    opener = urllib.request.build_opener(
        urllib.request.ProxyHandler({}), urllib.request.HTTPSHandler(context=ssl.create_default_context()))
    with opener.open(request, timeout=30) as response:
        return json.loads(response.read() or b"null")


class Namespace:
    def __init__(self, url, api_version, token):
        self.url = url
        self.api_version = api_version
        self.token = token
        self.headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}

    @classmethod
    def of_the_run(cls):
        check(SETUP_ERROR not in os.environ,
              f"the run has no namespace: {os.environ.get(SETUP_ERROR)}")
        return cls(*json.loads(os.environ[VARIABLE]))

    def export(self):
        os.environ[VARIABLE] = json.dumps([self.url, self.api_version, self.token])

    def request(self, method, path, body=None):
        """Sends a request for the namespace, or for a resource under it when `path` names one."""
        content = None if body is None else json.dumps(body).encode()
        return send(method, f"{self.url}{path}?api-version={self.api_version}", content, self.headers)

    def connection_string(self):
        keys = self.request("POST", "/authorizationRules/RootManageSharedAccessKey/listKeys")
        return keys["primaryConnectionString"]


def create(namespace_type, name, api_version):
    """Creates a Standard namespace of `namespace_type`, such as `Microsoft.ServiceBus`."""
    tenant, subscription, client = (str(uuid.uuid4()) for _ in range(3))
    secret = secrets.token_urlsafe(24)
    document = {
        "organization": {"id": tenant, "displayName": "Synthetic Tenant"},
        "subscriptions": [{"subscriptionId": subscription, "displayName": "Synthetic Subscription"}],
        "applications": [{
            "id": str(uuid.uuid4()), "appId": client,
            "passwordCredentials": [{
                "keyId": str(uuid.uuid4()), "secretText": secret,
                "startDateTime": "2020-01-01T00:00:00Z", "endDateTime": "2099-01-01T00:00:00Z",
            }],
        }],
        "servicePrincipals": [
            {"id": str(uuid.uuid4()), "appId": client},
            {
                "id": str(uuid.uuid4()), "appId": MANAGEMENT_APPLICATION,
                "servicePrincipalNames": [MANAGEMENT_APPLICATION, MANAGEMENT, MANAGEMENT.rstrip("/")],
            },
        ],
    }
    send("POST", f"{PORTAL}api/management/tenants", json.dumps({"document": document}).encode(),
         {"Content-Type": "application/json"})
    form = urllib.parse.urlencode({
        "grant_type": "client_credentials", "client_id": client, "client_secret": secret,
        "scope": f"{MANAGEMENT}.default",
    })
    token = send("POST", f"{AUTHORITY}{tenant}/oauth2/v2.0/token", form.encode())["access_token"]
    group = f"{RESOURCE_MANAGER}subscriptions/{subscription}/resourceGroups/python"
    Namespace(group, "2024-11-01", token).request("PUT", "", {"location": "westus"})
    namespace = Namespace(f"{group}/providers/{namespace_type}/namespaces/{name}", api_version, token)
    namespace.request("PUT", "", {"location": "westus", "sku": {"name": "Standard"}})
    return namespace


def with_wrong_key(connection_string):
    """The connection string with a key that the namespace doesn't have."""
    head, _ = connection_string.split("SharedAccessKey=")
    return f"{head}SharedAccessKey={secrets.token_urlsafe(32)}"


def check(condition, what):
    if not condition:
        raise AssertionError(what)


def judge(case, runs):
    """The failures and detail of one case, for `suite_runner.run_suite`."""
    failures = [f"{run.method}: " + ("timed out" if run.code is None else run.stderr.strip()[-600:])
                for run in runs if run.code != 0]
    return failures, "; ".join(failures) or "The released client's assertions passed"


def main(script, tests, *namespace):
    """Runs one of `tests`, or all of them with a results file, as `script`'s arguments say.

    `namespace` holds the arguments of `create`. A test gets the namespace and the path of the root
    that the client trusts. When a run can't create its namespace, each of its tests fails with the
    reason, so the run still writes results.
    """
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--test", choices=sorted(tests))
    mode.add_argument("--results")
    arguments = parser.parse_args()
    if VARIABLE not in os.environ and SETUP_ERROR not in os.environ:
        try:
            create(*namespace).export()
        except OSError as error:
            os.environ[SETUP_ERROR] = str(error)
    if arguments.test:
        tests[arguments.test](Namespace.of_the_run(), os.environ["SSL_CERT_FILE"])
        return 0
    return run_suite(
        Path(script).resolve().parent, arguments.results, "run.py",
        lambda method: [sys.executable, script, "--test", method], judge, timeout=60)
