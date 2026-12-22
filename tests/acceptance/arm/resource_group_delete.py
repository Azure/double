"""Delete a resource group with the released Azure CLI and follow its poll, on Azure Linux.

Azure CLI 2.94.1 sends the delete, then polls the operation link that the delete returns until
the poll answers 200. The test runs the CLI through `azure-double client run azure-cli` against
an instance started from an `azure-double init` seed, and checks each request and answer that
the CLI's debug output shows, the CLI's exit codes and output, and the Resource Manager's
request log. It then deletes a second group with `--no-wait`, which sends the delete and
doesn't poll. A delete or a poll that answers anything else, or a poll that never finishes,
fails the test.
"""

import json
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
from urllib.request import ProxyHandler, build_opener

GROUP = "demo"
OTHER = "demo-no-wait"
VERSION = "api-version=2024-11-01"
POLICY = "cli.azure.cli.core.sdk.policies: "


def exchanges(debug):
    """The requests and answers that the CLI's debug output shows, in order."""
    found = []
    headers = None
    for line in debug.splitlines():
        _, marker, text = line.partition(POLICY)
        if not marker:
            continue
        if text.startswith("Request URL: "):
            found.append({"url": text.removeprefix("Request URL: ").strip("'"), "headers": {}})
            headers = None
        elif text.startswith("Request method: "):
            found[-1]["method"] = text.removeprefix("Request method: ").strip("'")
        elif text.startswith("Response status: "):
            found[-1]["status"] = int(text.removeprefix("Response status: "))
        elif text == "Response headers:":
            headers = found[-1]["headers"]
        elif text.startswith("    ") and headers is not None:
            name, _, value = text.strip().partition(": ")
            headers[name.strip("'").lower()] = value.strip("'")
        else:
            headers = None
    return found


def delete(env, scenario, endpoints, root, subscription):
    arm = endpoints["resourceManager"]

    def az(*args):
        result = subprocess.run(
            ["azure-double", "client", "run", "azure-cli", "--accept-local-authority",
             "--directory", str(scenario), "--portal", endpoints["portal"],
             "--certificate", str(root), "--", *args],
            env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=300,
        )
        print(f"$ az {' '.join(args)}: exit {result.returncode}")
        if result.stdout.strip():
            print("  out:", " ".join(result.stdout.split())[:300])
        errors = [line for line in result.stderr.splitlines() if line.startswith("ERROR: ")]
        for line in errors[-2:]:
            print(" ", line[:300])
        return result

    created = az("group", "create", "--name", GROUP, "--location", "westus", "--output", "json")
    shown = az("group", "show", "--name", GROUP, "--output", "json")
    exists = az("group", "exists", "--name", GROUP, "--output", "json")
    deleted = az("group", "delete", "--name", GROUP, "--yes", "--debug")
    calls = [call for call in exchanges(deleted.stderr) if call["url"].startswith(arm + "subscriptions/")]
    for call in calls:
        print(f"  {call['method']} {call['url'].removeprefix(arm)} -> {call.get('status')}"
              f" location={call['headers'].get('location', '-').removeprefix(arm)}"
              f" retry-after={call['headers'].get('retry-after', '-')}")
    gone = az("group", "exists", "--name", GROUP, "--output", "json")
    missing = az("group", "show", "--name", GROUP, "--output", "json")
    other = az("group", "create", "--name", OTHER, "--location", "westus", "--output", "json")
    started = az("group", "delete", "--name", OTHER, "--yes", "--no-wait", "--debug")
    sent = [call for call in exchanges(started.stderr) if call["url"].startswith(arm + "subscriptions/")]
    for call in sent:
        print(f"  {call['method']} {call['url'].removeprefix(arm)} -> {call.get('status')}"
              f" location={call['headers'].get('location', '-').removeprefix(arm)}")
    with build_opener(ProxyHandler({})).open(
        endpoints["portal"] + "api/management/requests?host=resourceManager", timeout=10,
    ) as response:
        entries = json.load(response)
    log = [entry for entry in entries if entry["answeredBy"].startswith("route:group-")]
    for entry in log:
        print(f"log: {entry['time']} {entry['method']} {entry['path']}?{entry['query']}"
              f" {entry['status']} {entry['answeredBy']}")

    assert created.returncode == 0, created.stderr[-2000:]
    assert json.loads(created.stdout)["properties"]["provisioningState"] == "Succeeded"
    assert shown.returncode == 0 and json.loads(shown.stdout)["name"] == GROUP
    assert exists.returncode == 0 and json.loads(exists.stdout) is True
    group = f"{arm}subscriptions/{subscription}/resourcegroups/{GROUP}?{VERSION}"
    assert calls, deleted.stderr[-2000:]
    first = calls[0]
    assert (first["method"], first["url"], first["status"]) == ("DELETE", group, 202), first
    operation = first["headers"].get("location", "")
    pattern = re.escape(f"{arm}subscriptions/{subscription}/operationresults/") + r"[0-9a-f-]{36}\?"
    assert re.fullmatch(pattern + re.escape(VERSION), operation), operation
    assert "retry-after" not in first["headers"] and "azure-asyncoperation" not in first["headers"]
    polls = calls[1:]
    assert len(polls) >= 2, calls
    assert all((poll["method"], poll["url"]) == ("GET", operation) for poll in polls), polls
    assert [poll["status"] for poll in polls] == [202] * (len(polls) - 1) + [200], polls
    assert all(poll["headers"].get("location") == operation for poll in polls[:-1]), polls
    assert polls[-1]["headers"].get("content-length") == "0", polls[-1]
    assert deleted.returncode == 0, deleted.stderr[-2000:]
    assert gone.returncode == 0 and json.loads(gone.stdout) is False
    assert missing.returncode != 0 and "ResourceGroupNotFound" in missing.stderr, missing.stderr[-2000:]
    assert other.returncode == 0, other.stderr[-2000:]
    assert started.returncode == 0, started.stderr[-2000:]
    target = f"{arm}subscriptions/{subscription}/resourcegroups/{OTHER}?{VERSION}"
    assert [(call["method"], call["url"], call.get("status")) for call in sent] == [("DELETE", target, 202)], sent
    assert re.fullmatch(pattern + re.escape(VERSION), sent[0]["headers"].get("location", "")), sent
    path = f"/subscriptions/{subscription}/resourcegroups/{GROUP}"
    poll = "/" + operation.removeprefix(arm).partition("?")[0]
    unpolled = f"/subscriptions/{subscription}/resourcegroups/{OTHER}"
    assert [(e["method"], e["path"].lower(), e["status"], e["answeredBy"]) for e in log] == [
        ("PUT", path, 201, "route:group-create"),
        ("GET", path, 200, "route:group-get"),
        ("HEAD", path, 204, "route:group-check"),
        ("DELETE", path, 202, "route:group-delete"),
        *[("GET", poll, 202, "route:group-operation")] * (len(polls) - 1),
        ("GET", poll, 200, "route:group-operation"),
        ("HEAD", path, 404, "route:group-check"),
        ("GET", path, 404, "route:group-get"),
        ("PUT", unpolled, 201, "route:group-create"),
        ("DELETE", unpolled, 202, "route:group-delete"),
    ], log
    print(f"AzureDouble: az group delete got 202, {len(polls) - 1} poll(s) 202, then 200;"
          " the group then checks and reads as 404. az group delete --no-wait got 202 without polling.")


def main():
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    with tempfile.TemporaryDirectory() as home:
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_STATE_HOME": home,
            "AZURE_CONFIG_DIR": str(Path(home) / "cli"),
            "AZURE_CORE_COLLECT_TELEMETRY": "false", "AZURE_CORE_CHECK_VERSION": "false",
            "AZURE_EXTENSION_USE_DYNAMIC_INSTALL": "no",
        }
        versions = json.loads(subprocess.check_output(["az", "version", "--output", "json"], env=env, timeout=60))
        assert versions["azure-cli"] == versions["azure-cli-core"] == "2.94.1", versions
        scenario = Path(home) / "scenario"
        subprocess.run(["azure-double", "init", "--directory", str(scenario)],
                       env=env, check=True, stdout=subprocess.DEVNULL, timeout=30)
        seed = scenario / "tenant.json"
        subscription = json.loads(seed.read_text())["subscriptions"][0]["subscriptionId"]
        command = ["azure-double", "start", "--output", "json", "--portal-port", "0", "--seed", str(seed)]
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
                delete(env, scenario, endpoints, root, subscription)
            finally:
                server.terminate()


if __name__ == "__main__":
    main()
