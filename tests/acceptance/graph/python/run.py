"""Released-client acceptance tests for Microsoft Graph, through the Microsoft Graph SDK for Python.

The product trusts a test issuer at `AUTHORITY`, as in the .NET Graph suite. Each test serves that
issuer, imports its own synthetic tenant through the management API, stops the service clock and
reads Microsoft Graph with msgraph-sdk, giving it a token the issuer signed. Both connections use
HTTPS with certificate validation. The tests don't sign in, so they say nothing about Azure Identity.

`run.py --results <path>` runs each case's named test in its own process. `run.py --test <name>`
runs one test.

The SDK gets an `httpx.AsyncClient` with the local base URL and root, and an authentication
provider that supplies the token to `localhost` only.

Sources:
- msgraph-sdk 1.68.0 client construction:
  https://github.com/microsoftgraph/msgraph-sdk-python/blob/v1.68.0/msgraph/graph_service_client.py
"""

import argparse
import asyncio
from contextlib import contextmanager
from datetime import datetime, timezone
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import ssl
import sys
import threading
from urllib.parse import urlsplit
import urllib.request
import uuid

# The issuer the product's `AZURE_DOUBLE_GRAPH_AUTHORITY` names.
AUTHORITY = "https://localhost:8444"
GRAPH = "https://localhost:8443"
# The portal, where the management API listens.
MANAGEMENT = "http://127.0.0.1:8080/api/management/"
# The instant each test stops the service clock at, so its token is current on any host.
NOW = 1800000000


def check(condition, what):
    if not condition:
        raise AssertionError(what)


class Tenant:
    """A synthetic tenant whose values come from the run's seed and the test's name."""

    graph = GRAPH

    def __init__(self, seed, test):
        self.seed = f"{seed}|{test}"
        self.id = self.guid("tenant")
        self.groups = {self.guid(f"group-{index}"): f"group-{index}" for index in range(3)}

    def guid(self, label):
        digest = hashlib.sha256(f"{self.seed}|{label}".encode()).digest()[:16]
        return str(uuid.UUID(bytes=digest, version=4))

    def document(self):
        domain = f"{self.id[:8]}.example.test"
        return {
            "organization": {
                "id": self.id, "displayName": "Synthetic Tenant",
                "verifiedDomains": [{"name": domain, "isDefault": True, "isInitial": True, "type": "Managed"}],
            },
            "groups": [{
                "id": identifier, "displayName": name, "groupTypes": [], "mailEnabled": False,
                "mailNickname": name, "securityEnabled": True,
            } for identifier, name in self.groups.items()],
        }

    def check_error_date(self, date, headers):
        """The service clock is stopped, so an error has exactly that time."""
        check(date == datetime.fromtimestamp(NOW, timezone.utc), f"date {date}")

    def load(self):
        instant = datetime.fromtimestamp(NOW, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        management("POST", "time/stop", {})
        management("PUT", "time", {"instant": instant})
        management("POST", "tenants", {"document": self.document()})


def management(method, path, body):
    request = urllib.request.Request(
        MANAGEMENT + path, data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"}, method=method)
    # Loopback only: never a proxy.
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(request, timeout=10) as response:
        check(response.status == 200, f"{method} {path} answered {response.status}")


@contextmanager
def issuer(tenant, certificates):
    """Serves the test tenant's discovery document and signing key, and yields a token signed with it."""
    import jwt
    from cryptography.hazmat.primitives.asymmetric import rsa

    signing = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    kid = secrets.token_hex(16)
    jwk = json.loads(jwt.algorithms.RSAAlgorithm.to_jwk(signing.public_key()))
    authority = f"{AUTHORITY}/{tenant.id}"
    documents = {
        f"/{tenant.id}/v2.0/.well-known/openid-configuration": {
            "issuer": f"{authority}/v2.0", "jwks_uri": f"{authority}/discovery/v2.0/keys"},
        f"/{tenant.id}/discovery/v2.0/keys": {
            "keys": [{**jwk, "kid": kid, "use": "sig", "alg": "RS256"}]},
    }

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            document = documents.get(self.path)
            body = json.dumps(document).encode()
            self.send_response(200 if document else 404)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *arguments):
            pass

    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(certificates / "leaf.pem", certificates / "key.pem")
    server = ThreadingHTTPServer(("127.0.0.1", int(AUTHORITY.rsplit(":", 1)[1])), Handler)
    server.socket = context.wrap_socket(server.socket, server_side=True)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    claims = {
        "tid": tenant.id, "oid": tenant.guid("principal"), "azp": tenant.guid("client"),
        "ver": "2.0", "iss": f"{authority}/v2.0", "aud": "https://graph.microsoft.com",
        "nbf": NOW - 60, "exp": NOW + 3600, "roles": ["User.Read.All", "GroupMember.Read.All"],
    }
    try:
        yield jwt.encode(claims, signing, algorithm="RS256", headers={"kid": kid})
    finally:
        server.shutdown()
        server.server_close()


def graph_client(token, http, graph):
    from kiota_abstractions.authentication import (
        AccessTokenProvider, AllowedHostsValidator, BaseBearerTokenAuthenticationProvider)
    from msgraph import GraphRequestAdapter, GraphServiceClient
    from msgraph.graph_request_adapter import options
    from msgraph_core import GraphClientFactory

    class TestToken(AccessTokenProvider):
        async def get_authorization_token(self, uri, additional_authentication_context={}):
            return token if self.get_allowed_hosts_validator().is_url_host_valid(uri) else ""

        def get_allowed_hosts_validator(self):
            return AllowedHostsValidator([urlsplit(graph).hostname])

    provider = BaseBearerTokenAuthenticationProvider(TestToken())
    # The SDK's own middleware, including its retries, stays on the client that carries the root.
    http = GraphClientFactory.create_with_default_middleware(client=http, options=options)
    return GraphServiceClient(request_adapter=GraphRequestAdapter(provider, http))


def groups_query(**parameters):
    from kiota_abstractions.base_request_configuration import RequestConfiguration
    from msgraph.generated.groups.groups_request_builder import GroupsRequestBuilder

    return RequestConfiguration(
        query_parameters=GroupsRequestBuilder.GroupsRequestBuilderGetQueryParameters(**parameters))


async def test_list_groups(client, tenant):
    page = await client.groups.get(request_configuration=groups_query(select=["id", "displayName"]))
    found = {group.id: group.display_name for group in page.value}
    check(len(page.value) == len(tenant.groups) and found == tenant.groups, f"groups differ: {found}")
    check(page.odata_next_link is None, "one page holds every group")


async def test_follow_group_continuation(client, tenant):
    named = " or ".join(f"displayName eq '{name}'" for name in tenant.groups.values())
    page = await client.groups.get(request_configuration=groups_query(filter=named, top=2))
    link = page.odata_next_link
    check(len(page.value) == 2 and link, "the first page holds 2 groups and a continuation link")
    check(link.startswith(f"{tenant.graph}/"), f"continuation leaves Microsoft Graph: {link.split('?')[0]}")
    last = await client.groups.with_url(link).get()
    check(len(last.value) == 1 and last.odata_next_link is None, "the last page holds 1 group and no link")
    found = {group.id for group in page.value + last.value}
    check(found == set(tenant.groups), "the pages don't hold each group once")


async def test_read_missing_user(client, tenant):
    from kiota_abstractions.base_request_configuration import RequestConfiguration
    from msgraph.generated.models.o_data_errors.o_data_error import ODataError

    absent, sent = tenant.guid("absent"), tenant.guid("client-request")
    configuration = RequestConfiguration()
    configuration.headers.add("client-request-id", sent)
    try:
        await client.users.by_user_id(absent).get(request_configuration=configuration)
    except ODataError as raised:
        check(raised.response_status_code == 404, f"status {raised.response_status_code}")
        content_type = (raised.response_headers or {}).get("content-type", "")
        check("application/json" in content_type, f"response headers {raised.response_headers}")
        check(raised.error.code == "Request_ResourceNotFound", f"code {raised.error.code}")
        check(raised.error.message == f"Resource '{absent}' does not exist or one of its queried "
              "reference-property objects are not present.", f"message {raised.error.message}")
        inner = raised.error.inner_error
        check(inner.request_id, "no request-id")
        check(inner.client_request_id == sent, f"client-request-id {inner.client_request_id}")
        tenant.check_error_date(inner.date, raised.response_headers)
        return
    raise AssertionError("reading an absent user succeeded")


async def run(name):
    import httpx

    seed, root = os.environ["GRAPH_SEED"], os.environ["GRAPH_PRODUCT_ROOT"]
    certificates = Path(os.environ["GRAPH_CERTIFICATES"])
    tenant = Tenant(seed, name)
    tenant.load()
    with issuer(tenant, certificates) as token:
        async with httpx.AsyncClient(
                base_url=f"{GRAPH}/v1.0", verify=ssl.create_default_context(cafile=root), trust_env=False) as http:
            await globals()[name](graph_client(token, http, tenant.graph), tenant)


def judge(case, runs):
    failures = [f"{run.method}: " + ("timed out" if run.code is None else run.stderr.strip()[-600:])
                for run in runs if run.code != 0]
    detail = "; ".join(failures) or "The released client's assertions passed"
    return failures, detail


def main():
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--test")
    mode.add_argument("--results")
    arguments = parser.parse_args()
    if arguments.test:
        asyncio.run(run(arguments.test))
        return 0
    from suite_runner import run_suite

    return run_suite(
        Path(__file__).resolve().parent, arguments.results, "run.py",
        lambda method: [sys.executable, __file__, "--test", method], judge, timeout=60)


if __name__ == "__main__":
    sys.exit(main())
