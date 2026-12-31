"""Request voluntary ID token claims with released MSAL for Python, with authority validation on.

OpenID Connect Core section 5.5.1 calls a claim requested with {"essential":false} voluntary. MSAL
for Node.js asks for three such claims on every request with a claims parameter. MSAL for Node.js
can't validate Azure Double's authority, so this script has MSAL for Python ask for the same claims
through its claims_challenge argument. With client_capabilities, MSAL adds the access_token member
and sends the same claims parameter. With instance_discovery set to the authority's discovery
address, MSAL asks Azure Double about the authority and keeps authority validation on.

The entra acceptance suite runs it in a container with only the loopback interface. It starts
Azure Double with an HTTPS authority, then, with an unmodified MSAL ConfidentialClientApplication:

- acquire_token_for_client with the voluntary claims gets a token;
- initiate_auth_code_flow with the voluntary claims builds an address whose claims parameter holds
  them; the script plays the browser, and acquire_token_by_auth_code_flow redeems the code;
- initiate_auth_code_flow with an essential ID token claim returns unsupported_operation to the
  callback, so Azure Double reads the claims MSAL sends.
"""

import json
from pathlib import Path
import secrets
import sys
from urllib.parse import parse_qs, urlsplit

import msal
import requests

sys.path.append(str(Path(__file__).resolve().parents[1] / "arm"))
from locations_product import Product  # noqa: E402
from authorize_error import CALLBACK, CLIENT, TENANT, browse, tenant, token_requests  # noqa: E402

VOLUNTARY = {"id_token": {
    claim: {"essential": False} for claim in ("signin_state", "login_hint", "tenant_region_sub_scope")
}}
ESSENTIAL = {"id_token": {"acr": {"essential": True}}}
CAPABILITIES = {"access_token": {"xms_cc": {"values": ["cp1"]}}}


def check(product, secret, password):
    root = str(product.root)
    origin = product.endpoints["authority"].removesuffix("/")
    app = msal.ConfidentialClientApplication(
        CLIENT, client_credential=secret, authority=f"{origin}/{TENANT}", verify=root,
        instance_discovery=f"{origin}/common/discovery/instance", client_capabilities=["cp1"])

    try:
        result = app.acquire_token_for_client(["api://synthetic/.default"], claims_challenge=json.dumps(VOLUNTARY))
    except requests.exceptions.ConnectionError:
        # After a refusal, MSAL looks up the authority's aliases on login.microsoftonline.com.
        result = {}
    assert token_requests(product) == [200], f"client credentials: token endpoint answered {token_requests(product)}"
    assert "access_token" in result, sorted(result)
    print("client credentials: token endpoint answered 200")

    flow = app.initiate_auth_code_flow(
        ["api://synthetic/read"], redirect_uri=CALLBACK, claims_challenge=json.dumps(VOLUNTARY))
    sent = json.loads(parse_qs(urlsplit(flow["auth_uri"]).query)["claims"][0])
    assert sent == {**VOLUNTARY, **CAPABILITIES}, sent
    response = browse(flow, root, password, "query")
    assert "code" in response, response
    redeemed = app.acquire_token_by_auth_code_flow(flow, response)
    assert "id_token_claims" in redeemed, {k: v for k, v in redeemed.items() if "token" not in k}
    assert token_requests(product) == [200, 200], token_requests(product)
    print("authorization code: token endpoint answered 200")

    flow = app.initiate_auth_code_flow(
        ["api://synthetic/read"], redirect_uri=CALLBACK, claims_challenge=json.dumps(ESSENTIAL))
    result = app.acquire_token_by_auth_code_flow(flow, browse(flow, root, password, "query"))
    assert result.get("error") == "unsupported_operation", sorted(result)
    assert token_requests(product) == [200, 200], token_requests(product)
    print("essential claim: authorize returned", result["error"])


def voluntary_claims():
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    assert msal.__version__ == "1.40.0", msal.__version__
    secret, password = secrets.token_urlsafe(24), secrets.token_urlsafe(24)
    with Product() as product:
        product.manage("POST", "tenants", {"document": tenant(secret, password)})
        check(product, secret, password)
    print("MSAL for Python", msal.__version__, "got tokens with voluntary ID token claims requested.")


if __name__ == "__main__":
    voluntary_claims()
