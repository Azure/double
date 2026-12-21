"""Tests of the shared client runner loop, with real child processes and no SDK or product."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from suite_runner import run_suite  # noqa: E402

# A stand-in test program: each method prints what a test would and ends as its name says.
CLIENT = """
import sys, time
method = sys.argv[1]
if method == "test_slow":
    print("partial output", flush=True)
    print("partial diagnostics", file=sys.stderr, flush=True)
    time.sleep(60)
if method == "test_skipped":
    open("skipped-ran", "w").close()
print(f"PASS {method}")
sys.exit(3 if method == "test_exit" else 0)
"""


class RunSuiteTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        (self.root / "client.py").write_text(CLIENT)
        self.runs = {}

    def suite(self, names, skip=None):
        """Writes a pack with one scenario per case in `names`, runs the loop, and returns the
        reported cases by ID."""
        (self.root / "tests.json").write_text(json.dumps(names))
        (self.root / "pack.json").write_text(json.dumps(
            {"scenarios": [{"case": {"id": case_id}} for case_id in names]}))
        results = self.root / "results.json"

        def judge(case, runs):
            self.runs[case["id"]] = runs
            failures = [f"{run.test}: exit {run.code}" for run in runs if run.code != 0]
            return failures, "\n".join(failures) or "ran"

        code = run_suite(self.root, results, ".py",
                         lambda method: [sys.executable, "client.py", method], judge, 5, skip)
        self.assertEqual(code, 0)
        return {case["id"]: case for case in json.loads(results.read_text())["cases"]}

    def test_a_test_that_prints_and_times_out_fails_and_the_runner_continues(self):
        cases = self.suite({
            "slow": ["client.py::test_slow"],
            "after": ["client.py::test_after"],
        })
        slow = self.runs["slow"][0]
        self.assertIsNone(slow.code)
        self.assertEqual(slow.stdout, "partial output\n")
        self.assertEqual(slow.stderr, "partial diagnostics\n")
        self.assertEqual(cases["slow"]["outcome"], "failed")
        self.assertEqual(cases["slow"]["detail"], "client.py::test_slow: exit None")
        self.assertEqual(cases["after"]["outcome"], "passed")
        self.assertEqual(self.runs["after"][0].stdout, "PASS test_after\n")

    def test_the_judge_decides_each_outcome_from_every_named_test(self):
        cases = self.suite({
            "passes": ["client.py::test_one", "client.py::test_two"],
            "one-fails": ["client.py::test_one", "client.py::test_exit"],
        })
        self.assertEqual([run.method for run in self.runs["passes"]], ["test_one", "test_two"])
        self.assertEqual(cases["passes"], {"id": "passes", "outcome": "passed", "detail": "ran",
                                           "tests": ["client.py::test_one", "client.py::test_two"]})
        self.assertEqual(cases["one-fails"]["outcome"], "failed")
        self.assertEqual(cases["one-fails"]["detail"], "client.py::test_exit: exit 3")

    def test_a_case_for_another_client_has_no_result_and_a_skipped_case_runs_nothing(self):
        cases = self.suite({
            "other-client": ["Program.cs::test_other"],
            "skipped": ["client.py::test_skipped"],
            "runs": ["client.py::test_runs"],
        }, skip=lambda case: "unavailable here" if case["id"] == "skipped" else None)
        self.assertNotIn("other-client", cases)
        self.assertEqual(cases["skipped"], {"id": "skipped", "outcome": "error", "tests": [],
                                            "detail": "unavailable here"})
        self.assertFalse((self.root / "skipped-ran").exists())
        self.assertEqual(cases["runs"]["outcome"], "passed")


if __name__ == "__main__":
    unittest.main()
