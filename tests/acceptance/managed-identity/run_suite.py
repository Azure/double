"""Run the managed identity suite's named tests for one client and report their actual outcomes.

The acceptance check starts this runner in each client image with `--client dotnet` or
`--client python` and `--results <file>`. It runs each case's named tests through the loop the
acceptance suites share, each test in its own process, and reports a case passed only when every
named test exited 0 and printed its own pass line, `PASS <test>`.
"""

import argparse
from pathlib import Path
import sys

# The loop the acceptance suites share. Each client image copies it next to this file.
sys.path.append(str(Path(__file__).resolve().parent.parent / "shared"))
from suite_runner import run_suite  # noqa: E402

TIMEOUT = 300
# The last part of each test's output that a case's detail keeps.
TAIL = 3000


def judge(case, runs, timeout=TIMEOUT):
    """A test passes when it exits 0 and prints its pass line. The detail keeps the reason each
    failing test failed, then the end of every test's output, which holds no token."""
    failures, logs = [], []
    for run in runs:
        output = run.stdout + run.stderr
        passed = any(line.rstrip() == f"PASS {run.method}" for line in output.splitlines())
        print(f"----- {run.test} (exit {run.code})")
        sys.stdout.write(output if not output or output.endswith("\n") else output + "\n")
        if run.code is None:
            failures.append(f"{run.test}: timed out after {timeout} seconds")
        elif run.code != 0 or not passed:
            failures.append(f"{run.test}: exit {run.code}, pass line {'present' if passed else 'missing'}")
        logs.append(f"{run.test} log:\n{output[-TAIL:]}")
    print(f"CASE {case['id']}: {'FAILED' if failures else 'PASSED'}")
    return failures, "\n".join(failures + logs)


def command(client, root):
    if client == "dotnet":
        return lambda method: ["dotnet", str(root / "bin" / "ManagedIdentityAcceptance.dll"), method]
    return lambda method: [sys.executable, str(root / "run.py"), method]


def main(arguments, timeout=TIMEOUT):
    parser = argparse.ArgumentParser()
    parser.add_argument("--client", choices=["dotnet", "python"], required=True)
    parser.add_argument("--results", required=True)
    args = parser.parse_args(arguments)
    root = Path(__file__).resolve().parent
    return run_suite(root, args.results, ".cs" if args.client == "dotnet" else ".py",
                     command(args.client, root), lambda case, runs: judge(case, runs, timeout), timeout)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
