"""Exercise account metadata updates through the pinned Azure clients."""

from functools import lru_cache
import json
from pathlib import Path
import subprocess
import sys
import traceback
from urllib.error import URLError
from urllib.parse import parse_qs, urlsplit
from xml.etree import ElementTree

from azure.cli.core.azclierror import AzCLIError
from azure.core import PipelineClient
from azure.core.exceptions import AzureError

import lifecycle as life
from lifecycle import (
    ARM, AUDIENCE, ROOT, VERSION, BearerTokenCredentialPolicy, HttpRequest,
    Profile, StorageManagementClient, availability, az, cli_keys, data_call, get_default_cli,
    list_url, observe_cli_calls, parameters, sdk_keys, send_raw_request,
)
from listing import Fixture


LINKED = (
    "sdk-repeat-and-isolate-metadata",
    "cli-core-raw-empty-and-tags",
    "shared-key-blob-survives-metadata-update",
    "shared-key-queue-survives-metadata-update",
)
TEST_PATH = "tests/acceptance/storage/update/run.py"


def account_url(fixture, name):
    return f"{ARM}{fixture.path(name)}?api-version={VERSION}"


def document(body):
    assert not life.has_keys(body)
    result = life.facts(body)
    result["keySource"] = (
        body.get("properties", body).get("encryption") or {}
    ).get("keySource")
    return result


def verify_lists(send, fixture, target, *other):
    life.collection(send("GET", list_url(fixture, fixture.group)), (target,), project=document)
    life.collection(send("GET", list_url(fixture)), (target, *other), project=document)


def seed(fixture, marker="before"):
    name = "metadata" + fixture.group.replace("-", "")
    fixture.create(name, "westus", f"stage={marker}")
    return name, account_url(fixture, name)


def pair(label):
    first = Fixture(label)
    other = Fixture(label + "-other", first.subscription)
    return (first, *seed(first)), (other, *seed(other, "control"))


def checked_url(url):
    parsed = urlsplit(url)
    assert (parsed.scheme, parsed.netloc) == ("https", urlsplit(ARM).netloc)
    assert parse_qs(parsed.query) == {"api-version": [VERSION]}


def raw(method, url, body=None):
    checked_url(url)
    context = get_default_cli()
    context.data["command"] = "rest"
    response = send_raw_request(
        context, method, url, body=json.dumps(body) if body is not None else None,
    )
    assert response.status_code == 200 and response.request.url == url
    assert response.request.headers.get("Authorization", "").startswith("Bearer ")
    return response.json()


def arm_pipeline(authenticated=True):
    policies = []
    if authenticated:
        credential, _, _ = Profile(cli_ctx=get_default_cli()).get_login_credentials()
        policies = [BearerTokenCredentialPolicy(credential, AUDIENCE + ".default")]
    return PipelineClient(ARM, policies=policies, connection_verify=ROOT)


def pipeline_request(client, method, url, body=None, status=200, authenticated=True):
    checked_url(url)
    request = HttpRequest(
        method, url, headers={"Content-Type": "application/json"} if body is not None else {},
        data=json.dumps(body) if body is not None else None,
    )
    response = client.send_request(request)
    assert response.status_code == status
    assert response.request.url == url and response.request.method == method
    assert ("Authorization" in response.request.headers) == authenticated
    if status == 200:
        return json.loads(response.text())


def test_cli_native_account_fixture():
    fixture = Fixture("native")
    other = Fixture("native-other", fixture.subscription)
    expected = []
    for group, marker in ((fixture, "old"), (other, "control")):
        name = "metadata" + group.group.replace("-", "")
        assert group.check_name(name)
        group.create(name, "westus", f"target={marker}")
        body, _ = group.observe("GET", name, 200)
        current = document(body)
        assert current["id"].lower() == group.path(name).lower()
        assert current["name"] == name and current["type"] == "Microsoft.Storage/storageAccounts"
        assert current["location"] == "westus" and current["kind"] == "StorageV2"
        assert current["sku"] == {"name": "Standard_LRS", "tier": "Standard"}
        assert current["tags"] == {"target": marker}
        assert len(set(cli_keys(group, name).values())) == 2
        expected.append(life.facts(body))
        life.cli_list(group, expected[-1:], group.group)
    life.cli_list(fixture, expected)


def test_cli_replace_and_clear_tags():
    fixture = Fixture("clitags")
    name = "metadataclitags"
    options = ("--name", name, "--resource-group", fixture.group)
    life.succeeded("storage", "account", "create", *options, "--location", "westus",
                   "--kind", "StorageV2", "--sku", "Standard_LRS", "--tags", "env=old", "keep=old")
    baseline = document(life.succeeded("storage", "account", "show", *options))
    assert baseline["tags"] == {"env": "old", "keep": "old"}
    assert baseline["keySource"] == "Microsoft.Storage"
    for tags, arguments in (({"env": "new", "purpose": "metadata"}, ["env=new", "purpose=metadata"]),
                            ({}, [""])):
        result = az("storage", "account", "update", *options, "--tags", *arguments, "--debug")
        assert result.returncode == 0
        calls = observe_cli_calls(result, account_url(fixture, name), life.DEBUG, exact_query=True)
        assert [(call["method"], call["status"]) for call in calls] == [("GET", 200), ("PATCH", 200)]
        sent = calls[-1]["request_body"]
        assert sent["tags"] == tags and sent["sku"]["name"] == baseline["sku"]["name"]
        assert sent["properties"]["encryption"]["keySource"] == baseline["keySource"]
        for body in (calls[-1]["body"], life.succeeded("storage", "account", "show", *options)):
            current = document(body)
            assert (current.pop("tags") or {}) == tags
            assert current == {key: value for key, value in baseline.items() if key != "tags"}


def test_sdk_switch_standard_sku():
    fixture = Fixture("skus")
    name, _ = seed(fixture, "start")
    client = fixture.sdk()
    expected = document(client.get_properties(fixture.group, name).as_dict())
    keys = sdk_keys(client, fixture.group, name)
    read_blob = blob_checkpoint(name, keys["key1"], "sku")
    read_queue = queue_checkpoint(name, keys["key1"], "sku")
    read_blob()
    read_queue()
    for sku, tag in (("Standard_GRS", None), ("Standard_LRS", None),
                     ("Standard_GRS", "geo"), ("Standard_LRS", "local")):
        body = {"sku": {"name": sku}}
        expected["sku"] = {"name": sku, "tier": "Standard"}
        if tag is not None:
            body["tags"] = expected["tags"] = {"stage": tag}
        assert document(client.update(fixture.group, name, body).as_dict()) == expected
        assert document(client.get_properties(fixture.group, name).as_dict()) == expected
        assert sdk_keys(client, fixture.group, name) == keys
        read_blob()
        read_queue()


def test_az_rest_tags_and_lists():
    (first, _, target), (_, _, control) = pair("rest")

    def send(method, url, body=None):
        options = ["--body", json.dumps(body)] if body is not None else []
        result = az("rest", "--method", method.lower(), "--url", url, *options, "--debug")
        assert result.returncode == 0
        calls = observe_cli_calls(result, url, "cli.azure.cli.core.util: ", exact_query=True)
        assert [(call["method"].upper(), call["status"]) for call in calls] == [(method, 200)]
        return json.loads(result.stdout)

    baseline, unchanged = document(send("GET", target)), document(send("GET", control))
    verify_lists(send, first, baseline, unchanged)
    tags = {"stage": "raw"}
    expected = {**baseline, "tags": tags}
    assert document(send("PATCH", target, {"tags": tags})) == expected
    assert document(send("GET", target)) == expected
    verify_lists(send, first, expected, unchanged)


def test_cli_core_native_management():
    fixture = Fixture("corenative")
    name = "metadatacorenative"
    client = life.get_mgmt_service_client(
        get_default_cli(), StorageManagementClient, subscription_id=fixture.subscription,
        api_version=VERSION, connection_verify=ROOT, retry_total=0,
    ).storage_accounts
    observed = []

    def record(response):
        checked_url(response.http_request.url)
        assert response.http_request.headers.get("Authorization", "").startswith("Bearer ")
        observed.append((response.http_request.method, response.http_response.status_code))

    options = {"raw_response_hook": record}
    group = fixture.group
    assert client.check_name_availability(availability(name), **options).name_available
    client.begin_create(group, name, {**parameters(), "tags": {"stage": "seed"}}, **options).result()
    current = document(client.get_properties(group, name, **options).as_dict())
    assert current["id"].lower() == fixture.path(name).lower()
    assert current["tags"] == {"stage": "seed"}
    assert current["sku"] == {"name": "Standard_LRS", "tier": "Standard"}
    assert current["kind"] == "StorageV2" and current["location"] == "westus"
    keys = client.list_keys(group, name, expand=None, **options)["keys"]
    assert {key.key_name for key in keys} == {"key1", "key2"} and all(key.value for key in keys)
    tags = {"stage": "core-native"}
    expected = {**current, "tags": tags}
    update_start = len(observed)
    assert document(client.update(group, name, {"tags": tags}, **options).as_dict()) == expected
    assert document(client.get_properties(group, name, **options).as_dict()) == expected
    for members in (client.list_by_resource_group(group, **options), client.list(**options)):
        assert [document(member.as_dict()) for member in members] == [expected]
    assert observed[update_start:] == [("PATCH", 200), ("GET", 200), ("GET", 200), ("GET", 200)]


def test_pipeline_patch_and_read():
    (first, _, target), (_, _, control) = pair("pipeline")
    with arm_pipeline() as client:
        def send(method, url, body=None):
            return pipeline_request(client, method, url, body)

        baseline, unchanged = document(send("GET", target)), document(send("GET", control))
        verify_lists(send, first, baseline, unchanged)
        tags = {"stage": "pipeline"}
        expected = {**baseline, "tags": tags}
        assert document(send("PATCH", target, {"tags": tags})) == expected
        assert document(send("GET", target)) == expected
        verify_lists(send, first, expected, unchanged)


def test_pipeline_absent_account():
    fixture = Fixture("absent")
    _, present = seed(fixture)
    absent = account_url(fixture, "metadataabsentother")
    with arm_pipeline() as client:
        current = document(pipeline_request(client, "GET", present))
        pipeline_request(client, "PATCH", absent, {"tags": {"stage": "absent"}}, status=404)
        pipeline_request(client, "GET", absent, status=404)
        life.collection(
            pipeline_request(client, "GET", list_url(fixture, fixture.group)),
            (current,), project=document,
        )


def test_pipeline_no_authorization_header():
    fixture = Fixture("nogate")
    _, url = seed(fixture)
    with arm_pipeline() as authenticated, arm_pipeline(False) as anonymous:
        current = document(pipeline_request(authenticated, "GET", url))
        pipeline_request(anonymous, "PATCH", url, {"tags": {"stage": "must-not-apply"}},
                         status=401, authenticated=False)
        assert document(pipeline_request(authenticated, "GET", url)) == current


def test_pipeline_valid_tag_limits():
    fixture = Fixture("boundaries")
    _, url = seed(fixture)
    tags = {f"tag{number:02}": "x" for number in range(1, 15)}
    tags["k" * 128] = "v" * 256
    with arm_pipeline() as client:
        expected = {**document(pipeline_request(client, "GET", url)), "tags": tags}
        assert document(pipeline_request(client, "PATCH", url, {"tags": tags})) == expected
        assert document(pipeline_request(client, "GET", url)) == expected


def blob_checkpoint(name, key, label):
    container = f"https://localhost:7407/{name}/fixture"
    blob = container + "/payload.bin"
    payload = f"{label}-blob".encode()
    data_call(name, key, "PUT", container + "?restype=container", 201)
    data_call(name, key, "PUT", blob, 201, payload, {"x-ms-blob-type": "BlockBlob"})

    def read():
        assert data_call(name, key, "GET", blob, 200) == payload

    return read


def queue_checkpoint(name, key, label):
    queue = f"https://localhost:7406/{name}/fixture"
    message = f"{label}-message"
    body = f"<QueueMessage><MessageText>{message}</MessageText></QueueMessage>".encode()
    data_call(name, key, "PUT", queue, 201)
    data_call(name, key, "POST", queue + "/messages", 201, body, {"Content-Type": "application/xml"})

    def read():
        xml = ElementTree.fromstring(data_call(
            name, key, "GET", queue + "/messages?peekonly=true&numofmessages=1", 200,
        ))
        assert xml.tag == "QueueMessagesList" and len(xml) == 1
        assert xml[0].findtext("MessageText") == message

    return read


@lru_cache(maxsize=1)
def linked_checkpoints():
    first = Fixture("linked")
    other = Fixture("linked-other", first.subscription)
    client = first.sdk()
    target, control = "metadatalinked", "metadatalinkedcontrol"
    saved = []
    for fixture, name, label, tag in ((first, target, "target", "before"),
                                      (other, control, "control", "control")):
        assert client.check_name_availability(availability(name)).name_available
        client.begin_create(fixture.group, name, {**parameters(), "tags": {"stage": tag}}).result()
        keys = sdk_keys(client, fixture.group, name)
        saved.append((fixture, name, keys, blob_checkpoint(name, keys["key1"], label),
                      queue_checkpoint(name, keys["key1"], label)))

    def checkpoints():
        for fixture, name, keys, blob, queue in saved:
            assert sdk_keys(client, fixture.group, name) == keys
            blob()
            queue()

    target_url, control_url = account_url(first, target), account_url(other, control)
    baseline, unchanged = document(raw("GET", target_url)), document(raw("GET", control_url))
    verify_lists(raw, first, baseline, unchanged)
    checkpoints()
    tags = {"stage": "repeat"}
    expected = {**baseline, "tags": tags}
    for _ in range(2):
        assert document(client.update(first.group, target, {"tags": tags}).as_dict()) == expected
        assert document(client.get_properties(first.group, target).as_dict()) == expected
        assert document(client.get_properties(other.group, control).as_dict()) == unchanged
        verify_lists(raw, first, expected, unchanged)
        checkpoints()
    assert document(raw("PATCH", target_url, {})) == expected
    assert document(raw("GET", target_url)) == expected
    assert document(raw("GET", control_url)) == unchanged
    verify_lists(raw, first, expected, unchanged)
    checkpoints()
    tags = {"stage": "cli-core"}
    final = {**expected, "tags": tags}
    assert document(raw("PATCH", target_url, {"tags": tags})) == final
    assert document(raw("GET", target_url)) == final
    verify_lists(raw, first, final, unchanged)
    return first, target_url, final, unchanged, tuple(saved)


def test_sdk_repeat_and_isolate_metadata():
    linked_checkpoints()


def test_cli_core_raw_empty_and_tags():
    fixture, target, final, unchanged, _ = linked_checkpoints()
    assert document(raw("GET", target)) == final
    verify_lists(raw, fixture, final, unchanged)


def test_shared_key_blob_survives_metadata_update():
    *_, saved = linked_checkpoints()
    for _, _, _, read, _ in saved:
        read()


def test_shared_key_queue_survives_metadata_update():
    *_, saved = linked_checkpoints()
    for _, _, _, _, read in saved:
        read()


def run_cases(case_ids):
    results = []
    for case_id in case_ids:
        name = "test_" + case_id.replace("-", "_")
        try:
            globals()[name]()
            outcome, detail = "passed", "The released client matched the locked result."
        except URLError as error:
            outcome, detail = "failed", f"The product did not answer ({type(error.reason).__name__})."
        except (AssertionError, AttributeError, AzCLIError, AzureError, KeyError, OSError,
                TypeError, ValueError, subprocess.TimeoutExpired) as error:
            frame = traceback.extract_tb(error.__traceback__)[-1]
            outcome, detail = "failed", f"{type(error).__name__} in {Path(frame.filename).name}:{frame.lineno}."
        results.append({"id": case_id, "outcome": outcome, "detail": detail,
                        "tests": [f"{TEST_PATH}::{name}"]})
    return results


def run_isolated(case_ids):
    result = life.run_in_cli_profile("storage-update-", __file__, "--cases", *case_ids)
    if result.returncode != 0:
        raise RuntimeError("The storage update case runner did not return results.")
    return json.loads(result.stdout)


def main():
    argument, *rest = sys.argv[1:]
    if argument == "--versions":
        for name in rest:
            print(life.importlib.metadata.version(name))
    elif argument == "--cases":
        print(json.dumps(run_cases(rest)))
    else:
        pack = json.loads(Path(__file__).with_name("pack.json").read_text())
        case_ids = [scenario["case"]["id"] for scenario in pack["scenarios"]
                    if isinstance(scenario["case"]["expected_result"], str)]
        cases = [result for case_id in case_ids if case_id not in LINKED
                 for result in run_isolated([case_id])]
        linked = [case for case in LINKED if case in case_ids]
        if linked:
            cases.extend(run_isolated(linked))
        Path(argument).write_text(json.dumps({"cases": cases}))


if __name__ == "__main__":
    main()
