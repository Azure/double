"""Sign in to Azure Double's own cloud for Microsoft Graph with released MSAL for Python.

A delegated scope without a resource identifier, such as User.Read, is a Microsoft Graph
permission. Under Azure Double's own cloud at team.localhost, that is the Graph at
https://graph.team.localhost, and the v1.0 tokens the authority issues name the issuer
https://sts.team.localhost/<tenant>/.

Run it in an Azure Linux container with only the loopback interface, with azure-double on PATH
and the packages in requirements.txt installed. It starts Azure Double with --addressing named
--name-suffix team.localhost, imports a tenant whose Microsoft Graph service principal is named
https://graph.team.localhost, and then, with an unmodified MSAL ConfidentialClientApplication:

- initiate_auth_code_flow asks for User.Read; the script plays the browser, posting the
  member's name and password to the authorization address MSAL built;
- acquire_token_by_auth_code_flow redeems the code;
- acquire_token_silent with force_refresh redeems the refresh token MSAL cached.

Both access tokens must be v1.0 tokens for https://graph.team.localhost from
https://sts.team.localhost/<tenant>/, Microsoft Graph must return the member for each, and every
connection must stay on localhost.
"""

import base64
import json
import logging
import os
from pathlib import Path
import re
import secrets
import select
import subprocess
import tempfile
from urllib.parse import parse_qsl, urlsplit
import uuid

import msal
import requests

SUFFIX = "team.localhost"
TENANT = str(uuid.uuid4())
CLIENT = str(uuid.uuid4())
CLIENT_PRINCIPAL = str(uuid.uuid4())
GRAPH_PRINCIPAL = str(uuid.uuid4())
USER = str(uuid.uuid4())
GRAPH_APP = "00000003-0000-0000-c000-000000000000"
CALLBACK = "http://127.0.0.1:5381/callback"
AUDIENCE = f"https://graph.{SUFFIX}"
ISSUER = f"https://sts.{SUFFIX}/{TENANT}/"


class Connections(logging.Handler):
    """Collects the hosts urllib3 opens connections to, as its DEBUG log names them."""

    def __init__(self):
        super().__init__(logging.DEBUG)
        self.hosts = []

    def emit(self, record):
        found = re.match(r"Starting new HTTPS? connection \(\d+\): ([^:]+):(\d+)", record.getMessage())
        if found:
            self.hosts.append(found[1])


def tenant(secret, password):
    return {
        "organization": {
            "id": TENANT,
            "displayName": "Fabrikam",
            "verifiedDomains": [{"name": "fabrikam.example", "isDefault": True, "isInitial": True, "type": "Managed"}],
        },
        "users": [{
            "id": USER, "accountEnabled": True, "userType": "Member", "displayName": "Synthetic Member",
            "userPrincipalName": "member@fabrikam.example", "passwordProfile": {"password": password},
        }],
        "applications": [{
            "id": str(uuid.uuid4()), "appId": CLIENT, "displayName": "Own Cloud Sign-in",
            "web": {"redirectUris": [CALLBACK]},
            "passwordCredentials": [{"keyId": str(uuid.uuid4()), "displayName": "test", "secretText": secret}],
        }],
        "servicePrincipals": [
            {"id": CLIENT_PRINCIPAL, "appId": CLIENT, "displayName": "Own Cloud Sign-in"},
            {"id": GRAPH_PRINCIPAL, "appId": GRAPH_APP, "displayName": "Microsoft Graph",
             "servicePrincipalNames": [GRAPH_APP, AUDIENCE, AUDIENCE + "/"]},
        ],
        "oauth2PermissionGrants": [{
            "id": "graph-consent", "clientId": CLIENT_PRINCIPAL, "resourceId": GRAPH_PRINCIPAL,
            "consentType": "AllPrincipals", "scope": "User.Read openid profile offline_access",
        }],
    }


def claims(token):
    payload = token.split(".")[1]
    return json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))


def check(token, graph, root):
    found = claims(token)
    print("access token: ver", found["ver"], "aud", found["aud"], "iss", found["iss"])
    assert (found["ver"], found["aud"], found["iss"]) == ("1.0", AUDIENCE, ISSUER), found
    me = requests.get(f"{graph}v1.0/me", headers={"Authorization": f"Bearer {token}"}, verify=root, timeout=10)
    print("Microsoft Graph /v1.0/me:", me.status_code)
    assert me.status_code == 200 and me.json()["id"] == USER, me.text


def token_requests(log):
    entries = map(json.loads, log.read_text().splitlines())
    return [e["status"] for e in entries if e["host"] == "authority" and e["path"] == f"/{TENANT}/oauth2/v2.0/token"]


def sign_in(endpoints, root, secret, password, connections, log):
    origin = endpoints["authority"].removesuffix("/")
    app = msal.ConfidentialClientApplication(
        CLIENT, client_credential=secret, authority=f"{origin}/{TENANT}", verify=root,
        instance_discovery=f"{origin}/common/discovery/instance")
    flow = app.initiate_auth_code_flow(["User.Read"], redirect_uri=CALLBACK)

    # The browser step: the member signs in at the address MSAL built and is sent to the callback.
    signed_in = requests.post(
        flow["auth_uri"], data={"username": "member@fabrikam.example", "password": password},
        verify=root, allow_redirects=False, timeout=10)
    print("authorize:", signed_in.status_code)
    assert signed_in.status_code == 302, signed_in.text
    callback = signed_in.headers["Location"]
    assert callback.startswith(CALLBACK), callback
    redeemed = app.acquire_token_by_auth_code_flow(flow, dict(parse_qsl(urlsplit(callback).query)))
    assert "access_token" in redeemed, {k: v for k, v in redeemed.items() if "token" not in k}
    check(redeemed["access_token"], endpoints["graph"], root)
    assert token_requests(log) == [200], token_requests(log)

    accounts = app.get_accounts()
    assert len(accounts) == 1, accounts
    refreshed = app.acquire_token_silent(["User.Read"], account=accounts[0], force_refresh=True)
    assert refreshed and "access_token" in refreshed, refreshed
    # A token issued in the same second as the first can be byte-equal to it, so the request log
    # shows that MSAL redeemed the refresh token at the authority.
    assert token_requests(log) == [200, 200], token_requests(log)
    print("refresh: token endpoint answered 200")
    check(refreshed["access_token"], endpoints["graph"], root)
    assert set(connections.hosts) == {"localhost"}, connections.hosts


def main():
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    assert msal.__version__ == "1.40.0", msal.__version__
    connections = Connections()
    logging.getLogger("urllib3.connectionpool").addHandler(connections)
    logging.getLogger("urllib3.connectionpool").setLevel(logging.DEBUG)
    with tempfile.TemporaryDirectory() as home:
        env = {"PATH": os.environ["PATH"], "HOME": home, "XDG_STATE_HOME": home}
        secret, password = secrets.token_urlsafe(24), secrets.token_urlsafe(24)
        seed = Path(home, "tenant.json")
        seed.write_text(json.dumps(tenant(secret, password)))
        log = Path(home, "requests.jsonl")
        command = [
            "azure-double", "start", "--output", "json", "--seed", str(seed), "--request-log", str(log),
            "--addressing", "named", "--name-suffix", SUFFIX,
            "--portal-port", "0", "--resource-manager-port", "0", "--key-vault-port", "0",
            # The container resolves no name under team.localhost, so the clients reach the
            # authority and Microsoft Graph at localhost. The cloud they serve is still team.localhost.
            "--authority-origin", "https://localhost:0", "--graph-origin", "https://localhost:0",
        ]
        with subprocess.Popen(command, env=env, stdout=subprocess.PIPE) as server:
            try:
                if not select.select([server.stdout], [], [], 10)[0]:
                    raise TimeoutError("Azure Double did not report readiness")
                endpoints = json.loads(server.stdout.readline())["endpoints"]
                root = Path(home, "root.pem")
                root.write_bytes(subprocess.check_output(
                    ["azure-double", "certificate", "export"], env=env, timeout=10))
                sign_in(endpoints, str(root), secret, password, connections, log)
            finally:
                server.terminate()
    print("MSAL for Python", msal.__version__, "signed in to Azure Double's own cloud for Microsoft Graph.")


if __name__ == "__main__":
    main()
