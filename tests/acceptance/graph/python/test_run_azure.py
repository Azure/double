"""Verify what the report of a case on Azure holds, without a tenant."""

import asyncio
from datetime import datetime, timedelta, timezone
from email.utils import format_datetime
import json
import unittest
from unittest.mock import patch

import httpx

import run_azure

DIRECTORY = {"groups": [{"id": f"id-{index}", "name": f"group {index}"} for index in range(4)]}
NOW = datetime(2030, 1, 1, tzinfo=timezone.utc)


def error(status, code, message="", inner=None, date=NOW):
    headers = {"content-type": "application/json", "date": format_datetime(date, usegmt=True)}
    return httpx.Response(status, headers=headers, json={"error": {"code": code, "message": message, "innerError": inner or {}}})


class AzureReportTests(unittest.TestCase):
    def run_case(self, method, answer):
        """Runs a case whose requests `answer` answers."""
        async def send(transport, request):
            return answer(request)

        with patch.object(httpx.AsyncHTTPTransport, "handle_async_request", send):
            return asyncio.run(run_azure.run_case(
                "case", method, run_azure.AzureTenant(DIRECTORY), "token"))

    def missing_user(self, date):
        def answer(request):
            absent = request.url.path.rsplit("/", 1)[1]
            return error(404, "Request_ResourceNotFound",
                         f"Resource '{absent}' does not exist or one of its queried reference-property "
                         "objects are not present.",
                         {"request-id": "request", "client-request-id": request.headers["client-request-id"],
                          "date": date.strftime("%Y-%m-%dT%H:%M:%S")})
        return self.run_case("test_read_missing_user", answer)

    def test_a_case_that_matches_passes(self):
        report = self.missing_user(NOW + timedelta(seconds=5))

        self.assertEqual(("passed", ["GET 404 Request_ResourceNotFound"]), (report["outcome"], report["responses"]))

    def test_an_error_from_another_time_fails(self):
        self.assertEqual("failed", self.missing_user(NOW + timedelta(hours=1))["outcome"])

    def test_an_unexpected_status_is_reported_without_its_message(self):
        for method, detail in {
            "test_follow_group_continuation": "Unexpected SDK status 403, code Denied.",
            "test_read_missing_user": "status 403",
        }.items():
            with self.subTest(method):
                report = self.run_case(method, lambda request: error(403, "Denied", "private"))

                self.assertEqual(("failed", detail), (report["outcome"], report["detail"]))
                self.assertNotIn("private", json.dumps(report))

    def test_every_page_is_in_the_report(self):
        def answer(request):
            self.assertEqual("Bearer token", request.headers["authorization"])
            if "skiptoken" in str(request.url):
                return httpx.Response(200, json={"value": [{"id": "id-2"}]})
            self.assertEqual("displayName eq 'group 0' or displayName eq 'group 1' or displayName eq 'group 2'",
                             request.url.params["$filter"])
            return httpx.Response(200, json={
                "value": [{"id": "id-0"}, {"id": "id-1"}],
                "@odata.nextLink": "https://graph.microsoft.com/v1.0/groups?$skiptoken=next"})

        report = self.run_case("test_follow_group_continuation", answer)

        self.assertEqual(("passed", ["GET 200", "GET 200"]), (report["outcome"], report["responses"]), report["detail"])

    def test_a_failure_holds_no_id(self):
        problem = run_azure.problem_of(AssertionError("groups differ: 11111111-2222-3333-4444-555555555555"))

        self.assertEqual("groups differ: <id>", problem)


if __name__ == "__main__":
    unittest.main()
