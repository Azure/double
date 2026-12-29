"""Run the location tests of one released client and report their outcomes.

The acceptance check starts this runner in each client image with `--client sdk` or `--client cli`
and `--results <file>`. A case passes only when each test that `tests.json` names for it exits 0
and prints its own pass line, `PASS <test>`.
"""

import argparse
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent
sys.path.append(str(ROOT.parent / "shared"))
from suite_runner import run_suite  # noqa: E402

TIMEOUT = 300
# The last part of each test's output that a case's detail keeps.
TAIL = 3000


def judge(case, runs):
    failures, logs = [], []
    for run in runs:
        output = run.stdout + run.stderr
        passed = f"PASS {run.method}" in output.splitlines()
        if run.code is None:
            failures.append(f"{run.test}: timed out after {TIMEOUT} seconds")
        elif run.code != 0 or not passed:
            failures.append(
                f"{run.test}: exit {run.code}, pass line {'present' if passed else 'missing'}")
        logs.append(f"{run.test} log:\n{output[-TAIL:]}")
    print(f"CASE {case['id']}: {'FAILED' if failures else 'PASSED'}", flush=True)
    return failures, "\n".join(failures + logs)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--client", choices=["sdk", "cli"], required=True)
    parser.add_argument("--results", required=True)
    args = parser.parse_args()
    program = f"list_locations_{args.client}.py"
    return run_suite(ROOT, args.results, program,
                     lambda method: [sys.executable, str(ROOT / program), method], judge, TIMEOUT)


if __name__ == "__main__":
    sys.exit(main())
