"""Manage resource groups with the released Python client at the api-version it sends by default.

The test sets no api-version. It uses the azure-mgmt-resource release on the Python path, creates,
updates, reads, checks, lists and deletes groups against an instance started from an
`azure-double init` seed, and follows the delete's poll to its end. At api-version `2025-04-01`,
where Azure Double doesn't serve the delete, it checks the `501` and that the group stays. It then
checks in the Resource Manager's request log that every request carried that release's default
api-version, the next page's link and the poll included, and in the Activity Log that each `PUT` is
a write event and a refused delete a failed one.
"""

from importlib.metadata import distribution
import json
import os
from pathlib import Path
import select
import ssl
import subprocess
import tempfile
import time
from urllib.parse import parse_qs, urlencode
from urllib.request import HTTPSHandler, ProxyHandler, build_opener

from azure.core.credentials import AccessToken
from azure.core.exceptions import HttpResponseError, ResourceNotFoundError
from azure.mgmt.resource import resources

# The api-version that each release sends for resource groups when the application sets none.
DEFAULTS = {"23.1.1": "2022-09-01", "24.0.0": "2025-04-01", "26.0.0": "2025-04-01"}
# The default api-versions at which Azure Double doesn't serve a delete.
NO_DELETE = {"2025-04-01"}
AUDIENCE = "https://management.azure.com/.default"
GROUPS = ("demo-a", "demo-b")


class SeededApplication:
    """Signs in as the seed's application, with a plain token request to the local authority."""

    def __init__(self, authority, seed, context):
        application = seed["applications"][0]
        self.url = f"{authority}{seed['organization']['id']}/oauth2/v2.0/token"
        self.form = {
            "grant_type": "client_credentials",
            "client_id": application["appId"],
            "client_secret": application["passwordCredentials"][0]["secretText"],
        }
        self.opener = build_opener(ProxyHandler({}), HTTPSHandler(context=context))

    def get_token(self, *scopes, **_):
        body = urlencode({**self.form, "scope": " ".join(scopes)}).encode()
        with self.opener.open(self.url, body, timeout=10) as response:
            answer = json.load(response)
        return AccessToken(answer["access_token"], int(time.time()) + answer["expires_in"])


def manage(endpoints, credential, subscription, expected):
    client = resources.ResourceManagementClient(
        credential, subscription, base_url=endpoints["resourceManager"], credential_scopes=[AUDIENCE],
    )
    groups = client.resource_groups
    for name in GROUPS:
        created = groups.create_or_update(name, {"location": "westus"})
        assert (created.name, created.properties.provisioning_state) == (name, "Succeeded"), created
    first, second = GROUPS
    updated = groups.create_or_update(first, {"location": "westus", "tags": {"env": "test"}})
    assert updated.tags == {"env": "test"}, updated
    assert groups.get(first).tags == {"env": "test"}
    assert groups.check_existence(first) is True
    listed = [group.name for group in groups.list(top=1)]
    assert listed == list(GROUPS), listed
    deletes = expected not in NO_DELETE
    if deletes:
        assert groups.begin_delete(first, polling_interval=1).result() is None
        assert groups.check_existence(first) is False
        try:
            groups.get(first)
        except ResourceNotFoundError as error:
            assert error.error.code == "ResourceGroupNotFound", error
        else:
            raise AssertionError("The deleted group can still be read.")
        assert [group.name for group in groups.list()] == [second]
    else:
        try:
            groups.begin_delete(first, polling_interval=1)
        except HttpResponseError as error:
            assert (error.status_code, error.error.code) == (501, "NotImplemented"), error
            assert f"at api-version '{expected}'" in error.error.message, error
        else:
            raise AssertionError(f"Azure Double serves a delete at {expected}.")
        assert groups.check_existence(first) is True
        assert [group.name for group in groups.list()] == list(GROUPS)

    with build_opener(ProxyHandler({})).open(
        endpoints["portal"] + "api/management/requests?host=resourceManager", timeout=10,
    ) as response:
        log = json.load(response)
    for entry in log:
        print(f"log: {entry['method']} {entry['path']}?{entry['query']} {entry['status']} {entry['answeredBy']}")
    versions = [parse_qs(entry["query"].removeprefix("?")).get("api-version") for entry in log]
    assert versions == [[expected]] * len(log), versions
    answers = [(entry["method"], entry["status"], entry["answeredBy"].removeprefix("route:")) for entry in log]
    polls = [answer for answer in answers if answer[2] == "group-operation"]
    if deletes:
        assert len(polls) >= 2, answers
        assert polls == [("GET", 202, "group-operation")] * (len(polls) - 1) + [("GET", 200, "group-operation")], polls
        deletion = [
            ("DELETE", 202, "group-delete"),
            *polls,
            ("HEAD", 404, "group-check"),
            ("GET", 404, "group-get"),
        ]
    else:
        deletion = [("DELETE", 501, "group-delete"), ("HEAD", 204, "group-check")]
    assert answers == [
        ("PUT", 201, "group-create"),
        ("PUT", 201, "group-create"),
        ("PUT", 200, "group-create"),
        ("GET", 200, "group-get"),
        ("HEAD", 204, "group-check"),
        ("GET", 200, "group-list"),
        ("GET", 200, "group-list"),
        *deletion,
        ("GET", 200, "group-list"),
    ], answers

    # Every request above carried the expected api-version, so each write event is of a write at it.
    with build_opener(ProxyHandler({})).open(
        endpoints["portal"] + "api/management/monitor/activity-log", timeout=10,
    ) as response:
        events = json.load(response)
    writes = [
        (event["operationName"]["value"], event["resourceId"], event["httpRequest"]["method"],
         event["status"]["value"], event["properties"]["statusCode"])
        for event in events
    ]
    for write in writes:
        print(f"event: {' '.join(write)}")
    operation = "Microsoft.Resources/subscriptions/resourceGroups/write"
    delete = "Microsoft.Resources/subscriptions/resourceGroups/delete"
    scope = f"/subscriptions/{subscription}/resourceGroups/"
    assert writes == [
        (operation, scope + first, "PUT", "Succeeded", "Created"),
        (operation, scope + second, "PUT", "Succeeded", "Created"),
        (operation, scope + first, "PUT", "Succeeded", "OK"),
        *([] if deletes else [(delete, scope + first, "DELETE", "Failed", "NotImplemented")]),
    ], writes


def main():
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    package = distribution("azure-mgmt-resource")
    release = package.version
    installed = Path(package.locate_file("azure/mgmt/resource/resources/__init__.py")).resolve()
    loaded = Path(resources.__file__).resolve()
    assert loaded == installed, f"The path loads {loaded}, which release {release} didn't install."
    expected = DEFAULTS[release]
    print(f"azure-mgmt-resource {release}, default api-version {expected}")
    with tempfile.TemporaryDirectory() as home:
        env = {"PATH": os.environ["PATH"], "HOME": home, "XDG_STATE_HOME": home}
        scenario = Path(home) / "scenario"
        subprocess.run(["azure-double", "init", "--directory", str(scenario)],
                       env=env, check=True, stdout=subprocess.DEVNULL, timeout=30)
        path = scenario / "tenant.json"
        seed = json.loads(path.read_text())
        command = ["azure-double", "start", "--output", "json", "--portal-port", "0", "--seed", str(path)]
        for service in ("resource-manager", "authority", "graph", "key-vault"):
            command.extend([f"--{service}-origin", "https://localhost:0"])
        with subprocess.Popen(command, env=env, stdout=subprocess.PIPE) as server:
            try:
                if not select.select([server.stdout], [], [], 30)[0]:
                    raise TimeoutError("Azure Double did not report readiness")
                endpoints = json.loads(server.stdout.readline())["endpoints"]
                root = Path(home) / "root.pem"
                root.write_bytes(subprocess.check_output(
                    ["azure-double", "certificate", "export"], env=env, timeout=10,
                ))
                os.environ["REQUESTS_CA_BUNDLE"] = str(root)
                context = ssl.create_default_context(cafile=str(root))
                credential = SeededApplication(endpoints["authority"], seed, context)
                manage(endpoints, credential, seed["subscriptions"][0]["subscriptionId"], expected)
            finally:
                server.terminate()
    print(f"AzureDouble: azure-mgmt-resource {release} managed resource groups at api-version {expected},"
          " its default.")


if __name__ == "__main__":
    main()
