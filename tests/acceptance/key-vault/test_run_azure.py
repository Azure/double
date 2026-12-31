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


class ExchangeTests(unittest.TestCase):
    def setUp(self):
        self.addCleanup(run_azure.EXCHANGES.__init__)
        run_azure.EXCHANGES.record_vault("https://synthetic.vault.azure.net/", "tenant")

    def send(self, url, body=None):
        observer = run_azure.ObserveAzure()
        self.addCleanup(observer.close)
        request = HttpRequest("PUT", url, headers={"Authorization": "Bearer token"})
        if body is not None:
            request.set_json_body(body)
        answer = Mock(status_code=200, headers={"Content-Type": "application/json"},
                      body=lambda: b'{"value":"a"}', text=lambda: '{"value":"a"}')
        with patch.object(RequestsTransport, "send", return_value=answer):
            observer.send(request)

    def test_an_exchange_with_the_vault_is_recorded_without_the_authorization_value(self):
        self.send("https://synthetic.vault.azure.net/secrets/a?api-version=7.5", {"value": "a"})

        (exchange,) = run_azure.EXCHANGES.exchanges
        asked, answer = exchange["request"], exchange["response"]
        self.assertEqual("", asked.pop("headers")["Authorization"])
        self.assertEqual({
            "length": 14, "body": '{"value": "a"}', "method": "PUT", "target": "/secrets/a?api-version=7.5",
        }, asked)
        self.assertEqual({
            "headers": {"Content-Type": "application/json"}, "length": 13, "body": '{"value":"a"}', "status": 200,
        }, answer)
        self.assertEqual({
            "{endpoint}": "https://synthetic.vault.azure.net", "{vault}": "synthetic.vault.azure.net",
            "{tenant}": "tenant",
        }, run_azure.EXCHANGES.replacements)

    def test_an_exchange_with_another_host_is_not_recorded(self):
        self.send("https://login.microsoftonline.com/tenant/oauth2/v2.0/token")

        self.assertEqual([], run_azure.EXCHANGES.exchanges)

    def test_a_body_that_is_not_text_is_recorded_by_its_digest(self):
        message = run_azure.EXCHANGES.message({}, b"\xff\xfe")

        self.assertEqual({
            "headers": {}, "length": 2, "body": None,
            "digest": "B3D510EF04275CA8E698E5B3CBB0ECE3949EF9252F0CDC839E9EE347409A2209",
        }, message)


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
