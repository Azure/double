"""Run implemented Storage account lifecycle cases through released Azure clients."""

import importlib.metadata
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import traceback
from urllib.parse import parse_qs, urlsplit

from azure.cli.core import get_default_cli
from azure.cli.core.azclierror import AzCLIError
from azure.cli.core._profile import Profile
from azure.cli.core.commands.client_factory import get_mgmt_service_client
from azure.core.exceptions import HttpResponseError
from azure.mgmt.storage import StorageManagementClient


ARM = "https://localhost:7401"
AUDIENCE = "https://management.azure.com/"
VERSION = "2026-09-01"
ROOT = "/trust/product-root.pem"
SEED = "/acceptance/tenant.json"
DEBUG = "cli.azure.cli.core.sdk.policies: "


def az(*args):
    return subprocess.run(
        ["az", *args, "--output", "json"], capture_output=True, text=True, timeout=90,
    )


def succeeded(*args):
    result = az(*args)
    assert result.returncode == 0, f"Azure CLI command {' '.join(args[:3])} failed"
    return json.loads(result.stdout) if result.stdout.strip() else None


class Fixture:
    def __init__(self, group):
        self.group = group
        self.seed = json.loads(Path(SEED).read_text())
        self.subscription = self.seed["subscriptions"][0]["subscriptionId"]
        app = self.seed["applications"][0]
        succeeded(
            "cloud", "register", "--name", "AzureDouble",
            "--endpoint-resource-manager", ARM,
            "--endpoint-active-directory", "https://localhost:7402",
            "--endpoint-active-directory-resource-id", AUDIENCE,
            "--endpoint-microsoft-graph-resource-id", "https://localhost:7403/",
            "--endpoint-management", AUDIENCE,
            "--skip-endpoint-discovery",
        )
        succeeded("cloud", "set", "--name", "AzureDouble")
        succeeded(
            "login", "--service-principal", "--username", app["appId"],
            "--password", app["passwordCredentials"][0]["secretText"],
            "--tenant", self.seed["organization"]["id"],
        )
        succeeded("group", "create", "--name", group, "--location", "westus")

    def path(self, name):
        return (f"/subscriptions/{self.subscription}/resourceGroups/{self.group}"
                f"/providers/Microsoft.Storage/storageAccounts/{name}")

    def put(self, name, purpose):
        return succeeded(
            "storage", "account", "create", "--name", name, "--resource-group", self.group,
            "--location", "westus", "--kind", "StorageV2", "--sku", "Standard_LRS",
            "--tags", f"purpose={purpose}",
        )

    def check_name(self, name):
        return succeeded("storage", "account", "check-name", "--name", name)["nameAvailable"]

    def sdk(self):
        credential, _, _ = Profile(cli_ctx=get_default_cli()).get_login_credentials()
        return StorageManagementClient(
            credential, self.subscription, base_url=ARM, credential_scopes=[AUDIENCE + ".default"],
            api_version=VERSION, connection_verify=ROOT, retry_total=0,
        ).storage_accounts

    def observe(self, method, name, status):
        arguments = ["--name", name, "--resource-group", self.group, "--debug"]
        if method == "DELETE":
            result = az("storage", "account", "delete", *arguments, "--yes")
        else:
            result = az("storage", "account", "show", *arguments)
        calls = []
        read_content = False
        for line in result.stderr.splitlines():
            _, marker, text = line.partition(DEBUG)
            if not marker:
                continue
            if text.startswith("Request URL: "):
                url = urlsplit(text.removeprefix("Request URL: ").strip("'"))
                calls.append({"url": url})
            elif calls and text.startswith("Request method: "):
                calls[-1]["method"] = text.removeprefix("Request method: ").strip("'")
            elif calls and text.startswith("Response status: "):
                calls[-1]["status"] = int(text.removeprefix("Response status: "))
            elif calls and text == "Response content:":
                read_content = True
                continue
            elif read_content and method == "GET" and calls:
                if text.startswith("{"):
                    body = json.loads(text)
                    calls[-1]["facts"] = facts(body)
                    calls[-1]["key_field"] = "keys" in body or "keys" in body.get("properties", {})
                    calls[-1]["code"] = body.get("error", {}).get("code")
            read_content = False
        account_calls = [call for call in calls if call["url"].path.lower() == self.path(name).lower()]
        assert [(call["method"], call["status"]) for call in account_calls] == [(method, status)], (
            f"Expected one Storage {method} to answer {status}"
        )
        if method == "DELETE":
            assert not any(
                call["method"] == "GET" and "/providers/microsoft.storage/" in call["url"].path.lower()
                for call in calls
            ), "Storage DELETE must not poll"
        observed = account_calls[0]
        assert observed["url"].scheme == "https" and observed["url"].netloc == "localhost:7401"
        assert parse_qs(observed["url"].query).get("api-version") == [VERSION]
        assert result.returncode == (3 if status == 404 else 0), f"Unexpected {method} exit code"
        if status == 404:
            assert observed.get("code") == "ResourceNotFound"
        if status == 200 and method == "GET":
            assert observed.get("key_field") is False, "GET exposed keys or did not return JSON"
            return json.loads(result.stdout), observed["facts"]

    def cleanup(self):
        succeeded("group", "delete", "--name", self.group, "--yes")
        assert succeeded("group", "exists", "--name", self.group) is False


def facts(body):
    properties = body.get("properties", body)
    sku = body.get("sku") or {}
    endpoints = properties.get("primaryEndpoints") or {}
    return {
        **{key: body.get(key) for key in ("id", "name", "type", "location", "kind", "tags")},
        **{key: properties.get(key) for key in ("provisioningState", "primaryLocation")},
        "sku": {key: sku.get(key) for key in ("name", "tier")},
        "primaryEndpoints": {key: value for key, value in endpoints.items() if value is not None},
    }


def check_document(fixture, name, purpose, document):
    assert document["id"].lower() == fixture.path(name).lower()
    assert document["name"] == name and document["type"] == "Microsoft.Storage/storageAccounts"
    assert document["location"] == document["primaryLocation"] == "westus"
    assert document["kind"] == "StorageV2"
    assert document["sku"]["name"] == "Standard_LRS" and document["sku"]["tier"] == "Standard"
    assert document["tags"] == {"purpose": purpose}
    assert document["provisioningState"] == "Succeeded"
    assert document["primaryEndpoints"]["queue"] == f"http://localhost:7406/{name}/"


def test_cli_storage_account_lifecycle():
    fixture = Fixture("cli-lifecycle")
    name = "clilifecycle"
    assert fixture.check_name(name) is True
    created = fixture.put(name, "lifecycle")
    shown, wire = fixture.observe("GET", name, 200)
    check_document(fixture, name, "lifecycle", wire)
    assert facts(created) == facts(shown) == wire
    names = succeeded(
        "storage", "account", "keys", "list", "--account-name", name,
        "--resource-group", fixture.group, "--query", "[].keyName",
    )
    assert set(names) == {"key1", "key2"}
    fixture.observe("DELETE", name, 200)
    fixture.observe("GET", name, 404)
    assert succeeded("group", "exists", "--name", fixture.group) is True
    fixture.cleanup()


def test_show_after_repeat_put():
    fixture = Fixture("repeat-put")
    client = fixture.sdk()
    name = "repeatedput"
    assert client.check_name_availability(availability(name)).name_available is True
    observed = []

    def record(response):
        request = response.http_request
        url = urlsplit(request.url)
        assert request.method == "GET" and url.path.lower() == fixture.path(name).lower()
        assert url.scheme == "https" and url.netloc == "localhost:7401"
        assert parse_qs(url.query).get("api-version") == [VERSION]
        assert response.http_response.status_code == 200
        body = response.http_response.json()
        assert "keys" not in body and "keys" not in body["properties"]
        observed.append(facts(body))

    for purpose in ("before", "after"):
        created = client.begin_create(
            fixture.group, name, {**parameters(), "tags": {"purpose": purpose}},
        ).result()
        shown = client.get_properties(fixture.group, name, raw_response_hook=record)
        assert len(observed) == (1 if purpose == "before" else 2)
        check_document(fixture, name, purpose, observed[-1])
        assert facts(created.as_dict()) == facts(shown.as_dict()) == observed[-1]
    for expansion in ("geoReplicationStats", "blobRestoreStatus"):
        try:
            client.get_properties(fixture.group, name, expand=expansion)
        except HttpResponseError as error:
            assert error.status_code == 501 and error.error.code == "NotImplemented"
            assert "$expand" in error.error.message
        else:
            raise AssertionError("Storage SDK GET accepted unsupported expansion")
    assert client.check_name_availability(availability(name)).name_available is False
    keys = client.list_keys(fixture.group, name)["keys"]
    assert {key.key_name for key in keys} == {"key1", "key2"}


def test_delete_present_then_absent():
    fixture = Fixture("repeat-delete")
    name = "repeateddelete"
    fixture.put(name, "preserve")
    assert az("group", "delete", "--name", fixture.group, "--yes").returncode != 0
    assert succeeded("group", "exists", "--name", fixture.group) is True
    _, wire = fixture.observe("GET", name, 200)
    check_document(fixture, name, "preserve", wire)
    fixture.observe("DELETE", name, 200)
    fixture.observe("DELETE", name, 204)
    fixture.observe("GET", name, 404)
    fixture.cleanup()


def check_missing(operation):
    try:
        operation()
    except HttpResponseError as error:
        assert error.status_code == 404 and error.error.code == "ResourceNotFound"
    else:
        raise AssertionError("Storage SDK GET accepted a missing account")


def parameters():
    return {"kind": "StorageV2", "sku": {"name": "Standard_LRS"}, "location": "westus"}


def availability(name):
    return {"name": name, "type": "Microsoft.Storage/storageAccounts"}


def test_management_sdk_recreate_and_scope_keys():
    fixture = Fixture("sdk-recreate")
    client = fixture.sdk()
    target, control = "sdktarget", "sdkcontrol"

    def create(name):
        client.begin_create(fixture.group, name, parameters()).result()
        assert not client.check_name_availability(availability(name)).name_available

    def read(name):
        account = client.get_properties(fixture.group, name)
        assert account.id.lower() == fixture.path(name).lower()
        keys = client.list_keys(fixture.group, name)["keys"]
        values = {key.value for key in keys}
        assert len(values) == 2
        return facts(account.as_dict()), values

    create(target)
    create(control)
    original, keys = read(target)
    untouched, untouched_keys = read(control)
    client.delete(fixture.group, target)
    check_missing(lambda: client.get_properties(fixture.group, target))
    assert client.check_name_availability(availability(target)).name_available
    create(target)
    replacement, replacement_keys = read(target)
    assert replacement == original and keys.isdisjoint(replacement_keys)
    current, current_keys = read(control)
    assert untouched == current and untouched_keys == current_keys


def test_cli_core_management_bearer():
    fixture = Fixture("core-management")
    context = get_default_cli()
    client = get_mgmt_service_client(
        context, StorageManagementClient, subscription_id=fixture.subscription,
        api_version=VERSION, connection_verify=ROOT, retry_total=0,
    ).storage_accounts
    name = "coremanaged"
    observed = []

    def record(response):
        request = response.http_request
        assert request.headers.get("Authorization", "").startswith("Bearer ")
        url = urlsplit(request.url)
        assert url.scheme == "https" and url.netloc == "localhost:7401"
        assert parse_qs(url.query).get("api-version") == [VERSION]
        observed.append((request.method, url.path.lower()))

    hook = {"raw_response_hook": record}
    assert client.check_name_availability(availability(name), **hook).name_available
    client.begin_create(fixture.group, name, parameters(), **hook).result()
    account = client.get_properties(fixture.group, name, **hook)
    assert account.id.lower() == fixture.path(name).lower()
    keys = client.list_keys(fixture.group, name, **hook)["keys"]
    assert {key.key_name for key in keys} == {"key1", "key2"}
    client.delete(fixture.group, name, **hook)
    check_missing(lambda: client.get_properties(fixture.group, name, **hook))
    path = fixture.path(name).lower()
    check = f"/subscriptions/{fixture.subscription}/providers/microsoft.storage/checknameavailability"
    assert observed == [("POST", check), ("PUT", path), ("GET", path), ("POST", path + "/listkeys"),
                        ("DELETE", path), ("GET", path)]


def test_hermetic_storage_lifecycle():
    assert {entry.name for entry in Path("/sys/class/net").iterdir()} == {"lo"}
    assert os.environ["REQUESTS_CA_BUNDLE"] == ROOT
    fixture = Fixture("hermetic-storage")
    name = "hermeticstorage"
    fixture.put(name, "offline")
    _, wire = fixture.observe("GET", name, 200)
    check_document(fixture, name, "offline", wire)
    print(json.dumps({"apiVersion": VERSION, "status": 200, "networkInterfaces": ["lo"], "account": wire}))


def run(test):
    with TemporaryDirectory(prefix="storage-lifecycle-") as home:
        env = {**os.environ, **{
            "AZURE_CONFIG_DIR": home, "AZURE_EXTENSION_DIR": home + "/extensions",
            "AZURE_CORE_INSTANCE_DISCOVERY": "false", "AZURE_CORE_COLLECT_TELEMETRY": "false",
            "AZURE_CORE_CHECK_VERSION": "false", "AZURE_EXTENSION_USE_DYNAMIC_INSTALL": "no",
            "REQUESTS_CA_BUNDLE": ROOT, "NO_PROXY": "*",
        }}
        env.pop("AZURE_CLI_DISABLE_CONNECTION_VERIFICATION", None)
        result = subprocess.run(
            [sys.executable, __file__, "--case", test.__name__],
            env=env, capture_output=True, text=True, timeout=300,
        )
        passed = result.returncode == 0
        return {
            "id": test.__name__.removeprefix("test_").replace("_", "-"),
            "outcome": "passed" if passed else "failed",
            "detail": result.stdout.strip() or (
                "The released client matched the locked result." if passed
                else "The released client did not complete."
            ),
            "tests": [f"tests/acceptance/storage/lifecycle/run.py::{test.__name__}"],
        }


if __name__ == "__main__":
    if sys.argv[1] == "--versions":
        for name in sys.argv[2:]:
            print(importlib.metadata.version(name))
        sys.exit(0)
    tests = (test_cli_storage_account_lifecycle, test_show_after_repeat_put,
             test_delete_present_then_absent, test_management_sdk_recreate_and_scope_keys,
             test_cli_core_management_bearer, test_hermetic_storage_lifecycle)
    if sys.argv[1] == "--case":
        try:
            next(test for test in tests if test.__name__ == sys.argv[2])()
        except (AssertionError, AttributeError, AzCLIError, HttpResponseError, KeyError, OSError,
                TypeError, ValueError, subprocess.TimeoutExpired) as error:
            # Record a location, not request headers, exception messages or response content.
            line = next(frame.lineno for frame in reversed(traceback.extract_tb(error.__traceback__))
                        if frame.filename == __file__)
            print(f"{type(error).__name__} in lifecycle driver at line {line}.")
            sys.exit(1)
    else:
        Path(sys.argv[1]).write_text(json.dumps({"cases": [run(test) for test in tests]}))
