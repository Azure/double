"""Runs the Python cases of run.py against a temporary Azure vault. Only the setup differs."""

import argparse
import io
import json
import os
import sys
import time
import unittest
from importlib.metadata import version
from pathlib import Path
from urllib.parse import urlparse

import requests
from azure.core.exceptions import HttpResponseError, ResourceNotFoundError
from azure.identity import ClientSecretCredential

from azure.keyvault.secrets._shared import HttpChallengeCache

from run import EXCHANGES, Cases, Observe

RUNS = {
    "python-latest-property-update": "test_python_latest_property_update",
    "python-enumerate-secret-pages": "test_python_enumerate_secret_pages",
}
SKIPS = {
    "python-retry-read-without-mutation":
        "The case makes the vault fail on demand, and Azure can't be told to fail.",
    "python-https-and-http-authentication":
        "The case calls the portal of Azure Double over plain HTTP.",
    "python-unsupported-api-version-error":
        "The case expects Azure Double's own message for an API version that only Azure serves.",
    "python-unconfigured-vault-name":
        "The case asks for a vault that Azure Double doesn't have, at an address that only Azure Double serves.",
    "python-wildcard-vault-name":
        "The case starts Azure Double with an address for any vault name.",
    "python-wrong-typed-secret-property":
        "The case expects Azure Double's own answer, and no recorded Azure run gives Azure's.",
    "python-certificate-needs-instance-discovery":
        "The case signs in at Azure Double with a certificate that Azure Double issued.",
}
PURGE_SECONDS = 120


def setting(name):
    value = os.environ.get(name)
    if not value:
        raise SystemExit(f"Set {name}.")
    return value


class ObserveAzure(Observe):
    """Records each answer that the vault gives the client."""

    def __init__(self):
        session = requests.Session()
        session.trust_env = False
        super().__init__(True, session)
        self.answers = []

    def document(self, response):
        """What a response holds, or an empty document when a server in front of the vault answers in
        something else than JSON. The answer is recorded, and the client decides what to do with it."""
        try:
            document = json.loads(response.text())
        except ValueError:
            return {}
        return document if isinstance(document, dict) else {}

    def send(self, request, **kwargs):
        response = super().send(request, **kwargs)
        error = self.document(response).get("error") if response.status_code >= 400 else None
        code = error.get("code") if isinstance(error, dict) else None
        self.answers.append(f"{request.method} {response.status_code} {code or ''}".rstrip())
        return response


class AzureCases(Cases):
    """The cases of run.py, with a client of the temporary vault instead of a new product."""

    def setUp(self):
        self.vault = setting("KEY_VAULT_ENDPOINT")
        EXCHANGES.record_vault(self.vault, setting("KEY_VAULT_AZURE_TENANT"))
        self.trust = True
        self.credential = ClientSecretCredential(
            setting("KEY_VAULT_AZURE_TENANT"), setting("KEY_VAULT_AZURE_CLIENT"),
            setting("KEY_VAULT_AZURE_SECRET"))
        self.addCleanup(self.credential.close)
        self.observer = ObserveAzure()
        self.client = self.make_client()
        self.addCleanup(self.client.close)
        try:
            self.empty_vault()
        finally:
            # The report holds a case's own answers, also when emptying the vault fails.
            self.observer.calls.clear()
            self.observer.answers.clear()
            EXCHANGES.exchanges.clear()
            # Each test against Azure Double is a new process, whose first request gets the vault's
            # challenge. The client forgets the challenge here, so each case gets it from Azure too.
            HttpChallengeCache.clear()

    def empty_vault(self):
        """Every case uses the same vault, so this deletes and purges the secrets of the one before."""
        for secret in list(self.client.list_properties_of_secrets()):
            self.client.begin_delete_secret(secret.name).wait()
        names = [secret.name for secret in self.client.list_deleted_secrets()]
        for name in names:
            self.client.purge_deleted_secret(name)
        waited = time.monotonic()
        for name in names:
            while True:
                try:
                    self.client.get_deleted_secret(name)
                except ResourceNotFoundError:
                    break
                self.assertLess(time.monotonic() - waited, PURGE_SECONDS,
                                "Azure didn't purge the secrets in 2 minutes.")
                time.sleep(1)


def redact(text):
    """The detail is for people to share, so it holds neither the vault's name nor the tenant."""
    host = urlparse(setting("KEY_VAULT_ENDPOINT")).hostname
    for private, shown in [(host, "<vault>"), (setting("KEY_VAULT_AZURE_TENANT"), "<tenant>"),
                           (setting("KEY_VAULT_AZURE_CLIENT"), "<client>")]:
        text = text.replace(private, shown)
    return text


class Result(unittest.TestResult):
    """Keeps the error itself, because a traceback's text can hold what a report must not."""

    def __init__(self):
        super().__init__(io.StringIO())
        self.problem = None

    def addError(self, test, err):
        super().addError(test, err)
        self.keep(err[1])

    def addFailure(self, test, err):
        super().addFailure(test, err)
        self.keep(err[1])

    def keep(self, error):
        if self.problem is not None:
            return
        if isinstance(error, HttpResponseError):
            code = getattr(error.error, "code", None)
            self.problem = f"Unexpected SDK status {error.status_code}, code {code}."
        elif isinstance(error, AssertionError):
            self.problem = redact(str(error))
        else:
            self.problem = type(error).__name__


def run_case(identifier, method):
    test = AzureCases(method)
    result = Result()
    started = time.monotonic()
    test.run(result)
    print(f"A case ended after {time.monotonic() - started:.0f} seconds.", file=sys.stderr)
    passed = result.testsRun == 1 and result.wasSuccessful() and not result.skipped
    observer = getattr(test, "observer", None)
    return {
        "id": identifier,
        "outcome": "passed" if passed else "failed",
        "detail": ("The released Python client matched the expected result." if passed
                   else result.problem or "The test didn't run."),
        "tests": [f"tests/acceptance/key-vault/run.py::{method}"],
        "responses": observer.answers if observer else [],
        "exchanges": list(EXCHANGES.exchanges),
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--results", required=True)
    results = Path(parser.parse_args().results)
    host = urlparse(setting("KEY_VAULT_ENDPOINT"))
    if host.scheme != "https" or host.port or not (host.hostname or "").endswith(".vault.azure.net"):
        raise SystemExit("Use an Azure Key Vault address.")
    cases = [run_case(identifier, method) for identifier, method in RUNS.items()]
    cases += [{"id": identifier, "outcome": "skipped", "detail": reason, "tests": [], "responses": []}
              for identifier, reason in SKIPS.items()]
    names = ["azure-keyvault-secrets", "azure-identity", "azure-core"]
    # The run's report has the time at which the .NET program started, because that one runs first.
    results.write_text(json.dumps({
        "started": "", "versions": {name: version(name) for name in names},
        "replacements": EXCHANGES.replacements, "cases": cases,
    }), encoding="utf-8")


if __name__ == "__main__":
    main()
