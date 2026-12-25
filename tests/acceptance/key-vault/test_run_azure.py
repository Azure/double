"""Verify what the report of a Python case on Azure holds, without a vault."""

import json
import os
import unittest
from unittest.mock import Mock, patch

from azure.core.pipeline.transport import HttpRequest, RequestsTransport

import run_azure

SETTINGS = {
    "KEY_VAULT_ENDPOINT": "https://synthetic.vault.azure.net/",
    "KEY_VAULT_AZURE_TENANT": "tenant",
    "KEY_VAULT_AZURE_CLIENT": "client",
    "KEY_VAULT_AZURE_SECRET": "secret",
}


def answer(status, body):
    return Mock(status_code=status, headers={}, body=lambda: body.encode(), text=lambda: body)


class AzureAnswerTests(unittest.TestCase):
    def send(self, method, *answers):
        """The status the client gets, the answers in the report, and how many requests were sent."""
        observer = run_azure.ObserveAzure()
        self.addCleanup(observer.close)
        with patch.object(RequestsTransport, "send", side_effect=answers) as sent:
            response = observer.send(HttpRequest(method, "https://synthetic.vault.azure.net/secrets/a"))
        self.assertEqual(1, len(observer.calls))
        return response.status_code, observer.answers, sent.call_count

    def test_a_conflict_is_reported(self):
        conflict = json.dumps({"error": {"code": "Conflict"}})
        self.assertEqual((409, ["PUT 409 Conflict"], 1), self.send(
            "PUT", answer(409, conflict), answer(200, "{}")))

    def test_an_answer_that_is_not_json_is_reported(self):
        self.assertEqual((502, ["GET 502"], 1), self.send("GET", answer(502, "<html></html>")))


class AzureReportTests(unittest.TestCase):
    def run_case(self, empty_vault):
        def case(test):
            test.observer.answers.append("GET 200")

        with (patch.dict(os.environ, SETTINGS),
              patch.object(run_azure.AzureCases, "empty_vault", empty_vault),
              patch.object(run_azure.AzureCases, "test_synthetic", case, create=True)):
            return run_azure.run_case("synthetic", "test_synthetic")

    def test_setup_answers_are_left_out(self):
        report = self.run_case(lambda test: test.observer.answers.append("DELETE 200"))

        self.assertEqual("passed", report["outcome"])
        self.assertEqual(["GET 200"], report["responses"])

    def test_failed_setup_reports_no_answers(self):
        def empty_vault(test):
            test.observer.answers.append("DELETE 500")
            raise AssertionError("https://synthetic.vault.azure.net/ has secrets")

        report = self.run_case(empty_vault)

        self.assertEqual("failed", report["outcome"])
        self.assertEqual("https://<vault>/ has secrets", report["detail"])
        self.assertEqual([], report["responses"])


if __name__ == "__main__":
    unittest.main()
