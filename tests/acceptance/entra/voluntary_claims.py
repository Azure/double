"""Request voluntary ID token claims with released MSAL for Python, with authority validation on.

OpenID Connect Core section 5.5.1 calls a claim requested with {"essential":false} voluntary. MSAL
for Node.js asks for three such claims on every request with a claims parameter. MSAL for Node.js
can't validate Azure Double's authority, so this script has MSAL for Python ask for the same claims
through its claims_challenge argument. With client_capabilities, MSAL adds the access_token member
and sends the same claims parameter. With instance_discovery set to the authority's discovery
address, MSAL asks Azure Double about the authority and keeps authority validation on.

Run it in an Azure Linux container with only the loopback interface, with azure-double on PATH
and the packages in requirements.txt installed. It starts Azure Double with an HTTPS authority,
then, with an unmodified MSAL ConfidentialClientApplication:

- acquire_token_for_client with the voluntary claims gets a token;
- initiate_auth_code_flow with the voluntary claims builds an address whose claims parameter holds
  them; the script plays the browser, and acquire_token_by_auth_code_flow redeems the code;
- initiate_auth_code_flow with an essential ID token claim returns unsupported_operation to the
  callback, so Azure Double reads the claims MSAL sends.
"""

import json
import os
from pathlib import Path
import secrets
import select
import subprocess
import tempfile
from urllib.parse import parse_qs, urlsplit

import msal
import requests

from authorize_error import CALLBACK, CLIENT, TENANT, browse, tenant, token_requests

VOLUNTARY = {"id_token": {
    claim: {"essential": False} for claim in ("signin_state", "login_hint", "tenant_region_sub_scope")
}}
ESSENTIAL = {"id_token": {"acr": {"essential": True}}}
CAPABILITIES = {"access_token": {"xms_cc": {"values": ["cp1"]}}}


def check(authority, root, secret, password, log):
    origin = authority.removesuffix("/")
    app = msal.ConfidentialClientApplication(
        CLIENT, client_credential=secret, authority=f"{origin}/{TENANT}", verify=root,
        instance_discovery=f"{origin}/common/discovery/instance", client_capabilities=["cp1"])

    try:
        result = app.acquire_token_for_client(["api://synthetic/.default"], claims_challenge=json.dumps(VOLUNTARY))
    except requests.exceptions.ConnectionError:
        # After a refusal, MSAL looks up the authority's aliases on login.microsoftonline.com.
        result = {}
    assert token_requests(log) == [200], f"client credentials: token endpoint answered {token_requests(log)}"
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
    assert token_requests(log) == [200, 200], token_requests(log)
    print("authorization code: token endpoint answered 200")

    flow = app.initiate_auth_code_flow(
        ["api://synthetic/read"], redirect_uri=CALLBACK, claims_challenge=json.dumps(ESSENTIAL))
    result = app.acquire_token_by_auth_code_flow(flow, browse(flow, root, password, "query"))
    assert result.get("error") == "unsupported_operation", sorted(result)
    assert token_requests(log) == [200, 200], token_requests(log)
    print("essential claim: authorize returned", result["error"])


def main():
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    assert msal.__version__ == "1.40.0", msal.__version__
    with tempfile.TemporaryDirectory() as home:
        env = {"PATH": os.environ["PATH"], "HOME": home, "XDG_STATE_HOME": home}
        secret, password = secrets.token_urlsafe(24), secrets.token_urlsafe(24)
        seed = Path(home, "tenant.json")
        seed.write_text(json.dumps(tenant(secret, password)))
        log = Path(home, "requests.jsonl")
        command = [
            "azure-double", "start", "--output", "json", "--seed", str(seed), "--request-log", str(log),
            "--portal-port", "0", "--resource-manager-port", "0", "--graph-port", "0", "--key-vault-port", "0",
            "--authority-origin", "https://localhost:0",
        ]
        with subprocess.Popen(command, env=env, stdout=subprocess.PIPE) as server:
            try:
                if not select.select([server.stdout], [], [], 10)[0]:
                    raise TimeoutError("Azure Double did not report readiness")
                authority = json.loads(server.stdout.readline())["endpoints"]["authority"]
                root = Path(home, "root.pem")
                root.write_bytes(subprocess.check_output(
                    ["azure-double", "certificate", "export"], env=env, timeout=10))
                check(authority, str(root), secret, password, log)
            finally:
                server.terminate()
    print("MSAL for Python", msal.__version__, "got tokens with voluntary ID token claims requested.")


if __name__ == "__main__":
    main()
