"""Run the locked listing cases from the Storage lifecycle client driver."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
from tempfile import TemporaryDirectory
import traceback
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen
from uuid import uuid4

from azure.cli.core.azclierror import AzCLIError
from azure.core.exceptions import AzureError

import lifecycle


class Fixture(lifecycle.Fixture):
    def __init__(self, group, subscription=None, additional_subscription=None):
        if subscription is None:
            tenant, subscription, app, registration, principal, arm, key = (
                str(uuid4()) for _ in range(7)
            )
            self.sign_in(tenant, subscription, app, registration, principal, arm, key,
                         additional_subscription)
        super().__init__(group, subscription)

    def sign_in(self, tenant, subscription, app, registration, principal, arm, key,
                additional_subscription=None):
        secret = secrets.token_urlsafe(32)
        arm_app = "797f4846-ba00-4fd7-ba43-dac1f8f63013"
        document = {
            "organization": {"id": tenant, "displayName": "Listing Tenant"},
            "subscriptions": [{"subscriptionId": subscription, "displayName": "Listing Subscription"}],
            "applications": [{"id": registration, "appId": app, "passwordCredentials": [{
                "keyId": key, "secretText": secret, "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z",
            }]}],
            "servicePrincipals": [
                {"id": principal, "appId": app},
                {"id": arm, "appId": arm_app, "servicePrincipalNames": [
                    arm_app, lifecycle.AUDIENCE, lifecycle.AUDIENCE.rstrip("/"),
                ]},
            ],
        }
        if additional_subscription is not None:
            document["subscriptions"].append({"subscriptionId": additional_subscription,
                                              "displayName": "Other Listing Subscription"})
        request = Request(
            "http://127.0.0.1:7400/api/management/tenants",
            json.dumps({"document": document}).encode(), {"Content-Type": "application/json"},
        )
        with urlopen(request, timeout=10) as response:
            assert response.status == 200
        succeeded = lifecycle.succeeded
        succeeded(
            "cloud", "register", "--name", "AzureDouble",
            "--endpoint-resource-manager", lifecycle.ARM,
            "--endpoint-active-directory", "https://localhost:7402",
            "--endpoint-active-directory-resource-id", lifecycle.AUDIENCE,
            "--endpoint-microsoft-graph-resource-id", "https://localhost:7403/",
            "--endpoint-management", lifecycle.AUDIENCE, "--skip-endpoint-discovery",
        )
        succeeded("cloud", "set", "--name", "AzureDouble")
        succeeded("login", "--service-principal", "--username", app, "--password", secret,
                  "--tenant", tenant)
        succeeded("account", "set", "--subscription", subscription)


def run_case(case_id):
    test_name = "test_" + case_id.replace("-", "_")
    with TemporaryDirectory(prefix="storage-listing-") as config:
        env = {**os.environ, "AZURE_CONFIG_DIR": config, "AZURE_EXTENSION_DIR": config + "/extensions",
               "AZURE_CORE_INSTANCE_DISCOVERY": "false", "AZURE_CORE_COLLECT_TELEMETRY": "false",
               "AZURE_CORE_CHECK_VERSION": "false", "AZURE_EXTENSION_USE_DYNAMIC_INSTALL": "no",
               "AZURE_LOGGING_ENABLE_LOG_FILE": "false", "REQUESTS_CA_BUNDLE": lifecycle.ROOT,
               "NO_PROXY": "*"}
        env.pop("AZURE_CLI_DISABLE_CONNECTION_VERIFICATION", None)
        result = subprocess.run([sys.executable, __file__, "--case", test_name], env=env,
                                capture_output=True, text=True, timeout=300)
    return {
        "id": case_id,
        "outcome": "passed" if result.returncode == 0 else "failed",
        "detail": result.stdout.strip() or ("The released client matched the locked result."
                                            if result.returncode == 0 else "The client did not complete."),
        "tests": [f"tests/acceptance/storage/lifecycle/run.py::{test_name}"],
    }


def main():
    if sys.argv[1] == "--versions":
        for name in sys.argv[2:]:
            print(lifecycle.importlib.metadata.version(name))
    elif sys.argv[1] == "--case":
        lifecycle.Fixture = Fixture
        test = getattr(lifecycle, sys.argv[2])
        try:
            test()
        except HTTPError as error:
            print(f"Tenant import returned HTTP {error.code}.")
            return 1
        except URLError as error:
            print(f"The product's tenant import did not answer ({type(error.reason).__name__}).")
            return 1
        except (AssertionError, AttributeError, AzCLIError, AzureError, KeyError, OSError,
                TypeError, ValueError, subprocess.TimeoutExpired) as error:
            frame = traceback.extract_tb(error.__traceback__)[-1]
            print(f"{type(error).__name__} in {Path(frame.filename).name}:{frame.lineno}.")
            return 1
    else:
        pack = json.loads(Path(__file__).with_name("pack.json").read_text())
        case_ids = [scenario["case"]["id"] for scenario in pack["scenarios"]]
        with ThreadPoolExecutor(max_workers=4) as pool:
            cases = list(pool.map(run_case, case_ids))
        Path(sys.argv[1]).write_text(json.dumps({"cases": cases}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
