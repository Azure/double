"""Tests of the managed identity suite runner, with real child processes and no SDK or product.

Run with Python 3.11 or later from the repository root:
`python3 tests/acceptance/managed-identity/test_run_suite.py -v`.
"""

import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent
PYTHON = "tests/acceptance/managed-identity/python/run.py::"
DOTNET = "tests/acceptance/managed-identity/dotnet/Program.cs::"

# A stand-in for python/run.py: each test prints what a test would and ends as its name says.
CLIENT = """
import sys, time
method = sys.argv[1]
if method == "test_slow":
    print("partial output", flush=True)
    time.sleep(60)
if method == "test_no_pass_line":
    sys.exit(0)
print("PASS test_other" if method == "test_wrong_pass_line" else f"PASS {method}")
sys.exit(1 if method == "test_exit_one" else 0)
"""


class RunSuiteTests(unittest.TestCase):
    def test_a_case_passes_only_on_exit_zero_and_its_own_pass_line(self):
        cases = self.run_suite({
            "passes": [PYTHON + "test_passes"],
            "no-pass-line": [PYTHON + "test_no_pass_line"],
            "wrong-pass-line": [PYTHON + "test_wrong_pass_line"],
            "exit-one": [PYTHON + "test_exit_one"],
        })
        self.assertEqual(cases["passes"]["outcome"], "passed")
        self.assertEqual(cases["passes"]["tests"], [PYTHON + "test_passes"])
        self.assertTrue(cases["passes"]["detail"].endswith("log:\nPASS test_passes\n"))
        self.assertEqual(cases["no-pass-line"]["outcome"], "failed")
        self.assertTrue(cases["no-pass-line"]["detail"].startswith(
            PYTHON + "test_no_pass_line: exit 0, pass line missing\n"))
        self.assertEqual(cases["wrong-pass-line"]["outcome"], "failed")
        self.assertTrue(cases["wrong-pass-line"]["detail"].startswith(
            PYTHON + "test_wrong_pass_line: exit 0, pass line missing\n"))
        self.assertEqual(cases["exit-one"]["outcome"], "failed")
        self.assertTrue(cases["exit-one"]["detail"].startswith(
            PYTHON + "test_exit_one: exit 1, pass line present\n"))

    def test_a_test_that_prints_and_times_out_fails_and_the_next_case_runs(self):
        cases = self.run_suite({
            "slow": [PYTHON + "test_slow"],
            "after": [PYTHON + "test_after"],
        })
        self.assertEqual(cases["slow"]["outcome"], "failed")
        self.assertEqual(cases["slow"]["detail"], "\n".join([
            PYTHON + "test_slow: timed out after 5 seconds",
            PYTHON + "test_slow log:",
            "partial output",
            "",
        ]))
        self.assertEqual(cases["after"]["outcome"], "passed")

    def test_the_python_client_reports_only_its_own_cases(self):
        cases = self.run_suite({
            "dotnet-only": [DOTNET + "test_dotnet"],
            "python": [PYTHON + "test_python"],
        })
        self.assertEqual(sorted(cases), ["python"])

    def run_suite(self, names):
        """Runs the runner for the Python client in a copy of the client image's layout, with the
        stand-in test program, and returns the reported cases by ID."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            shutil.copyfile(ROOT / "run_suite.py", root / "run_suite.py")
            shutil.copyfile(ROOT.parent / "shared" / "suite_runner.py", root / "suite_runner.py")
            (root / "run.py").write_text(CLIENT)
            (root / "tests.json").write_text(json.dumps(names))
            (root / "pack.json").write_text(json.dumps(
                {"scenarios": [{"case": {"id": case_id}} for case_id in names]}))
            results = root / "results.json"
            driver = ("import sys; sys.path.insert(0, sys.argv[1]); import run_suite; "
                      "sys.exit(run_suite.main(sys.argv[2:], timeout=5))")
            subprocess.run([sys.executable, "-c", driver, str(root), "--client", "python",
                            "--results", str(results)], check=True, capture_output=True, text=True)
            return {case["id"]: case for case in json.loads(results.read_text())["cases"]}


if __name__ == "__main__":
    unittest.main()
