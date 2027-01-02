"""Verify what the report of a case on Azure holds, without Azure."""

from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch

import requests

import run
import run_azure


class Server(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(400 if "refuse" in self.path else 200)
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"{}")

    def log_message(self, *arguments):
        pass


class AzureReportTests(unittest.TestCase):
    def run_case(self, case):
        with patch.dict(run.TESTS, {"test": case}):
            return run_azure.run_case("case", "test")

    def test_a_token_request_records_what_the_client_sent(self):
        server = HTTPServer(("127.0.0.1", 0), Server)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        address = f"http://127.0.0.1:{server.server_port}/token"

        def client(identity, scope, output):
            requests.get(address, params={"client_id": "private", "resource": scope}, timeout=5)
            requests.get(address, params={"refuse": "1"}, timeout=5)
            Path(output).write_text(json.dumps({"ok": True}))
            return 0

        with tempfile.TemporaryDirectory() as folder, patch.object(run, "acquire", client):
            output = Path(folder) / "result.json"
            self.assertEqual(0, run_azure.acquire("system", "a", output))
            result = json.loads(output.read_text())

        self.assertEqual([
            {"method": "GET", "path": "/token", "status": 200, "query": "client_id=REDACTED&resource=a"},
            {"method": "GET", "path": "/token", "status": 400, "query": "refuse=1"},
        ], result["requests"])

    def test_a_report_holds_only_the_requests_of_its_case(self):
        sent = {"method": "GET", "path": "/token", "status": 200, "query": ""}
        child = run_azure.recording(lambda: {"ok": True, "requests": [sent]})

        for _ in range(2):
            report = self.run_case(child)
            self.assertEqual(("passed", ["GET 200"]), (report["outcome"], report["responses"]))

    def test_a_failure_holds_only_an_assertions_message(self):
        for error, detail in {run.AssertionFailure("shown"): "shown", ValueError("private"): "ValueError"}.items():
            with self.subTest(detail):
                def case():
                    raise error

                report = self.run_case(case)
                self.assertEqual(("failed", detail), (report["outcome"], report["detail"]))

    def test_each_host_runs_its_own_cases_with_its_own_identity(self):
        names = ["TENANT", "SYSTEM_OBJECT", "SYSTEM_CLIENT", "USER_OBJECT", "USER_CLIENT", "APP_OBJECT", "APP_CLIENT"]
        settings = {f"MANAGED_IDENTITY_AZURE_{name}": name for name in names}
        date = {"Date": "Fri, 25 Dec 2026 21:14:34 GMT"}
        for endpoint, cases, expected in [
            (None, run_azure.MACHINE_RUNS, (run.APP_SERVICE_ENDPOINT, None, "SYSTEM_OBJECT", "SYSTEM_CLIENT")),
            ("http://app/token", run_azure.APP_RUNS, ("http://app/token", "header", "APP_OBJECT", "APP_CLIENT")),
        ]:
            seen = []

            def case():
                host = run.Host("test", user_assigned=False)
                seen.append((run.APP_SERVICE_ENDPOINT, host.header, host.system_object, host.system_client))

            environment = settings | ({"IDENTITY_HEADER": "header"} if endpoint else {})
            with self.subTest(endpoint), patch.dict("os.environ", environment, clear=True), \
                    patch.multiple(run, Host=run.Host, PROGRAM=run.PROGRAM, run_child=run.run_child,
                                   APP_SERVICE_ENDPOINT=run.APP_SERVICE_ENDPOINT,
                                   call=lambda *_: (200, date, b""), TESTS=dict.fromkeys(cases.values(), case)), \
                    patch.object(run_azure, "ENDPOINT", endpoint):
                report = run_azure.report()
                self.assertEqual(
                    {case_id: "skipped" if case_id in run_azure.SKIPPED else "passed" for case_id in cases},
                    {each["id"]: each["outcome"] for each in report["cases"]})
                self.assertEqual([expected] * len(set(cases) - set(run_azure.SKIPPED)), seen)

    def test_a_refused_header_needs_no_request_log(self):
        for status, outcome in {403: "passed", 401: "failed"}.items():
            def child(*_, header):
                wrong = header.endswith("-wrong")
                sent = {"method": "GET", "path": "/msi/token", "status": status if wrong else 200, "query": ""}
                return {"ok": not wrong, "error": "JSONDecodeError", "token": None, "requests": [sent]}

            with self.subTest(status), \
                    patch.dict("os.environ", {"IDENTITY_HEADER": "header"}), \
                    patch.object(run_azure, "ENDPOINT", "http://app/msi/token"), \
                    patch.object(run_azure.AzureHost, "__init__", lambda host, *_, **__: vars(host).update(
                        header="header", system_object="", system_client="")), \
                    patch.object(run_azure.AzureHost, "validate", lambda *_: None), \
                    patch.multiple(run, Host=run_azure.AzureHost, APP_SERVICE_ENDPOINT="http://app/msi/token",
                                   run_child=run_azure.recording(child)):
                report = run_azure.run_case("case", "test_python_app_service_wrong_header")
                self.assertEqual((outcome, [f"GET {status}", "GET 200"][:2 if outcome == "passed" else 1]),
                                 (report["outcome"], report["responses"]), report["detail"])


if __name__ == "__main__":
    unittest.main()
