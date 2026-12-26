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


if __name__ == "__main__":
    unittest.main()
