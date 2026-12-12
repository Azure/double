"""Plain-HTTP stand-in for the Azure requests that the client probes send.

The stand-in is a test fixture, not an emulator. It answers only the requests
that released clients send after they accept a plain-HTTP endpoint, and each
response follows a published source: a recorded Azure response, the Azure
REST API specifications, Microsoft Learn documentation, or the source of the
released client that reads it. The comment on each handler names its source.
Any request it doesn't model gets a 404 that says so, so a client release
that starts sending a new request fails its probe instead of passing against
an invented response.

Each request is written to standard output as one JSON line, so a run
records every destination a client reached and the headers that the sources
require.
"""

import base64
import json
import os
import sys
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

TENANT_ID = os.environ["PROBE_TENANT_ID"]
CLIENT_ID = os.environ["PROBE_CLIENT_ID"]
SUBSCRIPTION_ID = os.environ["PROBE_SUBSCRIPTION_ID"]
USER_ID = os.environ["PROBE_USER_ID"]
PORT = int(os.environ["PROBE_PORT"])

RESOURCE_GROUP = "stand-in-group"
TOKEN_LIFETIME = 3599

# Recorded from GET https://management.azure.com/metadata/endpoints?api-version=2022-09-01
# on 2026-12-12 with no credentials.
CLOUD_METADATA = json.loads((Path(__file__).parent / "cloud-metadata.json").read_text())

# Recorded from Azure Resource Manager on 2026-12-12 for a request without an
# Authorization header.
ARM_MISSING_TOKEN = {
    "error": {
        "code": "AuthenticationFailed",
        "message": "Authentication failed. The 'Authorization' header is missing.",
    }
}
ARM_MISSING_TOKEN_CHALLENGE = (
    'Bearer authorization_uri="https://login.windows.net/", error="invalid_token", '
    "error_description=\"The authentication failed because of missing 'Authorization' header.\""
)

# Recorded from Microsoft Graph on 2026-12-12 for a request without an
# Authorization header.
GRAPH_MISSING_TOKEN_CHALLENGE = (
    'Bearer realm="", authorization_uri="https://login.microsoftonline.com/common/oauth2/authorize", '
    'client_id="00000003-0000-0000-c000-000000000000"'
)


def encode_segment(value):
    raw = json.dumps(value, separators=(",", ":")).encode()
    return base64.urlsafe_b64encode(raw).rstrip(b"=").decode()


def access_token(resource, issued_at):
    """Builds a v1.0 access token in JWT form with a placeholder signature.

    The claims follow the Microsoft identity platform access token claims
    reference. The issuer has the v1.0 form that the Entra OpenID Connect
    metadata document reports. The key ID and signature are placeholders,
    because the stand-in holds no signing key. No probed client checks the
    signature. The Azure CLI decodes the token without verification and
    reads the tid claim (azure-cli 2.94.1, src/azure-cli-core/azure/cli/core/
    _profile.py lines 267-268).
    """
    header = {"typ": "JWT", "alg": "RS256", "kid": "stand-in"}
    claims = {
        "aud": resource,
        "iss": f"https://sts.windows.net/{TENANT_ID}/",
        "iat": issued_at,
        "nbf": issued_at,
        "exp": issued_at + TOKEN_LIFETIME,
        "appid": CLIENT_ID,
        "tid": TENANT_ID,
        "ver": "1.0",
    }
    return f"{encode_segment(header)}.{encode_segment(claims)}.c3RhbmQtaW4"


class StandIn(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        return

    def base(self):
        return f"http://{self.headers.get('Host', f'127.0.0.1:{PORT}')}"

    def read_form(self):
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length).decode() if length else ""
        return {key: values[0] for key, values in parse_qs(body).items()}

    def record(self, status):
        parts = urlsplit(self.path)
        line = {
            "method": self.command,
            "host": self.headers.get("Host"),
            "path": parts.path,
            "query": parts.query,
            "status": status,
            "authorization": "Authorization" in self.headers,
            "metadata_header": self.headers.get("Metadata"),
            "identity_header": "X-IDENTITY-HEADER" in self.headers,
        }
        print(json.dumps(line), flush=True)

    def send_body(self, status, body, content_type, extra_headers=None):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        for name, value in (extra_headers or {}).items():
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)
        self.record(status)

    def send_json(self, status, payload, content_type="application/json", extra_headers=None):
        body = json.dumps(payload, separators=(",", ":")).encode()
        self.send_body(status, body, content_type, extra_headers)

    def not_modeled(self):
        self.send_body(404, b"The stand-in does not model this request.\n", "text/plain; charset=utf-8")

    def do_GET(self):
        self.route("GET")

    def do_POST(self):
        self.route("POST")

    def route(self, method):
        parts = urlsplit(self.path)
        query = {key: values[0] for key, values in parse_qs(parts.query).items()}
        lowered = [segment.lower() for segment in parts.path.split("/") if segment]

        if method == "GET" and lowered == ["metadata", "endpoints"]:
            return self.cloud_metadata()
        if method == "GET" and lowered == ["metadata", "identity", "oauth2", "token"]:
            return self.imds_token(query)
        if method == "GET" and lowered == ["msi", "token"]:
            return self.app_service_token(query)
        if method == "POST" and lowered == ["msi", "cloudshell"]:
            return self.cloud_shell_token(self.read_form())
        if (
            method == "GET"
            and lowered == ["subscriptions", SUBSCRIPTION_ID.lower(), "resourcegroups", RESOURCE_GROUP]
            and "api-version" in query
        ):
            return self.resource_group()
        if method == "GET" and lowered == ["v1.0", "users", USER_ID.lower()]:
            return self.graph_user()
        return self.not_modeled()

    def cloud_metadata(self):
        """Cloud metadata document that the Azure CLI reads during "az cloud register".

        The body is the recorded Azure public cloud document with two values
        replaced by the stand-in address: authentication.loginEndpoint and
        resourceManager, which the CLI maps to its authority and Resource
        Manager endpoints (azure-cli 2.94.1, src/azure-cli-core/azure/cli/core/
        cloud.py lines 267 and 290). The CLI requests
        /metadata/endpoints?api-version=2022-09-01 (src/azure-cli/azure/cli/
        command_modules/cloud/custom.py lines 37-47).
        """
        document = json.loads(json.dumps(CLOUD_METADATA))
        document["authentication"]["loginEndpoint"] = self.base()
        document["resourceManager"] = f"{self.base()}/"
        self.send_json(200, document, "application/json; charset=utf-8")

    def imds_token(self, query):
        """Instance Metadata Service token response.

        Operation Identity_GetToken and the IdentityTokenResponse definition in
        azure-rest-api-specs specification/imds/data-plane/
        InstanceMetadataService/stable/2018-02-01/imds.json (lines 113 and
        533). The Metadata header is required and must be "true" (line 605).
        Field values follow the sample response in "How to use managed
        identities for Azure resources on an Azure VM to acquire an access
        token". client_id is returned only when the request specifies one.
        """
        if self.headers.get("Metadata") != "true" or "resource" not in query or "api-version" not in query:
            return self.not_modeled()
        issued_at = int(time.time())
        body = {
            "access_token": access_token(query["resource"], issued_at),
            "refresh_token": "",
            "expires_in": str(TOKEN_LIFETIME),
            "expires_on": str(issued_at + TOKEN_LIFETIME),
            "not_before": str(issued_at),
            "resource": query["resource"],
            "token_type": "Bearer",
        }
        if "client_id" in query:
            body["client_id"] = query["client_id"]
        self.send_json(200, body)

    def app_service_token(self, query):
        """App Service managed identity token response.

        "Managed identities for App Service and Azure Functions", REST endpoint
        reference and sample response: the request carries the
        X-IDENTITY-HEADER header and the resource and api-version parameters,
        and the response has access_token, expires_on, resource, token_type,
        and client_id.
        """
        if "X-IDENTITY-HEADER" not in self.headers or "resource" not in query or "api-version" not in query:
            return self.not_modeled()
        issued_at = int(time.time())
        self.send_json(
            200,
            {
                "access_token": access_token(query["resource"], issued_at),
                "expires_on": str(issued_at + TOKEN_LIFETIME),
                "resource": query["resource"],
                "token_type": "Bearer",
                "client_id": CLIENT_ID,
            },
        )

    def cloud_shell_token(self, form):
        """Azure Cloud Shell managed identity token response.

        No public document describes this endpoint. The request form comes
        from the released clients: a POST with the Metadata header and a
        resource form field (azure-identity 1.27.1, azure/identity/
        _credentials/cloud_shell.py lines 34-46; MSAL.NET 4.93.0,
        ManagedIdentity/CloudShellManagedIdentitySource.cs lines 77-84). The
        response reuses the Instance Metadata Service shape, which carries
        every field that both clients' parsers require.
        """
        if self.headers.get("Metadata") != "true" or "resource" not in form:
            return self.not_modeled()
        issued_at = int(time.time())
        self.send_json(
            200,
            {
                "access_token": access_token(form["resource"], issued_at),
                "refresh_token": "",
                "expires_in": str(TOKEN_LIFETIME),
                "expires_on": str(issued_at + TOKEN_LIFETIME),
                "not_before": str(issued_at),
                "resource": form["resource"],
                "token_type": "Bearer",
            },
        )

    def resource_group(self):
        """Azure Resource Manager resource group read.

        Without a token: the recorded Resource Manager 401 body and
        WWW-Authenticate header. With a token: operation ResourceGroups_Get
        and the ResourceGroup definition in azure-rest-api-specs
        specification/resources/resource-manager/Microsoft.Resources/
        resources/stable/2025-04-01/resources.json (lines 1062 and 3163),
        with values in the form of that folder's examples/
        CreateResourceGroup.json. The type value is the resource type that
        the operation path names.
        """
        if not self.headers.get("Authorization", "").startswith("Bearer "):
            return self.send_json(
                401,
                ARM_MISSING_TOKEN,
                "application/json; charset=utf-8",
                {"WWW-Authenticate": ARM_MISSING_TOKEN_CHALLENGE, "x-ms-failure-cause": "gateway"},
            )
        self.send_json(
            200,
            {
                "id": f"/subscriptions/{SUBSCRIPTION_ID}/resourceGroups/{RESOURCE_GROUP}",
                "name": RESOURCE_GROUP,
                "type": "Microsoft.Resources/resourceGroups",
                "location": "eastus",
                "properties": {"provisioningState": "Succeeded"},
            },
            "application/json; charset=utf-8",
        )

    def graph_user(self):
        """Microsoft Graph v1.0 user read.

        Without a token: the recorded Microsoft Graph 401 body and headers.
        Graph returns a new request-id, echoes a client-request-id header
        when the request has one, and otherwise reuses the request-id.
        With a token: the default property set from Example 1 of the
        "Get user" API reference, with the fixture user's id.
        """
        request_id = str(uuid.uuid4())
        client_request_id = self.headers.get("client-request-id") or request_id
        if not self.headers.get("Authorization", "").startswith("Bearer "):
            return self.send_json(
                401,
                {
                    "error": {
                        "code": "InvalidAuthenticationToken",
                        "message": "Access token is empty.",
                        "innerError": {
                            "date": time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime()),
                            "request-id": request_id,
                            "client-request-id": client_request_id,
                        },
                    }
                },
                extra_headers={
                    "request-id": request_id,
                    "client-request-id": client_request_id,
                    "WWW-Authenticate": GRAPH_MISSING_TOKEN_CHALLENGE,
                },
            )
        self.send_json(
            200,
            {
                "businessPhones": ["+1 425 555 0109"],
                "displayName": "Adele Vance",
                "givenName": "Adele",
                "jobTitle": "Retail Manager",
                "mail": "AdeleV@contoso.com",
                "mobilePhone": "+1 425 555 0109",
                "officeLocation": "18/2111",
                "preferredLanguage": "en-US",
                "surname": "Vance",
                "userPrincipalName": "AdeleV@contoso.com",
                "id": USER_ID,
            },
            extra_headers={"request-id": request_id, "client-request-id": client_request_id},
        )


def main():
    server = ThreadingHTTPServer(("127.0.0.1", PORT), StandIn)
    print(json.dumps({"ready": True, "port": PORT}), flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        sys.exit(0)


if __name__ == "__main__":
    main()
