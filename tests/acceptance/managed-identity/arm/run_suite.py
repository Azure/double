"""Report the named identity tests through the shared acceptance runner."""

import argparse
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent
sys.path.append(str(ROOT.parents[1] / "shared"))
from suite_runner import run_suite  # noqa: E402


def command(method):
    return [sys.executable, "-m", "unittest", "-v", f"run.Identities.{method}"]


def judge(case, runs):
    failures = []
    for run in runs:
        passed = f"{run.method} (run.Identities.{run.method}) ... ok"
        if run.code != 0 or passed not in run.stderr.splitlines():
            detail = "timed out" if run.code is None else run.stderr[:3000]
            failures.append(f"{run.test}: {detail}")
    return failures, "\n".join(failures) or f"Passed {case['id']}"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--results", required=True)
    args = parser.parse_args()
    sys.exit(run_suite(ROOT, args.results, "run.py", command, judge, 300))
