"""Return a sign-in refusal to released MSAL for Python through the app's redirect URI.

RFC 6749 section 4.1.2.1 says that once the client and its redirect URI are valid, the
authorization server informs the client of a refusal by adding error, error_description and state
to that redirect URI. MSAL for Python's acquire_token_by_auth_code_flow compares the state with the
flow's and returns the error and its description from that auth response, without a token request.

The entra acceptance suite runs it in a container with only the loopback interface. It starts
Azure Double with an HTTPS authority and imports a tenant whose only delegated grant lets the
client read a synthetic API. With an unmodified MSAL ConfidentialClientApplication:

- initiate_auth_code_flow asks for the API's write permission, once in the default response mode
  and once with response_mode="form_post"; the script plays the browser, posting the member's name
  and password to the authorization address MSAL built, and passes MSAL the callback's query or
  the fields of the form the page posts;
- acquire_token_by_auth_code_flow returns unsupported_operation with Azure Double's description
  each time, and Azure Double receives no token request;
- the same steps for the read permission redeem a code, so the refusals were about the grant.
"""

import json
from html.parser import HTMLParser
from pathlib import Path
import secrets
import sys
from urllib.parse import parse_qsl
import uuid

import msal
import requests

sys.path.append(str(Path(__file__).resolve().parents[1] / "arm"))
from locations_product import Product  # noqa: E402

TENANT = str(uuid.uuid4())
CLIENT = str(uuid.uuid4())
CLIENT_PRINCIPAL = str(uuid.uuid4())
API_PRINCIPAL = str(uuid.uuid4())
CALLBACK = "http://127.0.0.1:5381/callback"
NO_GRANT = "The delegated grant is not imported. Import consent for this resource."


def tenant(secret, password):
    return {
        "organization": {
            "id": TENANT,
            "displayName": "Fabrikam",
            "verifiedDomains": [{"name": "fabrikam.example", "isDefault": True, "isInitial": True, "type": "Managed"}],
        },
        "users": [{
            "id": str(uuid.uuid4()), "accountEnabled": True, "userType": "Member",
            "displayName": "Synthetic Member", "userPrincipalName": "member@fabrikam.example",
            "passwordProfile": {"password": password},
        }],
        "applications": [{
            "id": str(uuid.uuid4()), "appId": CLIENT, "displayName": "Refusal Reader",
            "web": {"redirectUris": [CALLBACK]},
            "passwordCredentials": [{"keyId": str(uuid.uuid4()), "displayName": "test", "secretText": secret}],
        }],
        "servicePrincipals": [
            {"id": CLIENT_PRINCIPAL, "appId": CLIENT, "displayName": "Refusal Reader"},
            {"id": API_PRINCIPAL, "appId": str(uuid.uuid4()), "displayName": "Synthetic API",
             "servicePrincipalNames": ["api://synthetic"]},
        ],
        "oauth2PermissionGrants": [{
            "id": "read-consent", "clientId": CLIENT_PRINCIPAL, "resourceId": API_PRINCIPAL,
            "consentType": "AllPrincipals", "scope": "read",
        }],
    }


class Form(HTMLParser):
    """Reads the action of a page's form and the names and values of its hidden inputs."""

    def __init__(self):
        super().__init__()
        self.action, self.fields = None, {}

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "form":
            self.action = attrs.get("action")
        elif tag == "input" and attrs.get("type") == "hidden":
            self.fields[attrs["name"]] = attrs["value"]


def browse(flow, root, password, mode):
    """Signs the member in at the address MSAL built and returns what the callback receives."""
    signed_in = requests.post(
        flow["auth_uri"], data={"username": "member@fabrikam.example", "password": password},
        verify=root, allow_redirects=False, timeout=10)
    print(f"{mode}: authorize answered {signed_in.status_code}")
    if mode == "form_post":
        assert signed_in.status_code == 200, signed_in.text
        page = Form()
        page.feed(signed_in.text)
        assert page.action == CALLBACK, page.action
        return page.fields
    assert signed_in.status_code == 302, signed_in.text
    target, _, query = signed_in.headers["Location"].partition("?")
    assert target == CALLBACK, signed_in.headers["Location"]
    return dict(parse_qsl(query))


def token_requests(product):
    entries = product.manage("GET", "requests?host=authority")
    return [e["status"] for e in entries if e["path"] == f"/{TENANT}/oauth2/v2.0/token"]


def check(product, secret, password):
    root = str(product.root)
    origin = product.endpoints["authority"].removesuffix("/")
    app = msal.ConfidentialClientApplication(
        CLIENT, client_credential=secret, authority=f"{origin}/{TENANT}", verify=root,
        instance_discovery=f"{origin}/common/discovery/instance")
    for mode, options in [("query", {}), ("form_post", {"response_mode": "form_post"})]:
        flow = app.initiate_auth_code_flow(["api://synthetic/write"], redirect_uri=CALLBACK, **options)
        response = browse(flow, root, password, mode)
        assert set(response) == {"error", "error_description", "state"}, sorted(response)
        result = app.acquire_token_by_auth_code_flow(flow, response)
        print(f"{mode}: acquire_token_by_auth_code_flow returned {result.get('error')}")
        assert "access_token" not in result, sorted(result)
        assert (result.get("error"), result.get("error_description")) == ("unsupported_operation", NO_GRANT), result
    assert token_requests(product) == [], token_requests(product)

    flow = app.initiate_auth_code_flow(["api://synthetic/read"], redirect_uri=CALLBACK)
    redeemed = app.acquire_token_by_auth_code_flow(flow, browse(flow, root, password, "query"))
    assert "access_token" in redeemed, {k: v for k, v in redeemed.items() if "token" not in k}
    assert token_requests(product) == [200], token_requests(product)
    print("granted: token endpoint answered 200")


def authorize_error():
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    assert msal.__version__ == "1.40.0", msal.__version__
    secret, password = secrets.token_urlsafe(24), secrets.token_urlsafe(24)
    with Product() as product:
        product.manage("POST", "tenants", {"document": tenant(secret, password)})
        check(product, secret, password)
    print("MSAL for Python", msal.__version__, "read the refusal Azure Double returned to the redirect URI.")


if __name__ == "__main__":
    authorize_error()
