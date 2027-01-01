"""Released-client acceptance tests for the managed identity endpoints, through azure-identity.

Each test reaches the product only through the released client (azure-identity
ManagedIdentityCredential.get_token), the documented token endpoints, the sign-in authority's
published metadata, and the management API. Every token request runs in a fresh child process with
only the settings its host would have, so each credential starts with an empty token cache. Tokens
never reach a log: a child writes its result to a file that only the parent reads.

azure-identity 1.27.1 hands IMDS and App Service requests to MSAL Python's ManagedIdentityClient
(msal 1.40.0), which calls the IMDS endpoint at http://169.254.169.254 without a probe when the
credential isn't in a chain.

Sources:
- IMDS token request and response:
  https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token
- App Service token request and response:
  https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference
- Access token claims (read here as the resource would, never by the client):
  https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens
- azure-identity 1.27.1 ManagedIdentityCredential:
  https://github.com/Azure/azure-sdk-for-python/blob/azure-identity_1.27.1/sdk/identity/azure-identity/azure/identity/_credentials/managed_identity.py
- MSAL Python 1.40.0 managed identity requests:
  https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/v1.40.0/msal/managed_identity.py
"""

from datetime import datetime, timezone
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from pathlib import Path

# The portal, at the port the acceptance check waits on. The product picks the authority's port
# when it starts, and each test reads it from the portal.
PORTAL = "http://localhost:7400"
APP_SERVICE_ENDPOINT = "http://169.254.169.254/MSI/token"
KEY_VAULT = "https://vault.azure.net"
MANAGEMENT = "https://management.azure.com"
KEY_VAULT_APP = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093"
MANAGEMENT_APP = "797f4846-ba00-4fd7-ba43-dac1f8f63013"

# Every setting that makes azure-identity choose another managed identity source or authority.
SOURCES = [
    "IDENTITY_ENDPOINT", "IDENTITY_HEADER", "IDENTITY_SERVER_THUMBPRINT", "IMDS_ENDPOINT",
    "MSI_ENDPOINT", "MSI_SECRET", "AZURE_POD_IDENTITY_AUTHORITY_HOST", "AZURE_CLIENT_ID",
    "AZURE_TENANT_ID", "AZURE_FEDERATED_TOKEN_FILE", "AZURE_AUTHORITY_HOST",
]

# Never a proxy.
HTTP = urllib.request.build_opener(urllib.request.ProxyHandler({}))

# The program that a token request's process runs.
PROGRAM = Path(__file__).resolve()


class AssertionFailure(Exception):
    pass


def check(condition, what):
    if not condition:
        raise AssertionFailure(what)


def synthetic_id(seed, test, label):
    """A GUID derived from the run's seed, so every value is synthetic and differs between runs."""
    digest = bytearray(hashlib.sha256(f"{seed}|{test}|{label}".encode()).digest()[:16])
    digest[6] = (digest[6] & 0x0F) | 0x40
    digest[8] = (digest[8] & 0x3F) | 0x80
    return str(uuid.UUID(bytes=bytes(digest)))


def call(method, url, body=None, headers=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, method=method, headers=dict(headers or {}))
    if data is not None:
        request.add_header("Content-Type", "application/json")
    try:
        with HTTP.open(request, timeout=30) as response:
            return response.status, dict(response.headers), response.read()
    except urllib.error.HTTPError as error:
        return error.code, dict(error.headers), error.read()


def authority():
    """The sign-in authority's address, which the cloud field of the portal's /api/status names."""
    status, _, body = call("GET", PORTAL + "/api/status")
    check(status == 200, f"/api/status answered {status}")
    address = (json.loads(body).get("cloud") or {}).get("authority")
    check(isinstance(address, str) and address.startswith("http://localhost:"),
          "/api/status names the authority's loopback address")
    return address


def stop_clock():
    """Stops the product's service time at this client's current UTC instant, to the millisecond, so
    the product issues and checks every token of the test at the instant the test chose. Returns
    that instant."""
    now = datetime.now(timezone.utc)
    instant = now.replace(microsecond=now.microsecond // 1000 * 1000)
    status, _, _ = call("POST", PORTAL + "/api/management/time/stop", {})
    check(status == 200, f"stopping the service time answered {status}")
    text = instant.strftime("%Y-%m-%dT%H:%M:%S.") + f"{instant.microsecond // 1000:03d}Z"
    status, _, body = call("PUT", PORTAL + "/api/management/time", {"instant": text})
    check(status == 200, f"setting the service time answered {status}")
    answer = json.loads(body)
    check(answer.get("mode") == "overriddenStopped"
          and datetime.fromisoformat(answer.get("instant", "")) == instant,
          "the service time is stopped at the test's instant")
    return instant


def replace(route, document, what):
    """Replaces a management document, sending If-Match with the current ETag when one exists."""
    status, headers, _ = call("GET", route)
    extra = {}
    etag = next((value for name, value in headers.items() if name.lower() == "etag"), None)
    if status == 200 and etag:
        extra["If-Match"] = etag
    status, _, _ = call("PUT", route, {"document": document}, extra)
    check(200 <= status < 300, f"{what} answered {status}")


class Host:
    """A tenant seeded through the management API, with identities assigned to the host."""

    def __init__(self, test, user_assigned, system_assigned=True):
        seed = str(uuid.uuid4())
        header = os.environ.get("IDENTITY_HEADER")
        check(bool(header), "the host sets IDENTITY_HEADER")
        self.header = header
        self.authority = authority()
        self.instant = stop_clock()
        self.tenant = synthetic_id(seed, test, "tenant")
        self.system_object = synthetic_id(seed, test, "system-object")
        self.system_client = synthetic_id(seed, test, "system-client")
        self.user_object = synthetic_id(seed, test, "user-object")
        self.user_client = synthetic_id(seed, test, "user-client")
        subscription = synthetic_id(seed, test, "subscription")
        principals = [
            {
                "id": self.system_object, "appId": self.system_client, "displayName": "vm-1",
                "servicePrincipalType": "ManagedIdentity",
                "alternativeNames": [
                    "isExplicit=False",
                    f"/subscriptions/{subscription}/resourceGroups/mi/providers/Microsoft.Compute/virtualMachines/vm-1",
                ],
            },
            {
                "id": self.user_object, "appId": self.user_client, "displayName": "identity-1",
                "servicePrincipalType": "ManagedIdentity",
                "alternativeNames": [
                    "isExplicit=True",
                    f"/subscriptions/{subscription}/resourceGroups/mi/providers/Microsoft.ManagedIdentity/userAssignedIdentities/identity-1",
                ],
            },
            {
                "id": synthetic_id(seed, test, "key-vault"), "appId": KEY_VAULT_APP,
                "displayName": "Azure Key Vault", "servicePrincipalNames": [KEY_VAULT, KEY_VAULT_APP],
            },
            {
                "id": synthetic_id(seed, test, "management"), "appId": MANAGEMENT_APP,
                "displayName": "Windows Azure Service Management API",
                "servicePrincipalNames": [MANAGEMENT + "/", "https://management.core.windows.net/", MANAGEMENT_APP],
            },
        ]
        document = {
            "organization": {
                "id": self.tenant, "displayName": "Synthetic managed identity tenant",
                "verifiedDomains": [{"name": "synthetic.example", "isDefault": True}],
            },
            "servicePrincipals": principals,
        }
        status, _, _ = call("POST", PORTAL + "/api/management/tenants", {"document": document})
        check(200 <= status < 300, f"tenant import answered {status}")
        replace(PORTAL + "/api/management/managed-identity/configuration", {
            "tenant": self.tenant,
            "systemAssigned": self.system_object if system_assigned else None,
            "userAssigned": [self.user_object] if user_assigned else [],
        }, "managed identity configuration")

    def check_no_token(self, result):
        """The client got no token because the IMDS endpoint answered 400."""
        check(not result["ok"], "the credential returned no token")
        check(result["error"] == "CredentialUnavailableError",
              f"the credential raised CredentialUnavailableError, not {result['error']}")
        refused = self.last_entry("/metadata/identity/oauth2/token")
        check(refused["status"] == 400, f"IMDS answered 400, not {refused['status']}")

    def last_entry(self, path):
        """The newest request-log entry for the managed identity listener at this path."""
        status, _, body = call("GET", PORTAL + "/api/management/requests?host=managedIdentity")
        check(status == 200, f"the request log answered {status}")
        entries = [entry for entry in json.loads(body) if entry.get("path") == path]
        check(entries, f"the request log has a managed identity request at {path}")
        return entries[-1]

    def check_keys_address(self, address):
        check(address.startswith(("http://localhost:", "http://127.0.0.1:")), "the signing keys are published on loopback")

    def check_answered_by(self, entry, name):
        check(entry["answeredBy"] == name, f"{name} answered the request")

    def audience(self, resource):
        """The audience of a token for the resource. A v1.0 token can have the resource or its application ID:
        https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference"""
        return resource

    def validate(self, token, object_id, client_id, resource):
        """Validates the token as the resource would: signature against the authority's published
        keys, issuer, audience and lifetime, then that it expires after the test's instant, then
        the identity claims. Reading the metadata over plain HTTP from a loopback authority is for this emulator only."""
        import jwt

        status, _, body = call("GET", f"{self.authority}/{self.tenant}/.well-known/openid-configuration")
        check(status == 200, f"the v1 metadata answered {status}")
        metadata = json.loads(body)
        issuer = metadata["issuer"]
        check(issuer == f"https://sts.windows.net/{self.tenant}/", "the v1 metadata names the tenant's sts.windows.net issuer")
        keys_uri = metadata["jwks_uri"]
        self.check_keys_address(keys_uri)
        status, _, body = call("GET", keys_uri)
        check(status == 200, f"the signing keys answered {status}")
        key_id = jwt.get_unverified_header(token).get("kid")
        keys = [key for key in json.loads(body)["keys"] if key.get("kid") == key_id]
        check(len(keys) == 1, "one published key matches the token's kid")
        key = jwt.PyJWK(keys[0], algorithm="RS256")
        try:
            claims = jwt.decode(
                token, key=key, algorithms=["RS256"], audience=self.audience(resource), issuer=issuer, leeway=300,
                options={"require": ["exp", "iat", "nbf", "iss", "aud"]},
            )
        except jwt.PyJWTError as error:
            raise AssertionFailure(f"the token validates ({type(error).__name__})") from None
        check(claims["exp"] > int(self.instant.timestamp()), "the token's exp is after the test's instant")
        check(claims.get("ver") == "1.0", "ver is 1.0")
        check(claims.get("tid") == self.tenant, "tid is the tenant")
        check(claims.get("oid") == object_id, "oid is the identity's service principal")
        check(claims.get("appid") == client_id, "appid is the identity's client ID")


def run_child(source, identity, scope, header=None):
    """Runs one token request in a fresh process with only the settings its host would have."""
    with tempfile.TemporaryDirectory() as folder:
        output = Path(folder) / "result.json"
        environment = {name: value for name, value in os.environ.items() if name not in SOURCES}
        if header is not None:
            environment["IDENTITY_ENDPOINT"] = APP_SERVICE_ENDPOINT
            environment["IDENTITY_HEADER"] = header
        try:
            finished = subprocess.run(
                [sys.executable, str(PROGRAM), "--acquire", identity, scope, str(output)],
                env=environment, capture_output=True, text=True, timeout=120, check=False,
            )
        except subprocess.TimeoutExpired:
            raise AssertionFailure(f"the {source} request timed out") from None
        print(f"  {source} {identity.split(':')[0]}: exit {finished.returncode} {finished.stdout.strip()}")
        if finished.stderr.strip():
            print("  " + finished.stderr.strip().replace("\n", "\n  "))
        check(output.is_file(), "the child wrote its result")
        return json.loads(output.read_text())


def acquire(identity, scope, output):
    """The child: one ManagedIdentityCredential.get_token call with this process's environment."""
    from azure.identity import ManagedIdentityCredential

    if identity == "system":
        credential = ManagedIdentityCredential()
    else:
        credential = ManagedIdentityCredential(client_id=identity[len("client:"):])
    try:
        token = credential.get_token(scope)
        check(token.expires_on > time.time(), "the token expires in the future")
        result = {"ok": True, "token": token.token, "error": None}
        print("token")
    except Exception as error:  # noqa: BLE001 - the parent asserts on the type name
        result = {"ok": False, "token": None, "error": type(error).__name__}
        print("no token: " + type(error).__name__)
    Path(output).write_text(json.dumps(result))
    return 0


def test_python_imds_system_assigned():
    """A system-assigned identity, through the fixed IMDS address."""
    host = Host("test_python_imds_system_assigned", user_assigned=False)
    result = run_child("imds", "system", KEY_VAULT + "/.default")
    check(result["ok"], f"the credential returned a token ({result['error']})")
    host.validate(result["token"], host.system_object, host.system_client, KEY_VAULT)
    entry = host.last_entry("/metadata/identity/oauth2/token")
    check(entry["method"] == "GET", "IMDS request method is GET")
    check(entry["status"] == 200, "IMDS answered 200")
    check("api-version=2018-02-01" in entry["query"], "IMDS request names api-version 2018-02-01")
    check("resource=" in entry["query"], "IMDS request names a resource")
    for selector in ("client_id=", "object_id=", "msi_res_id="):
        check(selector not in entry["query"], f"system-assigned request sends no {selector}")


def test_python_imds_user_assigned_client_id():
    """A user-assigned identity, selected by its client ID, through the fixed IMDS address."""
    host = Host("test_python_imds_user_assigned_client_id", user_assigned=True)
    result = run_child("imds", "client:" + host.user_client, KEY_VAULT + "/.default")
    check(result["ok"], f"the credential returned a token ({result['error']})")
    host.validate(result["token"], host.user_object, host.user_client, KEY_VAULT)
    entry = host.last_entry("/metadata/identity/oauth2/token")
    check(entry["method"] == "GET", "IMDS request method is GET")
    check(entry["status"] == 200, "IMDS answered 200")
    check("client_id=REDACTED" in entry["query"], "the request names the identity by client_id")
    check("api-version=2018-02-01" in entry["query"], "IMDS request names api-version 2018-02-01")


def test_python_imds_unmatched_client_id():
    """A client ID that names no identity assigned to the host gets no token."""
    host = Host("test_python_imds_unmatched_client_id", user_assigned=True)
    result = run_child("imds", "client:" + str(uuid.uuid4()), KEY_VAULT + "/.default")
    host.check_no_token(result)
    entry = host.last_entry("/metadata/identity/oauth2/token")
    check("client_id=REDACTED" in entry["query"], "the request names the identity by client_id")


def test_python_imds_without_assignment():
    """A host with no assigned identity gets no token."""
    host = Host("test_python_imds_without_assignment", user_assigned=False, system_assigned=False)
    result = run_child("imds", "system", KEY_VAULT + "/.default")
    host.check_no_token(result)


def test_python_app_service_system_assigned():
    """A system-assigned identity, through IDENTITY_ENDPOINT and X-IDENTITY-HEADER."""
    host = Host("test_python_app_service_system_assigned", user_assigned=False)
    result = run_child("app-service", "system", KEY_VAULT + "/.default", header=host.header)
    check(result["ok"], f"the credential returned a token ({result['error']})")
    host.validate(result["token"], host.system_object, host.system_client, KEY_VAULT)
    entry = host.last_entry(urllib.parse.urlsplit(APP_SERVICE_ENDPOINT).path)
    check(entry["method"] == "GET", "the App Service request method is GET")
    check(entry["status"] == 200, "the App Service endpoint answered 200")
    check("api-version=2019-08-01" in entry["query"], "the request names api-version 2019-08-01")


def test_python_app_service_wrong_header():
    """A request whose X-IDENTITY-HEADER isn't the host's IDENTITY_HEADER gets no token; the same
    credential with the host's value then gets one. App Service on Linux in West US 3 answered 403
    with an empty body, which msal 1.40.0 reads as JSON, and azure-identity 1.27.1 lets the
    JSONDecodeError through."""
    host = Host("test_python_app_service_wrong_header", user_assigned=False)
    wrong = run_child("app-service", "system", KEY_VAULT + "/.default", header=host.header + "-wrong")
    check(not wrong["ok"], "the credential returned no token")
    check(wrong["error"] == "JSONDecodeError", f"the credential raised JSONDecodeError, not {wrong['error']}")
    refused = host.last_entry(urllib.parse.urlsplit(APP_SERVICE_ENDPOINT).path)
    check(refused["status"] == 403, f"the endpoint answered 403, not {refused['status']}")
    host.check_answered_by(refused, "identity-header")
    right = run_child("app-service", "system", KEY_VAULT + "/.default", header=host.header)
    check(right["ok"], f"the same request with the host's IDENTITY_HEADER returned a token ({right['error']})")
    host.validate(right["token"], host.system_object, host.system_client, KEY_VAULT)


TESTS = {name: function for name, function in globals().items() if name.startswith("test_")}


def run_test(name):
    try:
        TESTS[name]()
    except Exception as error:  # noqa: BLE001 - report the type and assertion text only
        detail = f": {error}" if isinstance(error, AssertionFailure) else ""
        print(f"FAIL {name}: {type(error).__name__}{detail}")
        return 1
    print(f"PASS {name}")
    return 0


def main(arguments):
    if len(arguments) == 4 and arguments[0] == "--acquire":
        return acquire(*arguments[1:])
    if len(arguments) == 1 and arguments[0] == "--list":
        print("\n".join(TESTS))
        return 0
    if len(arguments) == 1 and arguments[0] in TESTS:
        return run_test(arguments[0])
    print("Name one test from --list.", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
