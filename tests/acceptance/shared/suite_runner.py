"""The client runner loop the acceptance suites share.

A suite's runner calls `run_suite` with how to start one named test and how to judge a case's
test runs. The loop reads the suite's `pack.json` and `tests.json`, runs each named test of this
client in its own process, and writes the results file the acceptance check reads
(factory/checks/acceptance/README.md, "Results file"). Credential calls and suite-specific
evidence stay in each suite's test programs and judge.
"""

from collections import namedtuple
import json
import os
from pathlib import Path
import subprocess
import tempfile

# One named test's process: `code` is its exit status, or None when it ran past the timeout.
Run = namedtuple("Run", "test method code stdout stderr")


def text(stream):
    """A captured stream as text. `subprocess.TimeoutExpired` carries the output read before the
    timeout as bytes even when the call asked for text, and None for a stream with no output."""
    if stream is None:
        return ""
    if isinstance(stream, bytes):
        return stream.decode("utf-8", errors="replace")
    return stream


def selected(names, case_id, suffix):
    """The named tests of one case that this client runs: those in a file ending with `suffix`."""
    return [test for test in names.get(case_id, []) if test.split("::")[0].endswith(suffix)]


def run_test(root, test, command, timeout, exchanges=None):
    """Runs one named test in its own process from the suite's folder.

    The test finds the file `exchanges` in `ACCEPTANCE_EXCHANGES`, and can write its exchanges there.
    Without `exchanges`, the test doesn't get the variable, even if this process has it.
    """
    method = test.split("::")[1]
    environment = dict(os.environ)
    environment.pop("ACCEPTANCE_EXCHANGES", None)
    if exchanges:
        environment["ACCEPTANCE_EXCHANGES"] = str(exchanges)
    try:
        finished = subprocess.run(command(method), cwd=root, capture_output=True, text=True,
                                  timeout=timeout, check=False, env=environment)
    except subprocess.TimeoutExpired as error:
        return Run(test, method, None, text(error.stdout), text(error.stderr))
    return Run(test, method, finished.returncode, text(finished.stdout), text(finished.stderr))


def recorded(file, replacements):
    """The exchanges a test wrote to `file`, if any. Adds the values of its run they hold to `replacements`."""
    if not file.exists():
        return []
    written = json.loads(file.read_text())
    for placeholder, value in written["replacements"].items():
        if replacements.setdefault(placeholder, value) != value:
            raise ValueError(f"Two tests of one case give {placeholder} different values, "
                             "so its exchanges can't be compared.")
    return written["exchanges"]


def run_suite(root, results, suffix, command, judge, timeout, skip=None, unrecorded=()):
    """Runs every case that has a named test in a file ending with `suffix`, and writes the results.

    `command(method)` gives the command that runs one test. `judge(case, runs)` gives the case's
    failures, a list of text that is empty when the case passed, and its detail. `skip(case)` gives
    the reason a case can't run in this client, which reports it as an error without running it.
    `unrecorded` names the cases whose exchanges can't be compared, and their tests record none. In
    any other case, exchanges that can't be read or joined make the outcome an error.
    A case without a named test for this client has no result here, and the check reports it.
    """
    root = Path(root)
    pack = json.loads((root / "pack.json").read_text())
    names = json.loads((root / "tests.json").read_text())
    cases = []
    for scenario in pack["scenarios"]:
        case = scenario["case"]
        tests = selected(names, case["id"], suffix)
        if not tests:
            continue
        reason = skip(case) if skip else None
        if reason:
            cases.append({"id": case["id"], "outcome": "error", "tests": [], "detail": reason})
            continue
        runs, exchanges, replacements, unusable = [], [], {}, None
        for test in tests:
            # A folder of its own, so that no test can read or replace what another test wrote.
            with tempfile.TemporaryDirectory() as folder:
                file = Path(folder) / "exchanges.json"
                target = None if case["id"] in unrecorded else file
                runs.append(run_test(root, test, command, timeout, target))
                try:
                    exchanges += recorded(file, replacements)
                except ValueError as error:
                    unusable = str(error)
        failures, detail = judge(case, runs)
        outcome = "failed" if failures else "error" if unusable else "passed"
        if unusable:
            detail, exchanges = f"{detail} {unusable}".strip(), []
        cases.append({"id": case["id"], "outcome": outcome,
                      "detail": detail, "tests": tests, "exchanges": exchanges,
                      "replacements": replacements})
    Path(results).write_text(json.dumps({"cases": cases}, indent=2))
    return 0
