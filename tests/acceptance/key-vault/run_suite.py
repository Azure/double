"""Run the builder's named tests and report their actual outcomes."""

import argparse
import json
from pathlib import Path
import subprocess
import sys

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
  if (case.get("client") or {}).get("version") == "4.7.0":
    cases.append({"id": case["id"], "outcome": "error", "tests": [],
           "detail": "The pinned Python 4.7.0 image is unavailable."})
    continue
  ran = []
  failures = []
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
    if result.returncode:
      failures.append(result.stdout + result.stderr)
  cases.append({"id": case["id"], "outcome": "failed" if failures else "passed",
         "detail": "\n".join(failures), "tests": ran})
Path(args.results).write_text(json.dumps({"cases": cases}, indent=2))
