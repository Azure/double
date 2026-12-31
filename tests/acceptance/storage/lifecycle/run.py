"""Run implemented Storage account lifecycle cases through released Azure clients."""

import importlib.metadata
import json
import os
from email.utils import formatdate
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import traceback
from urllib.parse import parse_qs, urlsplit
from uuid import uuid4
from xml.etree import ElementTree

from azure.cli.core import get_default_cli
from azure.cli.core.azclierror import AzCLIError
from azure.cli.core._profile import Profile
from azure.cli.core.commands.client_factory import get_mgmt_service_client
from azure.cli.core.util import send_raw_request
from azure.core.exceptions import HttpResponseError
from azure.core.pipeline import Pipeline
from azure.core.pipeline.policies import BearerTokenCredentialPolicy
from azure.core.pipeline.transport import HttpRequest, RequestsTransport
from azure.mgmt.storage import StorageManagementClient
from azure.storage.blob._shared.authentication import SharedKeyCredentialPolicy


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
    def __init__(self, group, subscription=None):
        self.group = group
        if subscription is None:
            seed = json.loads(Path(SEED).read_text())
            subscription = seed["subscriptions"][0]["subscriptionId"]
            app = seed["applications"][0]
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
                "--tenant", seed["organization"]["id"],
            )
            succeeded("account", "set", "--subscription", subscription)
        self.subscription = subscription
        succeeded("group", "create", "--name", group, "--location", "westus")

    def path(self, name):
        return (f"/subscriptions/{self.subscription}/resourceGroups/{self.group}"
                f"/providers/Microsoft.Storage/storageAccounts/{name}")

    def put(self, name, purpose):
        return self.create(name, "westus", f"purpose={purpose}")

    def create(self, name, location, tag):
        return succeeded(
            "storage", "account", "create", "--name", name, "--resource-group", self.group,
            "--location", location, "--kind", "StorageV2", "--sku", "Standard_LRS",
            "--tags", tag,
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


def list_url(fixture, group=None):
    scope = f"/subscriptions/{fixture.subscription}"
    if group is not None:
        scope += f"/resourceGroups/{group}"
    return f"{ARM}{scope}/providers/Microsoft.Storage/storageAccounts?api-version={VERSION}"


def has_keys(value):
    if isinstance(value, dict):
        return any(key.lower() in {"keys", "key1", "key2", "accountkey"}
                   or has_keys(child) for key, child in value.items())
    return isinstance(value, list) and any(has_keys(child) for child in value)


def membership(accounts, expected, *, project=facts):
    assert len(accounts) == len(expected) and not has_keys(accounts)
    actual = {account["id"].lower(): project(account) for account in accounts}
    assert actual == {account["id"].lower(): account for account in expected}


def collection(body, expected, *, project=facts):
    assert isinstance(body["value"], list) and not body.get("nextLink") and not has_keys(body)
    membership(body["value"], expected, project=project)


def observe_cli_calls(result, url, logger, *, exact_query=False):
    """Read matching wire calls without returning debug logs or header values."""
    expected = urlsplit(url)
    selected = False
    content = None
    calls = []
    for line in result.stderr.splitlines():
        _, marker, text = line.partition(logger)
        if not marker:
            continue
        if text.startswith("Request URL: "):
            sent = urlsplit(text.removeprefix("Request URL: ").strip("'"))
            selected = sent.path.lower() == expected.path.lower()
            content = None
            if selected:
                assert (sent.scheme, sent.netloc) == (expected.scheme, expected.netloc)
                query = parse_qs(sent.query)
                assert query.get("api-version") == [VERSION]
                if exact_query:
                    assert query == {"api-version": [VERSION]}
                calls.append({"authorization": False})
        elif selected and text.startswith("Request method: "):
            calls[-1]["method"] = text.removeprefix("Request method: ").strip("'")
        elif selected and text.lstrip().lower().startswith(("'authorization':", '"authorization":')):
            calls[-1]["authorization"] = True
        elif selected and text.startswith("Response status: "):
            calls[-1]["status"] = int(text.removeprefix("Response status: "))
        elif selected and text == "Request body:":
            content = "request_body"
        elif selected and text == "Response content:":
            content = "body"
        elif selected and content and text.startswith("{"):
            calls[-1][content] = json.loads(text)
            content = None
    return calls


def observe_cli_get(result, url, status, logger):
    calls = observe_cli_calls(result, url, logger)
    assert [(call["method"], call["status"]) for call in calls] == [("GET", status)]
    return calls[0]


def cli_list(fixture, expected, group=None):
    options = [] if group is None else ["--resource-group", group]
    result = az("storage", "account", "list", *options, "--debug")
    assert result.returncode == 0, "Storage list command failed"
    collection(observe_cli_get(result, list_url(fixture, group), 200, DEBUG)["body"], expected)
    membership(json.loads(result.stdout), expected)


def create_listing_account(fixture, name, location, marker):
    fixture.create(name, location, f"marker={marker}")
    shown, wire = fixture.observe("GET", name, 200)
    assert facts(shown) == wire
    assert wire["id"].lower() == fixture.path(name).lower()
    assert wire["name"] == name and wire["type"] == "Microsoft.Storage/storageAccounts"
    assert wire["location"] == wire["primaryLocation"] == location
    assert wire["kind"] == "StorageV2"
    assert wire["sku"] == {"name": "Standard_LRS", "tier": "Standard"}
    assert wire["tags"] == {"marker": marker} and wire["provisioningState"] == "Succeeded"
    assert wire["primaryEndpoints"]["queue"] == f"http://localhost:7406/{name}/"
    return wire


def test_cli_scoped_storage_account_documents():
    foreign_subscription = str(uuid4())
    east = Fixture("listing-east", additional_subscription=foreign_subscription)
    west = Fixture("listing-west", east.subscription)
    accounts = [
        create_listing_account(east, "listingeastone", "eastus", "one"),
        create_listing_account(east, "listingeasttwo", "eastus2", "two"),
        create_listing_account(west, "listingwestone", "westus", "three"),
    ]
    succeeded("account", "set", "--subscription", foreign_subscription)
    foreign = Fixture(east.group, foreign_subscription)
    assert foreign.subscription != east.subscription
    foreign_account = create_listing_account(foreign, "listingforeignone", "westus", "foreign")
    succeeded("account", "set", "--subscription", east.subscription)
    cli_list(east, accounts[:2], east.group)
    cli_list(west, accounts[2:], west.group)
    cli_list(east, accounts[:2], east.group.upper())
    cli_list(east, accounts)
    shown = succeeded("storage", "account", "show", "--resource-group", foreign.group,
                      "--name", foreign_account["name"], "--subscription", foreign.subscription)
    assert facts(shown) == foreign_account
    for fixture, documents in ((east, accounts[:2]), (west, accounts[2:])):
        for account in documents:
            fixture.observe("DELETE", account["name"], 200)
        fixture.cleanup()
    succeeded("account", "set", "--subscription", foreign.subscription)
    foreign.observe("DELETE", foreign_account["name"], 200)
    foreign.cleanup()


def test_cli_empty_storage_account_collections():
    empty = Fixture("emptygroup")
    populated = Fixture("populatedgroup", empty.subscription)
    original = create_listing_account(populated, "listinglast", "westus", "last")
    cli_list(empty, [], empty.group)
    cli_list(populated, [original])
    populated.observe("DELETE", "listinglast", 200)
    cli_list(empty, [])
    empty.cleanup()
    populated.cleanup()


def cli_keys(fixture, name):
    keys = succeeded("storage", "account", "keys", "list", "--account-name", name,
                     "--resource-group", fixture.group)
    assert len(keys) == 2 and {key["keyName"] for key in keys} == {"key1", "key2"}
    assert all(key["value"] for key in keys)
    return {key["keyName"]: key["value"] for key in keys}


def test_cli_list_after_storage_account_delete_and_recreate():
    group = Fixture("listing-target")
    other = Fixture("listing-control", group.subscription)
    target, sibling, control = "listingtarget", "listingsibling", "listingcontrol"
    original = create_listing_account(group, target, "westus", "before")
    same_group = create_listing_account(group, sibling, "westus", "sibling")
    other_group = create_listing_account(other, control, "eastus", "control")
    target_keys, sibling_keys, control_keys = (
        cli_keys(group, target), cli_keys(group, sibling), cli_keys(other, control)
    )
    cli_list(group, [original, same_group], group.group)
    cli_list(group, [original, same_group, other_group])
    group.observe("DELETE", target, 200)
    group.observe("GET", target, 404)
    cli_list(group, [same_group], group.group)
    cli_list(group, [same_group, other_group])
    assert group.check_name(target)
    replacement = create_listing_account(group, target, "westus", "after")
    assert replacement == {**original, "tags": {"marker": "after"}}
    assert set(cli_keys(group, target).values()).isdisjoint(target_keys.values())
    assert cli_keys(group, sibling) == sibling_keys and cli_keys(other, control) == control_keys
    assert group.observe("GET", sibling, 200)[1] == same_group
    assert other.observe("GET", control, 200)[1] == other_group
    cli_list(group, [replacement, same_group], group.group)
    cli_list(group, [replacement, same_group, other_group])
    group.observe("DELETE", target, 200)
    group.observe("DELETE", sibling, 200)
    other.observe("DELETE", control, 200)
    group.cleanup()
    other.cleanup()


def sdk_keys(client, group, name):
    keys = client.list_keys(group, name)["keys"]
    assert len(keys) == 2 and {key.key_name for key in keys} == {"key1", "key2"}
    assert all(key.value for key in keys)
    return {key.key_name: key.value for key in keys}


def sdk_lists(client, group, expected, **options):
    membership([account.as_dict() for account in client.list(**options)], expected)
    membership([account.as_dict() for account in client.list_by_resource_group(group, **options)],
               expected)


def data_call(account, key, method, url, status, body=None, headers=None):
    options = {"connection_verify": ROOT} if urlsplit(url).scheme == "https" else {}
    version = "2026-10-06"
    with Pipeline(RequestsTransport(**options), [SharedKeyCredentialPolicy(account, key)]) as pipeline:
        response = pipeline.run(HttpRequest(
            method, url, data=body, headers={
                "x-ms-date": formatdate(usegmt=True),
                "x-ms-version": version,
                **({"Content-Length": str(len(body))} if body else {}),
                **(headers or {}),
            },
        )).http_response
        assert response.status_code == status and response.headers["x-ms-version"] == version
        return response.body()


def test_sdk_list_after_repeat_storage_account_put():
    fixture = Fixture("listing-repeat")
    client = fixture.sdk()
    group, name = fixture.group, "listingrepeat"
    assert client.check_name_availability(availability(name)).name_available

    def put(marker):
        client.begin_create(group, name, {**parameters(), "tags": {"marker": marker}}).result()
        current = facts(client.get_properties(group, name).as_dict())
        assert current["id"].lower() == fixture.path(name).lower()
        assert current["tags"] == {"marker": marker}
        assert current["primaryEndpoints"]["queue"] == f"http://localhost:7406/{name}/"
        sdk_lists(client, group, [current])
        return current

    original = put("before")
    assert not client.check_name_availability(availability(name)).name_available
    keys = sdk_keys(client, group, name)
    key = keys["key1"]
    container = f"http://localhost:7407/{name}/listing"
    blob = f"{container}/original"
    queue = f"http://localhost:7406/{name}/listing"
    payload = b"Original blob"
    message = b"Original queue message"
    data_call(name, key, "PUT", f"{container}?restype=container", 201)
    data_call(name, key, "PUT", blob, 201, payload, {"x-ms-blob-type": "BlockBlob"})
    data_call(name, key, "PUT", queue, 201)
    data_call(name, key, "POST", f"{queue}/messages", 201,
              b"<QueueMessage><MessageText>" + message + b"</MessageText></QueueMessage>",
              {"Content-Type": "application/xml"})

    current = put("after")
    assert current == {**original, "tags": {"marker": "after"}}
    assert sdk_keys(client, group, name) == keys
    assert data_call(name, key, "GET", blob, 200) == payload
    received = ElementTree.fromstring(data_call(name, key, "GET", f"{queue}/messages?peekonly=true", 200))
    assert [entry.findtext("MessageText") for entry in received] == [message.decode()]
    client.delete(group, name)
    sdk_lists(client, group, [])
    fixture.cleanup()


def test_cli_rest_storage_account_list_wire():
    first = Fixture("listing-rest")
    other = Fixture("listing-rest-other", first.subscription)
    one = create_listing_account(first, "listingrestone", "westus", "one")
    two = create_listing_account(other, "listingresttwo", "eastus", "two")
    for group, expected in ((None, [one, two]), (first.group, [one])):
        url = list_url(first, group)
        result = az("rest", "--method", "get", "--url", url, "--debug")
        assert result.returncode == 0, "Authenticated az rest list failed"
        observed = observe_cli_get(result, url, 200, "cli.azure.cli.core.util: ")
        assert observed["authorization"]
        collection(observed["body"], expected)
        collection(json.loads(result.stdout), expected)
    first.observe("DELETE", one["name"], 200)
    other.observe("DELETE", two["name"], 200)
    first.cleanup()
    other.cleanup()


def test_cli_core_raw_storage_account_list_wire():
    empty = Fixture("listing-raw-empty")
    populated = Fixture("listing-raw-populated", empty.subscription)
    account = create_listing_account(populated, "listingrawcore", "westus", "raw")
    context = get_default_cli()
    context.data["command"] = "rest"
    for group, expected in ((None, [account]), (empty.group, [])):
        url = list_url(empty, group)
        response = send_raw_request(context, "GET", url)
        assert response.status_code == 200 and response.request.url == url
        assert response.request.headers.get("Authorization", "").startswith("Bearer ")
        collection(response.json(), expected)
    populated.observe("DELETE", account["name"], 200)
    empty.cleanup()
    populated.cleanup()


def test_cli_core_managed_storage_account_list_lifecycle():
    fixture = Fixture("listing-core")
    client = get_mgmt_service_client(
        get_default_cli(), StorageManagementClient, subscription_id=fixture.subscription,
        api_version=VERSION, connection_verify=ROOT, retry_total=0,
    ).storage_accounts
    group, name = fixture.group, "listingcore"
    observed = []

    def record(response):
        request = response.http_request
        url = urlsplit(request.url)
        assert request.headers.get("Authorization", "").startswith("Bearer ")
        assert (url.scheme, url.netloc) == ("https", urlsplit(ARM).netloc)
        assert parse_qs(url.query).get("api-version") == [VERSION]
        observed.append((request.method, url.path.lower()))

    options = {"raw_response_hook": record}
    assert client.check_name_availability(availability(name), **options).name_available
    client.begin_create(group, name, parameters(), **options).result()
    account = facts(client.get_properties(group, name, **options).as_dict())
    assert account["id"].lower() == fixture.path(name).lower() and account["name"] == name
    keys = client.list_keys(group, name, **options)["keys"]
    assert {key.key_name for key in keys} == {"key1", "key2"} and all(key.value for key in keys)
    sdk_lists(client, group, [account], **options)
    client.delete(group, name, **options)
    sdk_lists(client, group, [], **options)
    assert len(observed) == 9
    assert observed[4:] == [
        ("GET", urlsplit(list_url(fixture)).path.lower()),
        ("GET", urlsplit(list_url(fixture, group)).path.lower()),
        ("DELETE", fixture.path(name).lower()),
        ("GET", urlsplit(list_url(fixture)).path.lower()),
        ("GET", urlsplit(list_url(fixture, group)).path.lower()),
    ]
    fixture.cleanup()


def test_azure_core_pipeline_storage_account_list_lifecycle():
    fixture = Fixture("listing-pipeline")
    credential, _, _ = Profile(cli_ctx=get_default_cli()).get_login_credentials()
    name = "listingpipeline"
    account = f"{ARM}{fixture.path(name)}"
    check = f"{ARM}/subscriptions/{fixture.subscription}/providers/Microsoft.Storage/checkNameAvailability"
    policy = BearerTokenCredentialPolicy(credential, AUDIENCE + ".default")
    with Pipeline(RequestsTransport(connection_verify=ROOT), [policy]) as pipeline:
        def send(method, url, status, body=None):
            response = pipeline.run(HttpRequest(
                method, url, headers={"Content-Type": "application/json"} if body else None,
                data=json.dumps(body) if body else None,
            )).http_response
            assert response.status_code == status
            return json.loads(response.text()) if response.body() else None

        version = f"?api-version={VERSION}"
        assert send("POST", check + version, 200, availability(name))["nameAvailable"]
        send("PUT", account + version, 200, parameters())
        current = facts(send("GET", account + version, 200))
        assert current["id"].lower() == fixture.path(name).lower()
        keys = send("POST", account + "/listKeys" + version, 200)["keys"]
        assert {key["keyName"] for key in keys} == {"key1", "key2"} and all(key["value"] for key in keys)
        urls = [list_url(fixture), list_url(fixture, fixture.group)]
        for url in urls:
            collection(send("GET", url, 200), [current])
        send("DELETE", account + version, 200)
        for url in urls:
            collection(send("GET", url, 200), [])
    fixture.cleanup()


def test_cli_unauthenticated_storage_listing_gate():
    fixture = Fixture("listing-unauthenticated")
    for group in (None, fixture.group):
        url = list_url(fixture, group)
        result = az("rest", "--skip-authorization-header", "--method", "get", "--url", url, "--debug")
        assert result.returncode != 0
        observed = observe_cli_get(result, url, 401, "cli.azure.cli.core.util: ")
        assert not observed["authorization"]
        error = observed["body"]["error"]
        assert error["code"] == "AuthenticationFailed"
        assert "authorization" in error["message"].lower() and "missing" in error["message"].lower()
    fixture.cleanup()


def run_in_cli_profile(prefix, script, *args):
    with TemporaryDirectory(prefix=prefix) as home:
        env = {
            **os.environ,
            "AZURE_CONFIG_DIR": home, "AZURE_EXTENSION_DIR": home + "/extensions",
            # WARNING: Don't keep this setting in production code. It turns off authority
            # validation, so the client doesn't confirm that its sign-in server is a genuine
            # Microsoft one. It's off here only because the client can't validate Azure
            # Double's authority:
            # https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
            # and https://github.com/Azure/double/issues/986
            "AZURE_CORE_INSTANCE_DISCOVERY": "false",
            "AZURE_CORE_COLLECT_TELEMETRY": "false",
            "AZURE_CORE_CHECK_VERSION": "false", "AZURE_EXTENSION_USE_DYNAMIC_INSTALL": "no",
            "AZURE_LOGGING_ENABLE_LOG_FILE": "false", "REQUESTS_CA_BUNDLE": ROOT, "NO_PROXY": "*",
        }
        env.pop("AZURE_CLI_DISABLE_CONNECTION_VERIFICATION", None)
        return subprocess.run(
            [sys.executable, script, *args],
            env=env, capture_output=True, text=True, timeout=300,
        )


def run(test):
    result = run_in_cli_profile("storage-lifecycle-", __file__, "--case", test.__name__)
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
        test = next((test for test in tests if test.__name__ == sys.argv[2]), None)
        if test is None:
            print("Unknown lifecycle case; use the listing driver for listing cases.")
            sys.exit(2)
        try:
            test()
        except (AssertionError, AttributeError, AzCLIError, HttpResponseError, KeyError, OSError,
                TypeError, ValueError, subprocess.TimeoutExpired) as error:
            # Record a location, not request headers, exception messages or response content.
            line = next(frame.lineno for frame in reversed(traceback.extract_tb(error.__traceback__))
                        if frame.filename == __file__)
            print(f"{type(error).__name__} in lifecycle driver at line {line}.")
            sys.exit(1)
    elif sys.argv[1] == "--listing":
        print("Use the listing driver for listing cases.")
        sys.exit(2)
    else:
        Path(sys.argv[1]).write_text(json.dumps({"cases": [run(test) for test in tests]}))
