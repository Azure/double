"""Test result attribution without starting a product or loading an SDK."""

import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).parent


class ReportTests(unittest.TestCase):
    def test_locked_cases_are_not_run_or_passed_under_other_conditions(self):
        locked = {
            "secret-version-lifecycle", "python-latest-property-update",
            "enumerate-secret-pages", "python-enumerate-secret-pages",
            "delete-recover-purge", "backup-restore-versions", "disabled-secret-transition",
            "read-outside-validity-window", "permission-isolation", "https-bearer-challenge",
            "v1-v2-token-validation", "key-vault-audience-alias", "missing-secret-error-and-request-id",
            "malformed-backup-error", "retry-read-without-mutation", "python-retry-read-without-mutation",
            "python-https-and-http-authentication", "purge-protection-preserves-recovery",
        }
        for client in ("dotnet", "python"):
            result = self.run_suite(client)
            for case in result:
                if case["id"] in locked:
                    self.assertEqual(case["outcome"], "skipped", case["id"])
                    self.assertEqual(case["tests"], [], case["id"])
                    locked.remove(case["id"])
        self.assertEqual(locked, set())

    def test_certificate_detail_preserves_observations_not_raw_diagnostics(self):
        result = self.run_suite("python")
        case = next(row for row in result if row["id"] == "python-certificate-needs-instance-discovery")
        self.assertEqual(case["outcome"], "passed")
        self.assertEqual(json.loads(case["detail"]), [
            {"destination": "https://login.microsoftonline.com", "method": "GET",
             "path": "/common/discovery/instance", "status": None, "authenticated": False},
        ])

    def test_certificate_detail_rejects_unsanitized_observations(self):
        result = self.run_suite("python", path="/common/discovery/instance?synthetic-query")
        case = next(row for row in result if row["id"] == "python-certificate-needs-instance-discovery")
        self.assertEqual(case["outcome"], "failed")
        self.assertIn("invalid request evidence", case["detail"])
        self.assertNotIn("synthetic-query", case["detail"])
        self.assertNotIn("raw diagnostic", case["detail"])

    def run_suite(self, client, path="/common/discovery/instance"):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("run_suite.py", "pack.json", "tests.json"):
                shutil.copyfile(ROOT / name, root / name)
            # A process double for the report runner, not a Key Vault client.
            wrapper = root / "driver.py"
            evidence = "request-evidence: " + json.dumps(
                {"destination": "https://login.microsoftonline.com", "method": "GET",
                 "path": path, "status": None, "authenticated": False}) + "\n"
            wrapper.write_text(
                "import runpy, subprocess, sys\n"
                f"subprocess.run = lambda *a, **k: subprocess.CompletedProcess(a, 0, {evidence!r}, 'raw diagnostic')\n"
                "runpy.run_path(sys.argv.pop(1), run_name='__main__')\n"
            )
            result = root / "result.json"
            subprocess.run([sys.executable, wrapper, root / "run_suite.py", "--client", client,
                            "--results", result], check=True, capture_output=True, text=True)
            return json.loads(result.read_text())["cases"]


if __name__ == "__main__":
    unittest.main()
