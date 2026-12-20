"""Read a secret through a vault's own name with the released Python Key Vault client.

Azure Double serves every vault at `<vault>.vault.azure-double.localhost` under the wildcard Key
Vault origin, and each vault there challenges for `https://vault.azure-double.localhost:<port>`, as
a public vault at `<vault>.vault.azure.net` challenges for `https://vault.azure.net`. The released
client keeps its default challenge-resource verification, which accepts a challenge only when the
vault's host and port end in `.` and the challenge resource's host and port.

The image's resolver has no native `*.localhost` resolution (RFC 6761, section 6.3), and this
test changes no hosts file. The client reaches the vault's name through `HTTPS_PROXY`, a client
setting the `requests` library documents, and a local tunnel that sends `.localhost` names to the
loopback address. TLS and the challenge check still see the vault's own name.
"""

import importlib.metadata
import json
import os
from pathlib import Path
import select
import socket
import socketserver
import ssl
import subprocess
import tempfile
import threading
import time
from urllib.error import HTTPError
from urllib.parse import urlencode, urlsplit
from urllib.request import HTTPSHandler, ProxyHandler, Request, build_opener

from azure.core.credentials import AccessToken
from azure.keyvault.secrets import SecretClient

TENANT = "975b7a10-c962-476d-89ce-5bbafa8c8941"
APPLICATION = "f89f4970-a34c-4772-b37d-6d3a55269bdc"
PRINCIPAL = "9edaf957-94d7-4603-a190-2ad567a90f49"
SECRET = "not-a-real-secret"
KEY_VAULT_APP_ID = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093"
SUFFIX = "azure-double.localhost"


class Tunnel(socketserver.ThreadingTCPServer):
    """An HTTP CONNECT tunnel that connects `localhost` and names under it to 127.0.0.1."""

    daemon_threads = True
    allow_reuse_address = True

    def __init__(self):
        super().__init__(("127.0.0.1", 0), TunnelHandler)
        self.hosts = []


class TunnelHandler(socketserver.StreamRequestHandler):
    def handle(self):
        line = self.rfile.readline().decode("ascii").split()
        while self.rfile.readline() not in (b"\r\n", b"\n", b""):
            pass
        host, _, port = line[1].rpartition(":") if len(line) == 3 else ("", "", "")
        if line[:1] != ["CONNECT"] or not (host == "localhost" or host.endswith(".localhost")):
            self.wfile.write(b"HTTP/1.1 403 Forbidden\r\n\r\n")
            return
        self.server.hosts.append(f"{host}:{port}")
        with socket.create_connection(("127.0.0.1", int(port)), timeout=10) as upstream:
            self.wfile.write(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            self.wfile.flush()
            pair = {self.connection: upstream, upstream: self.connection}
            while True:
                ready, _, _ = select.select(list(pair), [], [], 10)
                if not ready:
                    return
                for source in ready:
                    data = source.recv(65536)
                    if not data:
                        return
                    pair[source].sendall(data)


class ClientCredentials:
    """Gets a token for the scope the vault's challenge names, with the client credentials grant
    at the local authority."""

    def __init__(self, opener, authority):
        self.opener = opener
        self.authority = authority
        self.scopes = []

    def get_token(self, *scopes, **_kwargs):
        self.scopes.extend(scopes)
        form = urlencode({
            "grant_type": "client_credentials", "client_id": APPLICATION,
            "client_secret": SECRET, "scope": " ".join(scopes),
        }).encode()
        url = f"{self.authority}{TENANT}/oauth2/v2.0/token"
        with self.opener.open(Request(url, data=form), timeout=10) as response:
            token = json.load(response)
        return AccessToken(token["access_token"], int(time.time()) + int(token["expires_in"]))


def main():
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    print("azure-keyvault-secrets", importlib.metadata.version("azure-keyvault-secrets"),
          "azure-core", importlib.metadata.version("azure-core"))
    with tempfile.TemporaryDirectory() as home:
        env = {"PATH": os.environ["PATH"], "HOME": home, "XDG_STATE_HOME": home}
        command = [
            "azure-double", "start", "--output", "json", "--portal-port", "0",
            "--resource-manager-port", "0", "--graph-port", "0",
            "--authority-origin", "https://localhost:0",
            "--key-vault-origin", f"https://*.vault.{SUFFIX}:0",
        ]
        with subprocess.Popen(command, env=env, stdout=subprocess.PIPE) as server:
            try:
                if not select.select([server.stdout], [], [], 10)[0]:
                    raise TimeoutError("Azure Double did not report readiness")
                endpoints = json.loads(server.stdout.readline())["endpoints"]
                print("endpoints", json.dumps(endpoints, sort_keys=True))
                read_through_the_vault_name(env, home, endpoints)
            finally:
                server.terminate()


def read_through_the_vault_name(env, home, endpoints):
    port = urlsplit(endpoints["keyVault"]).port
    assert endpoints["keyVault"] == f"https://*.vault.{SUFFIX}:{port}/", endpoints
    root = Path(home) / "root.pem"
    root.write_bytes(subprocess.check_output(
        ["azure-double", "certificate", "export"], env=env, timeout=10))
    local = build_opener(
        ProxyHandler({}), HTTPSHandler(context=ssl.create_default_context(cafile=str(root))))
    resource = f"https://vault.{SUFFIX}:{port}"
    tenant = {
        "organization": {"id": TENANT, "displayName": "Contoso",
                         "verifiedDomains": [{"name": "contoso.example", "isDefault": True}]},
        "applications": [{
            "id": "b9ebbb2b-3194-4564-95e3-e0c451ab11c0", "appId": APPLICATION,
            "displayName": "Inventory Worker",
            "passwordCredentials": [{"keyId": "c47026a7-fd65-485c-9a75-4c9de1fb6689",
                                     "displayName": "test", "secretText": SECRET}]}],
        "servicePrincipals": [
            {"id": PRINCIPAL, "appId": APPLICATION, "displayName": "Inventory Worker"},
            {"id": "5b1f0a43-8a65-4c5b-9a43-36f1d9b7f0a1", "appId": KEY_VAULT_APP_ID,
             "displayName": "Azure Key Vault", "servicePrincipalNames": [KEY_VAULT_APP_ID, resource]},
        ],
    }
    portal = endpoints["portal"]

    def send(method, path, document):
        request = Request(portal + path, method=method, data=json.dumps({"document": document}).encode(),
                          headers={"Content-Type": "application/json"})
        with local.open(request, timeout=10) as response:
            assert response.status == 200, (path, response.status)

    send("POST", "api/management/tenants", tenant)
    send("PUT", "api/management/key-vault/configuration", {
        "tenant": TENANT, "authority": endpoints["authority"],
        "authorityCertificate": root.read_text(encoding="ascii"),
        "grants": {PRINCIPAL: ["set", "get"]},
    })

    vault = f"https://contoso.vault.{SUFFIX}:{port}/"
    tunnel = Tunnel()
    threading.Thread(target=tunnel.serve_forever, daemon=True).start()
    os.environ.update({
        "HTTPS_PROXY": f"http://127.0.0.1:{tunnel.server_address[1]}",
        "NO_PROXY": "", "REQUESTS_CA_BUNDLE": str(root),
    })
    credential = ClientCredentials(local, endpoints["authority"])
    tunneled = build_opener(
        ProxyHandler({"https": os.environ["HTTPS_PROXY"]}),
        HTTPSHandler(context=ssl.create_default_context(cafile=str(root))))
    try:
        try:
            tunneled.open(f"{vault}secrets/inventory-db-password?api-version=7.5", timeout=10)
            raise AssertionError("the vault answered without a token")
        except HTTPError as error:
            challenge = error.headers["WWW-Authenticate"]
        print("challenge", challenge)
        assert f'resource="{resource}"' in challenge, challenge
        with SecretClient(vault, credential) as client:
            client.set_secret("inventory-db-password", "fictional-password-1")
            read = client.get_secret("inventory-db-password")
    finally:
        tunnel.shutdown()
        print("tunnel", sorted(set(tunnel.hosts)), "scopes", sorted(set(credential.scopes)))
    assert read.value == "fictional-password-1", read.value
    assert read.id.startswith(vault + "secrets/inventory-db-password/"), read.id
    assert set(credential.scopes) == {resource + "/.default"}, credential.scopes
    assert set(tunnel.hosts) == {f"contoso.vault.{SUFFIX}:{port}"}, tunnel.hosts
    print(f"The released client read a secret at {vault} with the challenge resource {resource}.")


if __name__ == "__main__":
    main()
