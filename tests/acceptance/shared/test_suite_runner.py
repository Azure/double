"""Tests of the shared client runner loop, with real child processes and no SDK or product."""

import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
from suite_runner import run_suite  # noqa: E402

# A stand-in test program: each method prints what a test would and ends as its name says.
CLIENT = """
import json, os, sys, time
method = sys.argv[1]
if method == "test_unreadable":
    open(os.environ["ACCEPTANCE_EXCHANGES"], "w").close()
if method.startswith("test_recorded") and "ACCEPTANCE_EXCHANGES" in os.environ:
    with open(os.environ["ACCEPTANCE_EXCHANGES"], "w") as file:
        endpoint = "elsewhere" if method == "test_recorded_elsewhere" else "here"
        json.dump({"replacements": {"{endpoint}": endpoint}, "exchanges": [method]}, file)
if method.startswith("test_left"):
    left = b'{"replacements": {}, "exchanges": ["left"]}'
    with open(os.environ["ACCEPTANCE_EXCHANGES"], "wb") as file:
        file.write(b"\\xff" if method == "test_left_unreadable" else left)
if method.startswith(("test_left", "test_silent")):
    print(os.environ["ACCEPTANCE_EXCHANGES"], flush=True)
if method == "test_left_slow":
    time.sleep(60)
if method == "test_left_unreadable":
    sys.exit(3)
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

    def suite(self, names, skip=None, unrecorded=()):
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
                         lambda method: [sys.executable, "client.py", method], judge, 5, skip,
                         unrecorded)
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

    def test_a_case_holds_the_exchanges_its_tests_wrote_and_the_values_of_its_own_run(self):
        cases = self.suite({
            "recorded": ["client.py::test_recorded_one", "client.py::test_recorded_two"],
            "silent": ["client.py::test_one"],
            "later": ["client.py::test_recorded_elsewhere"],
        })
        self.assertEqual(cases["recorded"]["exchanges"], ["test_recorded_one", "test_recorded_two"])
        self.assertEqual(cases["recorded"]["replacements"], {"{endpoint}": "here"})
        self.assertEqual(cases["silent"]["exchanges"], [])
        self.assertEqual(cases["later"]["replacements"], {"{endpoint}": "elsewhere"})

    def test_a_test_that_writes_nothing_gets_no_exchanges_of_an_earlier_test(self):
        cases = self.suite({
            "failed": ["client.py::test_left_unreadable"],
            "after-failed": ["client.py::test_silent_one"],
            "timed-out": ["client.py::test_left_slow"],
            "after-timed-out": ["client.py::test_silent_two"],
        })
        self.assertEqual(cases["failed"]["outcome"], "failed")
        self.assertEqual(cases["timed-out"]["exchanges"], ["left"])
        for silent in ("after-failed", "after-timed-out"):
            self.assertEqual(cases[silent]["outcome"], "passed")
            self.assertEqual(cases[silent]["exchanges"], [])
        files = [Path(runs[0].stdout.splitlines()[0]) for runs in self.runs.values()]
        self.assertEqual(len({file.parent for file in files}), len(files))
        self.assertEqual([file for file in files if file.parent.exists()], [])

    def test_two_tests_of_one_case_with_different_values_of_a_run_are_an_error(self):
        cases = self.suite({
            "moved": ["client.py::test_recorded_one", "client.py::test_recorded_elsewhere"],
            "after": ["client.py::test_recorded_one"],
        })
        self.assertEqual(cases["moved"]["outcome"], "error")
        self.assertIn("{endpoint}", cases["moved"]["detail"])
        self.assertEqual(cases["moved"]["exchanges"], [])
        self.assertEqual(cases["after"]["outcome"], "passed")

    def test_exchanges_that_cannot_be_read_are_an_error_of_their_own_case(self):
        cases = self.suite({
            "unreadable": ["client.py::test_unreadable"],
            "after": ["client.py::test_one"],
        })
        self.assertEqual(cases["unreadable"]["outcome"], "error")
        self.assertEqual(cases["after"]["outcome"], "passed")

    def test_a_case_named_as_unrecorded_passes_without_exchanges(self):
        with mock.patch.dict(os.environ, ACCEPTANCE_EXCHANGES=str(self.root / "inherited")):
            cases = self.suite({
                "moved": ["client.py::test_recorded_one", "client.py::test_recorded_elsewhere"],
            }, unrecorded={"moved"})
        self.assertEqual(cases["moved"]["outcome"], "passed")
        self.assertEqual(cases["moved"]["exchanges"], [])
        self.assertEqual(cases["moved"]["replacements"], {})
        self.assertFalse((self.root / "inherited").exists())

    def test_the_judge_decides_each_outcome_from_every_named_test(self):
        cases = self.suite({
            "passes": ["client.py::test_one", "client.py::test_two"],
            "one-fails": ["client.py::test_one", "client.py::test_exit"],
        })
        self.assertEqual([run.method for run in self.runs["passes"]], ["test_one", "test_two"])
        self.assertEqual(cases["passes"], {"id": "passes", "outcome": "passed", "detail": "ran",
                                           "tests": ["client.py::test_one", "client.py::test_two"],
                                           "exchanges": [], "replacements": {}})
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
