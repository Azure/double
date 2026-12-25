"""Runs the cases of run.py against Microsoft Graph. Only the setup differs.

`cargo xtask acceptance-suite graph/python --azure` creates the groups and the application before
this starts, and deletes them afterward.
"""

import argparse
import asyncio
from datetime import datetime, timedelta, timezone
from email.utils import parsedate_to_datetime
from importlib.metadata import version
import json
import os
from pathlib import Path
import re
import sys
import time
import uuid

import httpx
from msgraph.generated.models.o_data_errors.o_data_error import ODataError

import run

GRAPH = "https://graph.microsoft.com"
RUNS = {
    "python-follow-group-continuation": "test_follow_group_continuation",
    "python-read-missing-user-error": "test_read_missing_user",
}
SKIPS = {
    "python-list-groups": "The case lists the whole directory, which has objects that aren't the run's.",
}
READY_ROUNDS = 5
READY_SECONDS = 600
CASE_SECONDS = 90


class AzureTenant:
    """Three groups that the run created, in place of a synthetic tenant."""

    graph = GRAPH

    def __init__(self, directory):
        self.groups = {group["id"]: group["name"] for group in directory["groups"][:3]}
        self.guids = {}

    def guid(self, label):
        return self.guids.setdefault(label, str(uuid.uuid4()))

    def check_error_date(self, date, headers):
        """Azure's clock runs, so an error has about the time of its response."""
        run.check(date, "no date")
        # Microsoft Graph gives this time in UTC without saying so.
        date = date if date.tzinfo else date.replace(tzinfo=timezone.utc)
        answered = parsedate_to_datetime(headers["date"])
        run.check(abs(date - answered) <= timedelta(minutes=1), f"date {date}, response {answered}")


class Record(httpx.AsyncHTTPTransport):
    """Records each answer that Microsoft Graph gives the client, also one that the client retries."""

    def __init__(self):
        super().__init__()
        self.answers = []

    async def handle_async_request(self, request):
        response = await super().handle_async_request(request)
        self.answers.append(
            f"{request.method} {response.status_code} {error_code(await response.aread()) or ''}".rstrip())
        return response


def error_code(body):
    try:
        return json.loads(body)["error"]["code"]
    except (ValueError, KeyError, TypeError):
        return None


class NotReady(Exception):
    """The new directory objects or permissions don't show everywhere yet."""


async def request_token(http, directory):
    reader = directory["reader"]
    response = await http.post(
        f"https://login.microsoftonline.com/{directory['tenant']}/oauth2/v2.0/token",
        data={"grant_type": "client_credentials", "client_id": reader["client"],
              "client_secret": reader["secret"], "scope": f"{GRAPH}/.default"})
    if response.status_code != 200:
        raise NotReady(f"a token request got status {response.status_code}")
    return response.json()["access_token"]


async def find_groups(http, tenant, token):
    """Finds each group by its name, and returns Microsoft Graph's time."""
    for identifier, name in tenant.groups.items():
        response = await http.get(
            f"{GRAPH}/v1.0/groups", params={"$filter": f"displayName eq '{name}'"},
            headers={"Authorization": f"Bearer {token}"})
        if response.status_code != 200:
            raise NotReady(f"a request for a group got status {response.status_code}")
        if [group["id"] for group in response.json()["value"]] != [identifier]:
            raise NotReady("Microsoft Graph didn't find a group")
    return parsedate_to_datetime(response.headers["date"])


async def wait_for_groups(directory, tenant):
    """Waits until several rounds in a row find every group. A token holds the permissions of its
    time, so each round asks for a new one. Returns the last round's token and time."""
    waited, rounds = time.monotonic(), 0
    async with httpx.AsyncClient(timeout=30, trust_env=False) as http:
        while True:
            try:
                token = await request_token(http, directory)
                started = await find_groups(http, tenant, token)
                rounds += 1
                if rounds == READY_ROUNDS:
                    return token, started
                problem = f"{rounds} of {READY_ROUNDS} rounds found everything"
            except (NotReady, httpx.TransportError) as error:
                rounds = 0
                problem = str(error) if isinstance(error, NotReady) else type(error).__name__
            if time.monotonic() - waited > READY_SECONDS:
                raise SystemExit(f"The new groups weren't ready in 10 minutes: {problem}.")
            print(f"Waiting for the new groups: {problem}.", file=sys.stderr)
            await asyncio.sleep(5)


def problem_of(error):
    """The detail is for people to share, so it holds no ID of the tenant or of anything in it."""
    if isinstance(error, ODataError):
        code = error.error.code if error.error else None
        return f"Unexpected SDK status {error.response_status_code}, code {code}."
    if isinstance(error, AssertionError):
        return re.sub(r"[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}", "<id>", str(error))
    return type(error).__name__


async def run_case(identifier, method, tenant, token):
    record, problem = Record(), None
    async with httpx.AsyncClient(
            base_url=f"{GRAPH}/v1.0", transport=record, timeout=30, trust_env=False) as http:
        try:
            client = run.graph_client(token, http, GRAPH)
            await asyncio.wait_for(getattr(run, method)(client, tenant), CASE_SECONDS)
        except Exception as error:
            problem = problem_of(error)
    return {
        "id": identifier,
        "outcome": "failed" if problem else "passed",
        "detail": problem or "The released client matched the expected result.",
        "tests": [f"tests/acceptance/graph/python/run.py::{method}"],
        "responses": record.answers,
    }


async def report():
    value = os.environ.get("GRAPH_AZURE_DIRECTORY")
    if not value:
        raise SystemExit("Set GRAPH_AZURE_DIRECTORY.")
    directory = json.loads(value)
    tenant = AzureTenant(directory)
    token, started = await wait_for_groups(directory, tenant)
    cases = [await run_case(identifier, method, tenant, token) for identifier, method in RUNS.items()]
    cases += [{"id": identifier, "outcome": "skipped", "detail": reason, "tests": [], "responses": []}
              for identifier, reason in SKIPS.items()]
    return {
        "started": started.isoformat(),
        "versions": {name: version(name) for name in ["msgraph-sdk", "microsoft-kiota-http"]},
        "cases": cases,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--results", required=True)
    results = Path(parser.parse_args().results)
    results.write_text(json.dumps(asyncio.run(report())), encoding="utf-8")


if __name__ == "__main__":
    main()
