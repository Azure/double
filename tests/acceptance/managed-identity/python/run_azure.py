"""Runs the cases of run.py on an Azure virtual machine or in an App Service app. Only the setup differs.

`cargo xtask acceptance-suite managed-identity --azure` creates the virtual machine, the
app, and their identities, starts this on both, and deletes everything afterward.
"""

import argparse
from datetime import datetime, timezone
from email.utils import parsedate_to_datetime
from importlib.metadata import version
import json
import logging
import os
from pathlib import Path
import re
import sys
from urllib.parse import urlsplit

import run

LOGIN = "https://login.microsoftonline.com"
MACHINE_RUNS = {
    "python-imds-system-assigned": "test_python_imds_system_assigned",
    "python-imds-user-assigned-client-id": "test_python_imds_user_assigned_client_id",
    "python-imds-unmatched-client-id": "test_python_imds_unmatched_client_id",
    "python-imds-without-assignment": "test_python_imds_without_assignment",
}
# The cases the run's Azure resources can't set up, and why.
SKIPPED = {"python-imds-without-assignment": "The run's virtual machine has assigned identities."}
APP_RUNS = {
    "python-app-service-system-assigned": "test_python_app_service_system_assigned",
    "python-app-service-wrong-header": "test_python_app_service_wrong_header",
}
# App Service sets this in an app that has an identity, and a virtual machine has no such setting.
ENDPOINT = os.environ.get("IDENTITY_ENDPOINT")


def setting(name):
    value = os.environ.get(f"MANAGED_IDENTITY_AZURE_{name}")
    if not value:
        raise SystemExit(f"Set MANAGED_IDENTITY_AZURE_{name}.")
    return value


class AzureHost(run.Host):
    """The identities that the run created, in place of a synthetic tenant."""

    # What the clients of the current case sent. Azure has no request log to read.
    requests = []

    def __init__(self, test, user_assigned, system_assigned=True):
        self.authority = LOGIN
        self.instant = datetime.now(timezone.utc)
        self.tenant = setting("TENANT")
        self.header = os.environ.get("IDENTITY_HEADER")
        system = "APP" if ENDPOINT else "SYSTEM"
        self.system_object, self.system_client = setting(f"{system}_OBJECT"), setting(f"{system}_CLIENT")
        self.user_object, self.user_client = setting("USER_OBJECT"), setting("USER_CLIENT")

    def last_entry(self, path):
        entries = [entry for entry in self.requests if entry["path"] == path]
        run.check(entries, f"the client sent a request to {path}")
        return entries[-1]

    def check_keys_address(self, address):
        run.check(address.startswith(LOGIN + "/"), "the authority publishes the signing keys")

    def check_answered_by(self, entry, name):
        """Only Azure Double's request log says what answered."""

    def audience(self, resource):
        return run.KEY_VAULT_APP


class Recorder(logging.Handler):
    """Records each request from the log of urllib3, which the released client sends them with."""

    def __init__(self):
        super().__init__()
        self.sent = []

    def emit(self, record):
        if not record.msg.startswith('%s://%s:%s "%s %s %s" %s'):
            return
        _, _, _, method, target, _, status = record.args[:7]
        address = urlsplit(target)
        self.sent.append({
            "method": method, "path": address.path, "status": status,
            "query": re.sub(r"(client_id=)[^&]*", r"\1REDACTED", address.query),
        })


def acquire(identity, scope, output):
    """The child: the token request of run.py, with a record of what the client sent."""
    recorder = Recorder()
    log = logging.getLogger("urllib3.connectionpool")
    log.setLevel(logging.DEBUG)
    log.propagate = False
    log.addHandler(recorder)
    status = run.acquire(identity, scope, output)
    result = json.loads(Path(output).read_text())
    Path(output).write_text(json.dumps(result | {"requests": recorder.sent}))
    return status


def recording(run_child):
    def child(*arguments, **options):
        result = run_child(*arguments, **options)
        AzureHost.requests += result.pop("requests")
        return result
    return child


def run_case(identifier, method):
    AzureHost.requests.clear()
    problem = None
    try:
        if identifier not in SKIPPED:
            run.TESTS[method]()
    except Exception as error:  # noqa: BLE001 - only an assertion's text holds nothing private
        problem = str(error) if isinstance(error, run.AssertionFailure) else type(error).__name__
    outcome = "skipped" if identifier in SKIPPED else "failed" if problem else "passed"
    return {
        "id": identifier,
        "outcome": outcome,
        "detail": SKIPPED.get(identifier) or problem or "The released Python client matched the expected result.",
        "tests": [f"tests/acceptance/managed-identity/python/run.py::{method}"],
        "responses": [f"{sent['method']} {sent['status']}" for sent in AzureHost.requests],
    }


def report():
    run.Host, run.PROGRAM = AzureHost, Path(__file__).resolve()
    run.run_child = recording(run.run_child)
    if ENDPOINT:
        run.APP_SERVICE_ENDPOINT = ENDPOINT
    # Azure's time, from the metadata that validating a token also reads.
    _, headers, _ = run.call("GET", f"{LOGIN}/{setting('TENANT')}/.well-known/openid-configuration")
    return {
        "started": parsedate_to_datetime(headers["Date"]).isoformat(),
        "versions": {name: version(name) for name in ["azure-identity", "msal"]},
        "cases": [run_case(identifier, method)
                  for identifier, method in (APP_RUNS if ENDPOINT else MACHINE_RUNS).items()],
    }


def main(arguments):
    if len(arguments) == 4 and arguments[0] == "--acquire":
        return acquire(*arguments[1:])
    parser = argparse.ArgumentParser()
    parser.add_argument("--results", required=True)
    results = Path(parser.parse_args(arguments).results)
    results.write_text(json.dumps(report()), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
