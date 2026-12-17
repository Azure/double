"""Run the builder's named tests and report their actual outcomes."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys

# These cases require the locked localhost challenge exception directly or by
# inheritance, including key-vault-audience-alias via v1-v2-token-validation.
LOCKED_LOCALHOST = {
    "secret-version-lifecycle", "python-latest-property-update",
    "enumerate-secret-pages", "python-enumerate-secret-pages", "delete-recover-purge",
    "backup-restore-versions", "disabled-secret-transition", "read-outside-validity-window",
    "permission-isolation", "https-bearer-challenge", "v1-v2-token-validation", "key-vault-audience-alias",
    "missing-secret-error-and-request-id", "malformed-backup-error", "retry-read-without-mutation",
    "python-retry-read-without-mutation", "python-https-and-http-authentication", "purge-protection-preserves-recovery",
}
CERTIFICATE_CASES = {
    "certificate-client-credentials", "unregistered-certificate-refused", "python-certificate-needs-instance-discovery",
}
PREFIX = "request-evidence: "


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


parser = argparse.ArgumentParser()
parser.add_argument("--client", choices=["dotnet", "python"], required=True)
parser.add_argument("--results", required=True)
args = parser.parse_args()
root = Path(__file__).parent
pack = json.loads((root / "pack.json").read_text())
names = json.loads((root / "tests.json").read_text())
cases = []
for scenario in pack["scenarios"]:
  case = scenario["case"]
  tests = names[case["id"]]
  selected = [test for test in tests if test.split("::")[0].endswith(
    ".cs" if args.client == "dotnet" else ".py")]
  if not selected:
    continue
  if case["id"] in LOCKED_LOCALHOST:
    cases.append({"id": case["id"], "outcome": "skipped", "tests": [],
                  "detail": "Untested: this runner uses vault.azure-double.localhost with challenge verification on."})
    continue
  if (case.get("client") or {}).get("version") == "4.7.0":
    cases.append({"id": case["id"], "outcome": "error", "tests": [],
           "detail": "The pinned Python 4.7.0 image is unavailable."})
    continue
  ran = []
  failures = []
  observations = []
  certificate = case["id"] in CERTIFICATE_CASES
  for test in selected:
    method = test.split("::")[1]
    assembly = root / "dotnet" / "KeyVaultAcceptance.dll"
    if not assembly.exists():
      assembly = root / "dotnet" / "bin" / "Debug" / "net10.0" / "KeyVaultAcceptance.dll"
    command = (["dotnet", str(assembly), method]
          if args.client == "dotnet" else
          [sys.executable, "-m", "unittest", "run.Cases." + method])
    ran.append(test)
    try:
      result = subprocess.run(command, cwd=root, capture_output=True, text=True, timeout=180)
    except subprocess.TimeoutExpired:
      failures.append(f"{test}: timed out after 180 seconds.")
      continue
    if certificate:
      try:
        rows = list(request_evidence(result.stdout))
        observations.extend(rows)
        if not rows and not result.returncode:
          failures.append(f"{test}: no request evidence.")
      except ValueError:
        failures.append(f"{test}: invalid request evidence.")
      if result.returncode:
        failures.append(f"{test}: client test failed (exit {result.returncode}).")
    elif result.returncode:
      failures.append(result.stdout + result.stderr)
  detail = "\n".join(failures)
  if observations:
    detail = "\n".join(filter(None, (detail, json.dumps(observations))))
  cases.append({"id": case["id"], "outcome": "failed" if failures else "passed",
         "detail": detail, "tests": ran})
Path(args.results).write_text(json.dumps({"cases": cases}, indent=2))
