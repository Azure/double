"""Report the MSAL for Python scripts through the shared acceptance runner."""

import argparse
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent
sys.path.append(str(ROOT.parent / "shared"))
from suite_runner import run_suite  # noqa: E402


def command(method):
    return [sys.executable, str(ROOT / f"{method}.py")]


def judge(case, runs):
    failures = []
    for run in runs:
        # Each script prints this line last, after its checks.
        last = (run.stdout.splitlines() or [""])[-1]
        if run.code != 0 or not last.startswith("MSAL for Python 1.40.0 "):
            detail = "timed out" if run.code is None else run.stderr[-3000:]
            failures.append(f"{run.test}: {detail}")
    return failures, "\n".join(failures) or f"Passed {case['id']}"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--results", required=True)
    args = parser.parse_args()
    sys.exit(run_suite(ROOT, args.results, ".py", command, judge, 300))
