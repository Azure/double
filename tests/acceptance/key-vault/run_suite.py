"""Run the builder's named tests and report their actual outcomes."""

import argparse
import json
from pathlib import Path
import re
import sys

# The loop the acceptance suites share. The client image copies it next to this file.
sys.path.append(str(Path(__file__).resolve().parent.parent / "shared"))
from suite_runner import run_suite  # noqa: E402

CERTIFICATE_CASES = {
    "certificate-client-credentials", "unregistered-certificate-refused", "python-certificate-needs-instance-discovery",
}
PREFIX = "request-evidence: "
TIMEOUT = 180


def request_evidence(stdout):
    """Admit only the certificate record schema; never forward raw subprocess output."""
    for line in stdout.splitlines():
        if not line.startswith(PREFIX):
            continue
        row = json.loads(line[len(PREFIX):])
        if not isinstance(row, dict) or set(row) != {"destination", "method", "path", "status", "authenticated"}:
            raise ValueError("Invalid request evidence.")
        if (not isinstance(row["destination"], str) or not re.fullmatch(
                r"other|https://(?:localhost|vault\.azure-double\.localhost|login\.microsoftonline\.com)(?::[0-9]{1,5})?",
                row["destination"])
                or row["method"] not in ("GET", "POST", "PUT", "other")
                or row["path"] not in ("/secrets/certificate-secret", "/secrets/certificate-secret/",
                                       "/{tenant}/oauth2/v2.0/token",
                                       "/common/discovery/instance", "/dstsv2/{tenant}/.well-known/openid-configuration",
                                       "/{other}")
                or (row["status"] is not None and not (type(row["status"]) is int and 100 <= row["status"] <= 599))
                or type(row["authenticated"]) is not bool):
            raise ValueError("Invalid request evidence.")
        yield row


def judge(case, runs):
    """A case fails on any test that times out or exits nonzero. A certificate case's detail holds
    only the request evidence its tests printed, never their raw output."""
    failures = []
    observations = []
    certificate = case["id"] in CERTIFICATE_CASES
    for run in runs:
        if run.code is None:
            failures.append(f"{run.test}: timed out after {TIMEOUT} seconds.")
            continue
        if certificate:
            try:
                rows = list(request_evidence(run.stdout))
                observations.extend(rows)
                if not rows and not run.code:
                    failures.append(f"{run.test}: no request evidence.")
            except ValueError:
                failures.append(f"{run.test}: invalid request evidence.")
            if run.code:
                failures.append(f"{run.test}: client test failed (exit {run.code}).")
        elif run.code:
            failures.append(run.stdout + run.stderr)
    detail = "\n".join(failures)
    if observations:
        detail = "\n".join(filter(None, (detail, json.dumps(observations))))
    return failures, detail


# This case's two tests use different vaults and check the client's token requests, so their
# exchanges can't be compared as one case. No run against Azure records the case.
UNRECORDED = {"python-https-and-http-authentication"}


def skip(case):
    if (case.get("client") or {}).get("version") == "4.7.0":
        return "The pinned Python 4.7.0 image is unavailable."
    return None


def command(client, root):
    if client == "python":
        return lambda method: [sys.executable, "-m", "unittest", "run.Cases." + method]
    assembly = root / "dotnet" / "KeyVaultAcceptance.dll"
    if not assembly.exists():
        assembly = root / "dotnet" / "bin" / "Debug" / "net10.0" / "KeyVaultAcceptance.dll"
    return lambda method: ["dotnet", str(assembly), method]


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--client", choices=["dotnet", "python"], required=True)
    parser.add_argument("--results", required=True)
    args = parser.parse_args()
    root = Path(__file__).parent
    sys.exit(run_suite(root, args.results, ".cs" if args.client == "dotnet" else ".py",
                       command(args.client, root), judge, TIMEOUT, skip, UNRECORDED))
