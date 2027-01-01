"""Public HTTPS behavior tests with released Azure clients and an in-memory issuer."""

import base64
import datetime
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
import unittest
from urllib.parse import urlparse, parse_qs
import uuid

from azure.core.exceptions import ClientAuthenticationError, HttpResponseError, ResourceNotFoundError
from azure.core.pipeline.transport import RequestsTransport
from azure.identity import CertificateCredential, ClientSecretCredential
from azure.keyvault.secrets import SecretClient
from azure.keyvault.secrets import __version__ as secrets_version
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.x509.oid import NameOID
import requests
from requests.adapters import HTTPAdapter
from urllib3 import PoolManager
from urllib3.connection import HTTPSConnection
from urllib3.connectionpool import HTTPSConnectionPool
import socket

TENANT = "11111111-1111-4111-8111-111111111111"
APPLICATION = "22222222-2222-4222-8222-222222222222"
PRINCIPAL = "33333333-3333-4333-8333-333333333333"
USER = "44444444-4444-4444-8444-444444444444"
GROUP = "55555555-5555-4555-8555-555555555555"
TIME = int(time.time())
PERMISSIONS = ["set", "get", "list", "delete", "recover", "purge", "backup", "restore"]
CERTIFICATE_TENANT = "88888888-8888-4888-8888-888888888888"
CERTIFICATE_CLIENT = "99999999-9999-4999-8999-999999999999"
CERTIFICATE_PRINCIPAL = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"


def throwaway_certificate():
    """A self-signed RSA certificate made for one test: its PEM key and certificate, and its DER."""
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "Synthetic Certificate Client")])
    now = datetime.datetime.now(datetime.timezone.utc)
    certificate = (x509.CertificateBuilder().subject_name(name).issuer_name(name)
                   .public_key(key.public_key()).serial_number(x509.random_serial_number())
                   .not_valid_before(now - datetime.timedelta(minutes=5))
                   .not_valid_after(now + datetime.timedelta(hours=1))
                   .sign(key, hashes.SHA256()))
    pem = key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                            serialization.NoEncryption())
    return (pem + certificate.public_bytes(serialization.Encoding.PEM),
            certificate.public_bytes(serialization.Encoding.DER))


def origin(url):
    """The endpoint a URL names. Azure writes the default port in some URLs, and that changes nothing."""
    parsed = urlparse(url)
    return parsed.scheme, parsed.hostname, parsed.port or {"http": 80, "https": 443}[parsed.scheme]


class LocalConnection(HTTPSConnection):
    """Keep the original TLS/SNI hostname; only socket connection selection is local."""

    def _new_conn(self):
        try:
            loopback_address = ipaddress.ip_address(self.host).is_loopback
        except ValueError:
            loopback_address = False
        if self.host != "localhost" and not self.host.endswith(".localhost") and not loopback_address:
            raise ValueError("Acceptance transport accepts only loopback URLs.")
        return socket.create_connection(("127.0.0.1", self.port), self.timeout)


class LocalPool(HTTPSConnectionPool):
    ConnectionCls = LocalConnection


class LocalAdapter(HTTPAdapter):
    def init_poolmanager(self, connections, maxsize, block=False, **kwargs):
        self.poolmanager = PoolManager(
            num_pools=connections, maxsize=maxsize, block=block, **kwargs)
        self.poolmanager.pool_classes_by_scheme = dict(self.poolmanager.pool_classes_by_scheme)
        self.poolmanager.pool_classes_by_scheme["https"] = LocalPool


def local_session():
    session = requests.Session()
    session.trust_env = False
    session.mount("https://", LocalAdapter())
    return session


class Exchanges:
    """Each exchange of the running test with the vault: one request the client sent and the response
    to it, as the client saw them, without the value of Authorization. The acceptance check and the
    run against Azure replace the other values that a recording mustn't hold."""

    def __init__(self):
        self.vault = None
        self.replacements = {}
        self.exchanges = []

    def record_vault(self, vault, tenant):
        """Records the exchanges with the vault at the address `vault` from here on."""
        self.vault = origin(vault)
        address = urlparse(vault)
        self.replacements = {
            "{endpoint}": f"{address.scheme}://{address.netloc}", "{vault}": address.netloc, "{tenant}": tenant}

    @staticmethod
    def message(headers, body):
        """A message's headers, its body's length in bytes, and its body as text. A body that isn't
        UTF-8 is None, with the SHA-256 of its bytes."""
        named = {name: "" if name.lower() == "authorization" else value for name, value in headers.items()}
        try:
            text = body.decode("utf-8")
        except UnicodeDecodeError:
            text = None
        message = {"headers": named, "length": len(body), "body": text}
        if text is None:
            message["digest"] = hashlib.sha256(body).hexdigest().upper()
        return message

    def record(self, request, sent, response):
        if self.vault is None or origin(request.url) != self.vault:
            return
        destination = urlparse(request.url)
        asked = self.message(request.headers, sent)
        asked["method"] = request.method
        asked["target"] = destination.path + ("?" + destination.query if destination.query else "")
        answer = self.message(response.headers, response.body())
        answer["status"] = response.status_code
        self.exchanges.append({"request": asked, "response": answer})

    def write(self):
        """Writes the exchanges of a test that ran against Azure Double where the suite's runner
        asked for them."""
        file = os.environ.get("ACCEPTANCE_EXCHANGES")
        if file:
            Path(file).write_text(
                json.dumps({"replacements": self.replacements, "exchanges": self.exchanges}), encoding="utf-8")


EXCHANGES = Exchanges()


def sent(request):
    """The bytes of a request's body. The client sends the vault text or nothing. A sign-in request
    holds a form, which isn't recorded."""
    body = request.body
    if isinstance(body, str):
        return body.encode("utf-8")
    return bytes(body) if isinstance(body, (bytes, bytearray)) else b""


class Observe(RequestsTransport):
    def __init__(self, trust, session=None):
        super().__init__(session=session or local_session(), session_owner=True, connection_verify=trust)
        self.calls = []

    def send(self, request, **kwargs):
        destination = urlparse(request.url)
        call = {
            "method": request.method, "scheme": destination.scheme,
            "host": destination.hostname, "path": destination.path,
            "port": destination.port,
            "query": parse_qs(destination.query),
            "authenticated": "Authorization" in request.headers,
            "content": bool(request.body),
        }
        self.calls.append(call)
        body = sent(request)
        response = super().send(request, **kwargs)
        EXCHANGES.record(request, body, response)
        call["status"] = response.status_code
        call["challenge"] = response.headers.get("WWW-Authenticate")
        call["retry_after"] = response.headers.get("Retry-After")
        call["empty"] = not response.body()
        if response.body():
            document = self.document(response)
            call["error_body"] = isinstance(document.get("error"), dict)
            if isinstance(document.get("error"), str):
                call["oauth_error"] = (document["error"], document.get("error_codes"))
            call["secret_value"] = "value" in document and isinstance(document["value"], str)
            items = document.get("value")
            if isinstance(items, list):
                call["list_values"] = any("value" in item for item in items)
                call["page_count"] = len(items)
                call["next"] = document.get("nextLink")
        return response

    def document(self, response):
        return json.loads(response.text())


class Cases(unittest.TestCase):
    def setUp(self):
        scratch = Path.cwd() / "target"
        scratch.mkdir(exist_ok=True)
        self.scratch = tempfile.TemporaryDirectory(prefix="key-vault-test-", dir=scratch)
        self.addCleanup(self.scratch.cleanup)
        issuer = os.environ.get("KEY_VAULT_ISSUER_DLL", str(
            Path(__file__).parent / "dotnet" / "bin" / "Debug" / "net10.0" / "KeyVaultAcceptance.dll"))
        self.authority_process = subprocess.Popen(
            ["dotnet", issuer, "issuer-oidc", self.scratch.name], stdout=subprocess.PIPE, text=True)
        self.addCleanup(self.stop, self.authority_process)
        authority = json.loads(self.authority_process.stdout.readline())
        self.authority = authority["origin"]
        # The vault reads the issuer's HTTPS metadata with what the product trusts.
        self.issuer_root = Path(self.scratch.name) / "issuer-root.pem"
        self.issuer_root.write_text(authority["root"], encoding="ascii")
        endpoints, root = self.start_product(
            "https://vault.azure-double.localhost:0", self.scratch.name,
            authority["hostCertificate"],
            sign_in=self._testMethodName.startswith("test_python_certificate"))
        self.vault, self.portal = endpoints["keyVault"], endpoints["portal"]
        EXCHANGES.record_vault(self.vault, TENANT)
        self.addCleanup(EXCHANGES.write)
        self.sign_in = endpoints["authority"]
        self.audience = f"https://azure-double.localhost:{urlparse(self.vault).port}"
        self.trust = str(Path(self.scratch.name) / "public-roots.pem")
        Path(self.trust).write_text(root + authority["root"], encoding="ascii")
        self.http = local_session()
        self.http.verify = self.trust
        self.addCleanup(self.http.close)
        self.tenant = {
            "organization": {"id": TENANT, "displayName": "Synthetic Tenant",
                             "verifiedDomains": [{"name": "synthetic.example", "isDefault": True}]},
            "users": [{"id": USER, "displayName": "Synthetic User", "accountEnabled": True,
                       "userPrincipalName": "caller@synthetic.example"}],
            "groups": [{"id": GROUP, "displayName": "Synthetic Group", "securityEnabled": True,
                        "mailEnabled": False, "groupTypes": [],
                        "members@odata.bind": [f"https://graph.microsoft.com/v1.0/users/{USER}"]}],
            "servicePrincipals": [{"id": PRINCIPAL, "appId": APPLICATION,
                                   "displayName": "Synthetic Application"}],
        }
        response = self.http.post(self.portal + "api/management/tenants", json={"document": self.tenant}, timeout=10)
        self.assertEqual(response.status_code, 200)
        self.configuration = {
            "tenant": TENANT, "authority": authority["metadata"],
            "grants": {PRINCIPAL: PERMISSIONS, USER: PERMISSIONS},
        }
        self.etag = None
        self.configure()
        self.credential_transport = Observe(self.trust)
        self.addCleanup(self.credential_transport.close)
        self.credential = ClientSecretCredential(
            TENANT, APPLICATION, str(uuid.uuid4()), authority=authority["credentialAuthority"],
            transport=self.credential_transport, connection_verify=self.trust)
        self.addCleanup(self.credential.close)
        self.observer = Observe(self.trust)
        self.client = self.make_client()
        self.addCleanup(self.client.close)

    def start_product(self, origin, state, host_certificate=None, sign_in=False, options=()):
        """Start the product with its Key Vault listener at `origin`, its state in `state` and any
        other start `options`, and return its endpoints and its exported root."""
        binary = os.environ.get("AZURE_DOUBLE_BIN", "azure-double")
        env = dict(os.environ, XDG_STATE_HOME=state)
        env.pop("AZURE_DOUBLE_AUTHORITY_ROOT", None)
        env.pop("AZURE_DOUBLE_SEED", None)
        command = [binary, "start", "--portal-port", "0", "--resource-manager-port", "0",
                   "--authority-origin", "https://localhost:0", "--graph-port", "0",
                   "--key-vault-origin", origin]
        if host_certificate is not None:
            command += ["--host-certificate", host_certificate]
        command += [*options, "--trust-root", str(self.issuer_root)]
        # The certificate cases sign in at the product's own authority, so only they start it.
        services = ["key-vault", "authority"] if sign_in else ["key-vault"]
        for service in services:
            command += ["--service", service]
        command += ["--output", "json"]
        product = subprocess.Popen(command, env=env, stdout=subprocess.PIPE, text=True)
        self.addCleanup(self.stop, product)
        endpoints = json.loads(product.stdout.readline())["endpoints"]
        root = subprocess.check_output([binary, "certificate", "export"], env=env, text=True)
        product_root = Path(state) / "product-root.pem"
        product_root.write_text(root, encoding="ascii")
        with local_session() as http:
            http.verify = str(product_root)
            status = http.get(endpoints["portal"] + "api/status", timeout=10).json()
        self.assertEqual(
            sorted(service["name"] for service in status["providers"]["running"]),
            sorted(["arm", "clock", "directory", "faults", *services]))
        return endpoints, root

    @staticmethod
    def stop(process):
        if process.poll() is None:
            process.terminate()
        process.wait(timeout=10)
        if process.stdout:
            process.stdout.close()

    def make_client(self, version=None):
        kwargs = {"connection_verify": self.trust,
                  "transport": self.observer, "retry_total": 3, "retry_status": 3}
        if version:
            kwargs["api_version"] = version
        return SecretClient(self.vault, self.credential, **kwargs)

    def make_client_at(self, vault):
        transport = RequestsTransport(
            session=local_session(), session_owner=True, connection_verify=self.trust)
        return SecretClient(vault, self.credential, transport=transport,
                            connection_verify=self.trust, retry_total=3, retry_status=3)

    def configure(self, grants=None):
        if grants is not None:
            self.configuration["grants"] = grants
        response = self.http.put(
            self.portal + "api/management/key-vault/configuration",
            json={"document": self.configuration},
            headers={} if self.etag is None else {"If-Match": self.etag}, timeout=10)
        self.assertEqual(response.status_code, 200)
        self.etag = response.headers["ETag"]

    def mint(self, **changes):
        response = self.http.post(self.authority + "mint", json=changes, timeout=10)
        self.assertEqual(response.status_code, 200)
        return response.json()["token"]

    def call(self, method, path, body=None, token=None):
        headers = {} if token is None else {"Authorization": "Bearer " + token}
        return self.http.request(method, self.vault + path.lstrip("/"), json=body,
                                 params={"api-version": "2026-04-01"},
                                 headers=headers, timeout=10)

    def seed(self, client=None):
        client = client or self.client
        first = client.set_secret("sample-secret", "synthetic-first",
                                  content_type="text/plain", tags={"purpose": "test"})
        second = client.set_secret("sample-secret", "synthetic-second",
                                   content_type="text/plain", tags={"purpose": "test"})
        self.assertNotEqual(first.properties.version, second.properties.version)
        return first, second

    def lifecycle(self, version):
        self.assertEqual(secrets_version, "4.7.0" if version == "7.4" else "4.12.0")
        with self.make_client(version) as client:
            first, second = self.seed(client)
            self.assertEqual(client.get_secret("sample-secret").value, "synthetic-second")
            client.update_secret_properties("sample-secret", second.properties.version,
                                            tags={"purpose": "changed"})
            read = client.get_secret("sample-secret", second.properties.version)
            self.assertEqual((read.value, read.properties.content_type, read.properties.tags),
                             ("synthetic-second", "text/plain", {"purpose": "changed"}))
            original = client.get_secret("sample-secret", first.properties.version)
            self.assertEqual((original.value, original.properties.tags),
                             ("synthetic-first", {"purpose": "test"}))
            client.set_secret("other-secret", "synthetic-other")
            names = []
            for page in client.list_properties_of_secrets(max_page_size=1).by_page():
                items = list(page)
                self.assertLessEqual(len(items), 1)
                names.extend(item.name for item in items)
                self.assertTrue(all(not hasattr(item, "value") for item in items))
            self.assertCountEqual(names, ["sample-secret", "other-secret"])
            versions = []
            for page in client.list_properties_of_secret_versions(
                    "sample-secret", max_page_size=1).by_page():
                items = list(page)
                self.assertLessEqual(len(items), 1)
                versions.extend(item.version for item in items)
            self.assertCountEqual(versions, [first.properties.version, second.properties.version])
            self.assertTrue(all(call["status"] in [200, 401] for call in self.observer.calls))
            self.assertFalse(any(call.get("list_values") for call in self.observer.calls))

    def test_secret_version_lifecycle_legacy(self):
        self.lifecycle("7.4")

    def test_secret_version_lifecycle_current(self):
        self.lifecycle(None)

    def test_python_latest_property_update(self):
        first, second = self.seed()
        self.assertEqual(self.client.get_secret("sample-secret").value, second.value)
        self.client.update_secret_properties("sample-secret", tags={"purpose": "changed"})
        latest = self.client.get_secret("sample-secret")
        older = self.client.get_secret("sample-secret", first.properties.version)
        self.assertEqual((latest.value, latest.properties.version, latest.properties.tags),
                         (second.value, second.properties.version, {"purpose": "changed"}))
        self.assertEqual((older.value, older.properties.tags, older.properties.content_type),
                         (first.value, first.properties.tags, first.properties.content_type))
        self.assertCountEqual(
            [item.version for item in self.client.list_properties_of_secret_versions("sample-secret")],
            [first.properties.version, second.properties.version])
        patches = [call for call in self.observer.calls if call["method"] == "PATCH"]
        self.assertTrue(patches)
        self.assertTrue(all(call["path"] == "/secrets/sample-secret/"
                            and call["status"] == 200 for call in patches))
        latest_reads = [call for call in self.observer.calls
                        if call["method"] == "GET" and call["path"] == "/secrets/sample-secret/"]
        self.assertTrue(latest_reads)

    def test_enumerate_secret_pages(self):
        for index in range(30):
            self.client.set_secret(f"active-{index}", f"synthetic-active-{index}")
            self.client.set_secret("versioned-secret", f"synthetic-version-{index}")
            self.client.set_secret(f"deleted-{index}", f"synthetic-deleted-{index}")
            self.client.begin_delete_secret(f"deleted-{index}").wait()

        names = [item.name for item in self.client.list_properties_of_secrets(max_page_size=2)]
        self.assertCountEqual(names, [f"active-{index}" for index in range(30)] + ["versioned-secret"])
        versions = [
            item.version
            for item in self.client.list_properties_of_secret_versions(
                "versioned-secret", max_page_size=2
            )
        ]
        self.assertEqual(len(versions), 30)
        deleted = [item.name for item in self.client.list_deleted_secrets(max_page_size=2)]
        self.assertCountEqual(deleted, [f"deleted-{index}" for index in range(30)])

    def test_python_wrong_typed_secret_properties(self):
        stored = self.client.set_secret("sample-secret", "synthetic",
                                        content_type="text/plain", tags={"purpose": "test"})
        version = stored.properties.version
        refused = [
            ("contentType", {"content_type": 7}),
            ("attributes.enabled", {"enabled": "false"}),
            ("tags", {"tags": {"count": 1}}),
        ]
        accepted = []
        for name, change in refused:
            operations = {
                "Set Secret": lambda: self.client.set_secret("refused-secret", "synthetic", **change),
                "Update Secret": lambda: self.client.update_secret_properties(
                    "sample-secret", version, **change),
            }
            for operation, call in operations.items():
                try:
                    call()
                except HttpResponseError as error:
                    self.assertEqual((error.status_code, error.error.code), (400, "BadParameter"))
                    self.assertTrue(error.error.message.startswith(
                        f"Property {name} has invalid value."), error.error.message)
                else:
                    accepted.append(f"{operation} {name}")
        self.assertEqual(accepted, [])
        # The released client sent each value as given, without converting it.
        bodies = [(item["request"]["method"], json.loads(item["request"]["body"]))
                  for item in EXCHANGES.exchanges if item["response"]["status"] == 400]
        self.assertEqual([method for method, _ in bodies], ["PUT", "PATCH"] * len(refused))
        self.assertEqual(
            [(body.get("contentType"), body.get("attributes", {}).get("enabled"), body.get("tags"))
             for _, body in bodies],
            [(7, None, None)] * 2 + [(None, "false", None)] * 2 + [(None, None, {"count": 1})] * 2)
        with self.assertRaises(ResourceNotFoundError):
            self.client.get_secret("refused-secret")
        read = self.client.get_secret("sample-secret")
        self.assertEqual(
            (read.properties.version, read.properties.content_type, read.properties.enabled,
             read.properties.tags, read.properties.updated_on),
            (version, "text/plain", True, {"purpose": "test"}, stored.properties.updated_on))

    def test_python_enumerate_secret_pages(self):
        expected_versions = []
        for index in range(5):
            if index < 4:
                self.client.set_secret(f"active-{index}", f"synthetic-active-{index}")
            expected_versions.append(self.client.set_secret(
                "versioned-secret", f"synthetic-version-{index}").properties.version)
            self.client.set_secret(f"deleted-{index}", f"synthetic-deleted-{index}")
            self.client.begin_delete_secret(f"deleted-{index}").wait()
        self.observer.calls.clear()
        for collection, attribute, expected in [
            (self.client.list_properties_of_secrets(max_page_size=2), "name",
             [f"active-{index}" for index in range(4)] + ["versioned-secret"]),
            (self.client.list_properties_of_secret_versions("versioned-secret", max_page_size=2),
             "version", expected_versions),
            (self.client.list_deleted_secrets(max_page_size=2), "name",
             [f"deleted-{index}" for index in range(5)]),
        ]:
            identities = []
            start = len(self.observer.calls)
            for page in collection.by_page():
                items = list(page)
                self.assertLessEqual(len(items), 2)
                identities.extend(getattr(item, attribute) for item in items)
            self.assertCountEqual(identities, expected)
            calls = self.observer.calls[start:]
            self.assertTrue(calls)
            for call in calls:
                self.assertEqual(call["query"]["maxresults"], ["2"])
                self.assertEqual(call["status"], 200)
                self.assertLessEqual(call["page_count"], 2)
                self.assertFalse(call["list_values"])
                if call["next"]:
                    self.assertEqual(origin(call["next"]), origin(self.vault))
            self.assertFalse(calls[-1]["next"])

    def soft_delete(self, version):
        self.assertEqual(secrets_version, "4.7.0" if version == "7.4" else "4.12.0")
        with self.make_client(version) as client:
            originals = self.seed(client)
            client.set_secret("other-secret", "synthetic-other")
            deleted = client.begin_delete_secret("sample-secret").result()
            self.assertIsNotNone(deleted.recovery_id)
            client.begin_delete_secret("other-secret").wait()
            self.assertEqual(client.get_deleted_secret("sample-secret").name, "sample-secret")
            names = []
            for page in client.list_deleted_secrets(max_page_size=1).by_page():
                items = list(page)
                self.assertLessEqual(len(items), 1)
                names.extend(item.name for item in items)
            self.assertCountEqual(names, ["sample-secret", "other-secret"])
            client.begin_recover_deleted_secret("sample-secret").wait()
            for original in originals:
                self.assertEqual(client.get_secret(original.name, original.properties.version).value,
                                 original.value)
            client.begin_delete_secret("sample-secret").wait()
            client.purge_deleted_secret("sample-secret")
            self.assertEqual(list(client.list_properties_of_secrets()), [])
            self.assertEqual([item.name for item in client.list_deleted_secrets()], ["other-secret"])
            self.assertTrue(all(call["status"] in [200, 204, 401] for call in self.observer.calls))
            self.assertTrue(all(call["empty"] for call in self.observer.calls if call["status"] == 204))
            self.assertFalse(any(call.get("list_values") for call in self.observer.calls))

    def test_soft_delete_lifecycle_legacy(self):
        self.soft_delete("7.4")

    def test_soft_delete_lifecycle_current(self):
        self.soft_delete(None)

    def backup(self, version):
        self.assertEqual(secrets_version, "4.7.0" if version == "7.4" else "4.12.0")
        with self.make_client(version) as client:
            originals = self.seed(client)
            backup = client.backup_secret("sample-secret")
            self.assertTrue(backup)
            client.begin_delete_secret("sample-secret").wait()
            client.purge_deleted_secret("sample-secret")
            client.restore_secret_backup(backup)
            for original in originals:
                read = client.get_secret(original.name, original.properties.version)
                self.assertEqual((read.value, read.properties.tags, read.properties.content_type),
                                 (original.value, original.properties.tags, original.properties.content_type))
            self.assertTrue(all(call["status"] in [200, 204, 401] for call in self.observer.calls))
            self.assertTrue(all(call["empty"] for call in self.observer.calls if call["status"] == 204))

    def test_backup_restore_legacy(self):
        self.backup("7.4")

    def test_backup_restore_current(self):
        self.backup(None)

    def test_missing_secret_client_error(self):
        with self.assertRaises(ResourceNotFoundError) as error:
            self.client.get_secret("absent-secret")
        self.assertEqual(error.exception.status_code, 404)
        self.assertEqual(error.exception.error.code, "SecretNotFound")
        self.assertIsInstance(error.exception.error.message, str)
        headers = {}
        self.client.set_secret(
            "present-secret",
            "synthetic-present",
            raw_response_hook=lambda response: headers.update(response.http_response.headers),
        )
        self.assertEqual(self.client.get_secret("present-secret").value, "synthetic-present")
        self.assertTrue(headers.get("x-ms-request-id"))
        self.assertEqual(
            [item.name for item in self.client.list_properties_of_secrets()],
            ["present-secret"],
        )

    def test_disabled_secret_and_property_update(self):
        secret = self.client.set_secret("sample-secret", "synthetic-disabled")
        version = secret.properties.version
        self.client.update_secret_properties("sample-secret", version, enabled=False)
        with self.assertRaises(HttpResponseError) as error:
            self.client.get_secret("sample-secret", version)
        self.assertEqual(error.exception.status_code, 403)
        self.assertEqual(error.exception.error.code, "Forbidden")
        self.client.update_secret_properties("sample-secret", version, enabled=True)
        self.assertEqual(self.client.get_secret("sample-secret", version).value, secret.value)
        self.assertEqual([item.version for item in self.client.list_properties_of_secret_versions("sample-secret")],
                         [version])

    def test_get_outside_secret_validity_window(self):
        from datetime import datetime, timezone
        for name, properties in [
            ("expired-secret", {"expires_on": datetime.fromtimestamp(TIME - 3600, timezone.utc)}),
            ("future-secret", {"not_before": datetime.fromtimestamp(TIME + 3600, timezone.utc)}),
        ]:
            secret = self.client.set_secret(name, "synthetic-validity", **properties)
            for version in [None, secret.properties.version]:
                read = self.client.get_secret(name, version)
                self.assertEqual(read.value, secret.value)
                for attribute, expected in properties.items():
                    self.assertEqual(getattr(read.properties, attribute), expected)

    def test_https_challenge_restores_write_content(self):
        headers = {}
        self.client.set_secret(
            "sample-secret", "synthetic-challenge", content_type="text/plain",
            tags={"purpose": "acceptance"},
            raw_response_hook=lambda response: headers.update(response.http_response.headers))
        self.assertTrue(headers.get("x-ms-request-id"))
        writes = [call for call in self.observer.calls if call["method"] == "PUT"]
        self.assertGreaterEqual(len(writes), 2)
        self.assertEqual((writes[0]["authenticated"], writes[0]["content"], writes[0]["status"]),
                         (False, False, 401))
        self.assertTrue(writes[0]["challenge"].lower().startswith("bearer "))
        self.assertIn("authorization=", writes[0]["challenge"])
        self.assertIn(f'resource="{self.audience}"', writes[0]["challenge"])
        self.assertEqual((writes[-1]["authenticated"], writes[-1]["content"], writes[-1]["status"]),
                         (True, True, 200))
        read = self.client.get_secret("sample-secret")
        self.assertEqual((read.value, read.properties.content_type, read.properties.tags),
                         ("synthetic-challenge", "text/plain", {"purpose": "acceptance"}))
        self.assertEqual(len(list(self.client.list_properties_of_secret_versions("sample-secret"))), 1)
        stats = self.http.get(self.authority + "stats", timeout=10).json()
        self.assertIn(f"{self.audience}/.default", stats["scopes"])

    def test_default_challenge_verification_needs_a_subdomain_host(self):
        kwargs = {"connection_verify": self.trust, "transport": self.observer,
                  "retry_total": 3, "retry_status": 3}
        client = SecretClient(self.vault, self.credential, **kwargs)
        self.addCleanup(client.close)
        written = client.set_secret("sample-secret", "synthetic-own-host-challenge")
        self.assertEqual(written.value, "synthetic-own-host-challenge")

    def test_accepted_version_two_token_through_discovery(self):
        self.client.set_secret("sample-secret", "synthetic-discovery")
        response = self.call("GET", "/secrets/sample-secret", token=self.mint(aud=self.audience))
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json()["value"], "synthetic-discovery")
        stats = self.http.get(self.authority + "stats", timeout=10).json()["requests"]
        self.assertGreater(stats[f"/{TENANT}/v2.0/.well-known/openid-configuration"], 0)
        self.assertGreater(stats[f"/{TENANT}/discovery/v2.0/keys"], 0)

    def test_version_one_access_token(self):
        self.client.set_secret("sample-secret", "synthetic-v1")
        for audience in [self.audience, "cfa8b339-82a2-471a-a3c9-0fc0be7a4093"]:
            response = self.call("GET", "/secrets/sample-secret", token=self.mint(
                ver="1.0", iss=f"https://sts.windows.net/{TENANT}/", appid=APPLICATION,
                azp=None, aud=audience))
            self.assertEqual(response.status_code, 200)
            self.assertEqual(response.json()["value"], "synthetic-v1")

    def test_key_vault_audience_alias(self):
        self.client.set_secret("sample-secret", "synthetic-audience")
        for audience in [
            self.audience,
            "cfa8b339-82a2-471a-a3c9-0fc0be7a4093",
        ]:
            response = self.call(
                "GET", "/secrets/sample-secret", token=self.mint(aud=audience)
            )
            self.assertEqual(response.status_code, 200)
            self.assertEqual(response.json()["value"], "synthetic-audience")
        rejected = self.call(
            "GET", "/secrets/sample-secret", token=self.mint(aud="https://invalid.example")
        )
        self.assertEqual(rejected.status_code, 401)
        self.assertEqual(self.client.get_secret("sample-secret").value, "synthetic-audience")

    def test_python_unsupported_api_version_error(self):
        client = self.make_client("7.1")
        self.addCleanup(client.close)
        with self.assertRaises(HttpResponseError) as error:
            client.set_secret("unsupported-write", "never-stored")
        self.assertEqual(error.exception.status_code, 400)
        self.assertEqual(error.exception.error.code, "BadParameter")
        self.assertEqual(
            error.exception.error.message,
            "Azure Double doesn't serve api-version 7.1. It serves 7.4, 7.5 and 2026-04-01, the newest.",
        )
        with self.assertRaises(ResourceNotFoundError):
            self.client.get_secret("unsupported-write")

    def test_python_unconfigured_vault_name_is_misdirected(self):
        # A name the listener's certificate covers and its origin doesn't name: the test host
        # certificate covers localhost, and the installation root covers *.vault.azure-double.localhost.
        vault = urlparse(self.vault)
        other = "fabrikam.vault.azure-double.localhost" if vault.hostname == "localhost" else "localhost"
        client = self.make_client_at(f"https://{other}:{vault.port}/")
        self.addCleanup(client.close)
        with self.assertRaises(HttpResponseError) as error:
            client.set_secret("misdirected-write", "never-stored")
        self.assertEqual(error.exception.status_code, 421)
        self.assertEqual(error.exception.response.text(),
                         f"Misdirected request: this listener doesn't serve {other}. "
                         f"It serves {vault.hostname}.\n")
        with self.assertRaises(ResourceNotFoundError):
            self.client.get_secret("misdirected-write")
        self.client.set_secret("configured-write", "synthetic-configured")
        self.assertEqual(self.client.get_secret("configured-write").value, "synthetic-configured")

    def test_python_wildcard_vault_names(self):
        # The product's own certificate covers every name under the wildcard, and the client keeps
        # its default challenge-resource verification.
        state = Path(self.scratch.name) / "wildcard"
        state.mkdir()
        endpoints, root = self.start_product("https://*.vault.azure-double.localhost:0", str(state))
        port = urlparse(endpoints["keyVault"]).port
        portal = endpoints["portal"]
        trust = str(state / "public-roots.pem")
        Path(trust).write_text(root + self.issuer_root.read_text(encoding="ascii"), encoding="ascii")
        http = local_session()
        http.verify = trust
        self.addCleanup(http.close)
        response = http.post(portal + "api/management/tenants", json={"document": self.tenant}, timeout=10)
        self.assertEqual(response.status_code, 200)
        response = http.put(portal + "api/management/key-vault/configuration",
                            json={"document": dict(self.configuration, vaultName="contoso")}, timeout=10)
        self.assertEqual(response.status_code, 200, response.text)

        def client_at(name):
            transport = RequestsTransport(
                session=local_session(), session_owner=True, connection_verify=trust)
            client = SecretClient(f"https://{name}:{port}/", self.credential, transport=transport,
                                  connection_verify=trust, retry_total=3, retry_status=3)
            self.addCleanup(client.close)
            return client

        configured = client_at("contoso.vault.azure-double.localhost")
        stored = configured.set_secret("wildcard-write", "synthetic-wildcard")
        self.assertEqual(stored.id.split("/secrets/")[0], f"https://contoso.vault.azure-double.localhost:{port}")
        self.assertEqual(configured.get_secret("wildcard-write").value, "synthetic-wildcard")
        with self.assertRaises(HttpResponseError) as error:
            client_at("fabrikam.vault.azure-double.localhost").set_secret("misdirected-write", "never-stored")
        self.assertEqual(error.exception.status_code, 421)
        self.assertEqual(error.exception.response.text(),
                         "Misdirected request: this listener doesn't serve fabrikam.vault.azure-double.localhost. "
                         "It serves contoso.vault.azure-double.localhost.\n")
        with self.assertRaises(ResourceNotFoundError):
            configured.get_secret("misdirected-write")

    def test_malformed_backup_error(self):
        with self.assertRaises(HttpResponseError) as error:
            self.client.restore_secret_backup(b"synthetic-not-a-backup")
        self.assertEqual(error.exception.status_code, 400)
        self.assertEqual(error.exception.error.code, "Malformed backup blob")
        self.assertEqual(list(self.client.list_properties_of_secrets()), [])

    def operation_requests(self):
        token = self.mint(aud=self.audience)
        active = self.call("PUT", "/secrets/sample-secret", {"value": "synthetic-permissions"}, token)
        self.assertEqual(active.status_code, 200)
        version = active.json()["id"].rsplit("/", 1)[1]
        backup = self.call("POST", "/secrets/sample-secret/backup", {}, token).json()
        self.assertEqual(self.call("PUT", "/secrets/deleted-secret", {"value": "synthetic-deleted"}, token).status_code, 200)
        self.assertEqual(self.call("DELETE", "/secrets/deleted-secret", token=token).status_code, 200)
        return [
            ("PUT", "/secrets/new-secret", {"value": "synthetic-new"}, "set", 200),
            ("GET", "/secrets/sample-secret", None, "get", 200),
            ("GET", "/secrets", None, "list", 200),
            ("GET", "/secrets/sample-secret/versions", None, "list", 200),
            ("PATCH", f"/secrets/sample-secret/{version}", {"tags": {"purpose": "changed"}}, "set", 200),
            ("DELETE", "/secrets/sample-secret", None, "delete", 200),
            ("GET", "/deletedsecrets/deleted-secret", None, "get", 200),
            ("GET", "/deletedsecrets", None, "list", 200),
            ("POST", "/deletedsecrets/deleted-secret/recover", {}, "recover", 200),
            ("DELETE", "/deletedsecrets/deleted-secret", None, "purge", 204),
            ("POST", "/secrets/sample-secret/backup", {}, "backup", 200),
            ("POST", "/secrets/restore", backup, "restore", 200),
        ]

    def snapshot(self):
        observer = next(principal for principal, permissions in self.configuration["grants"].items()
                        if all(permission in permissions for permission in PERMISSIONS))
        token = self.mint(aud=self.audience, **({"oid": USER} if observer == USER else {}))
        active = self.call("GET", "/secrets", token=token).json()
        deleted = self.call("GET", "/deletedsecrets", token=token).json()
        values = []
        for item in active["value"]:
            path = urlparse(item["id"]).path
            response = self.call("GET", path, token=token)
            self.assertEqual(response.status_code, 200)
            values.append(response.json())
        return active, deleted, values

    def test_rejected_bearer_tokens_do_not_mutate(self):
        baseline = self.client.set_secret("sample-secret", "synthetic-baseline")
        self.assertEqual(self.client.get_secret(baseline.name).value, baseline.value)
        good = self.mint(aud=self.audience)
        forged = good.rsplit(".", 1)[0] + "." + base64.urlsafe_b64encode(bytes(256)).decode().rstrip("=")
        tokens = [None, "malformed-bearer", self.mint(aud="https://invalid.example"), forged,
                  self.mint(iss="https://invalid.example"), self.mint(tid=str(uuid.uuid4())),
                  self.mint(exp=TIME - 1), self.mint(nbf=TIME + 1)]
        for index in range(12):
            method, path, body, _, status = self.operation_requests()[index]
            for token in tokens:
                with self.subTest(method=method, path=path):
                    before = self.snapshot()
                    response = self.call(method, path, body, token)
                    self.assertEqual(response.status_code, 401)
                    self.assertTrue(response.headers["WWW-Authenticate"].lower().startswith("bearer "))
                    self.assertIn("authorization=", response.headers["WWW-Authenticate"])
                    self.assertIn(f'resource="{self.audience}"', response.headers["WWW-Authenticate"])
                    self.assertIsInstance(response.json()["error"]["message"], str)
                    self.assertNotIn("synthetic-", response.text)
                    self.assertEqual(self.snapshot(), before)
            if index == 11:
                self.assertEqual(self.call("DELETE", "/secrets/sample-secret", token=good).status_code, 200)
                self.assertEqual(self.call("DELETE", "/deletedsecrets/sample-secret", token=good).status_code, 204)
            self.assertEqual(self.call(method, path, body, good).status_code, status)

    def test_operation_permissions_and_principal_grants(self):
        for principal, grant, claims in [
            (USER, USER, {"oid": USER}), (PRINCIPAL, PRINCIPAL, {}),
            (USER, GROUP, {"oid": USER}),
        ]:
            for index in range(12):
                self.configure({PRINCIPAL: PERMISSIONS, USER: PERMISSIONS})
                operation = self.operation_requests()[index]
                method, path, body, permission, status = operation
                self.configure({PRINCIPAL: PERMISSIONS} if principal == USER else {USER: PERMISSIONS})
                token = self.mint(aud=self.audience, **claims)
                before = self.snapshot()
                response = self.call(method, path, body, token)
                self.assertEqual(response.status_code, 403)
                self.assertIsInstance(response.json()["error"]["message"], str)
                self.assertNotIn("synthetic-", response.text)
                self.assertEqual(self.snapshot(), before)
                if principal == PRINCIPAL:
                    self.configure({USER: PERMISSIONS, APPLICATION: [permission]})
                    self.assertEqual(self.call(method, path, body, token).status_code, 403)
                if index == 11:
                    observer = self.mint(aud=self.audience, oid=USER) if principal == PRINCIPAL else self.mint(aud=self.audience)
                    self.assertEqual(self.call("DELETE", "/secrets/sample-secret", token=observer).status_code, 200)
                    self.assertEqual(self.call("DELETE", "/deletedsecrets/sample-secret", token=observer).status_code, 204)
                self.configure({PRINCIPAL: PERMISSIONS, grant: [permission]} if principal == USER
                               else {USER: PERMISSIONS, grant: [permission]})
                self.assertEqual(self.call(method, path, body, token).status_code, status)
        self.configure({PRINCIPAL: ["list"], USER: PERMISSIONS})
        token = self.mint(aud=self.audience)
        self.assertEqual(self.call("GET", "/secrets", token=token).status_code, 200)
        self.assertEqual(self.call("GET", "/secrets/sample-secret", token=token).status_code, 403)

    def fault(self, status, path):
        name = "fault-" + uuid.uuid4().hex
        subprocess.run([
            os.environ.get("AZURE_DOUBLE_BIN", "azure-double"), "fault", "set",
            "--name", name, "--host", "keyVault", "--path", path, "--method", "GET",
            "--status", str(status), "--count", "1000", "--retry-after", "1",
            "--body", '{"error":{"code":"SyntheticFault","message":"Injected test fault."}}',
            "--portal", self.portal, "--output", "json",
        ], check=True, capture_output=True, text=True, timeout=30)
        response = self.http.get(self.portal + "api/management/faults/" + name, timeout=10)
        self.assertEqual(response.status_code, 200)
        return name, response.headers["ETag"]

    def remove_fault(self, rule):
        name, _ = rule
        current = self.http.get(self.portal + "api/management/faults/" + name, timeout=10)
        self.assertEqual(current.status_code, 200)
        response = self.http.delete(self.portal + "api/management/faults/" + name,
                                    headers={"If-Match": current.headers["ETag"]}, json={}, timeout=10)
        self.assertEqual(response.status_code, 204)

    def test_python_retries_transient_reads(self):
        original = self.client.set_secret("sample-secret", "synthetic-retries",
                                         content_type="text/plain", tags={"purpose": "retry"})
        self.client.get_secret("sample-secret")
        for status in [429, 503]:
            rule = self.fault(status, "/secrets/sample-secret/")
            self.observer.calls.clear()
            result = []
            failures = []
            def read():
                try:
                    result.append(self.client.get_secret("sample-secret"))
                except Exception as error:
                    failures.append(error)
            worker = threading.Thread(target=read)
            worker.start()
            deadline = time.monotonic() + 10
            while not any("status" in call for call in self.observer.calls) and time.monotonic() < deadline:
                time.sleep(0.01)
            try:
                self.assertTrue(self.observer.calls)
                self.assertEqual(self.observer.calls[0]["status"], status)
                self.assertEqual(self.observer.calls[0]["retry_after"], "1")
            finally:
                self.remove_fault(rule)
            worker.join(timeout=30)
            self.assertFalse(worker.is_alive())
            self.assertEqual(failures, [])
            self.assertEqual(result[0].value, "synthetic-retries")
            self.assertEqual((result[0].properties.version, result[0].properties.tags,
                              result[0].properties.content_type),
                             (original.properties.version, original.properties.tags,
                              original.properties.content_type))
            self.assertEqual([item.version for item in self.client.list_properties_of_secret_versions(
                original.name)], [original.properties.version])
            self.assertTrue(any(call["status"] == 200 for call in self.observer.calls))

    def test_python_retry_read_without_mutation(self):
        self.test_python_retries_transient_reads()

    def test_python_https_and_http_authentication(self):
        self.test_https_challenge_restores_write_content()
        self.assertEqual(self.http.get(self.portal, timeout=10).url, self.portal)
        self.observer.calls.clear()
        http_client = SecretClient(
            self.portal,
            self.credential,
            transport=self.observer,
        )
        self.addCleanup(http_client.close)
        with self.assertRaises(Exception):
            http_client.get_secret("sample-secret")
        self.assertFalse(any(call["authenticated"] for call in self.observer.calls))

    def test_python_challenge_at_a_vault_name(self):
        """The configured vault at `<vault>.vault.<suffix>` challenges for
        `https://vault.<suffix>:<port>`, as a public vault at `<vault>.vault.azure.net` challenges
        for `https://vault.azure.net`, under the default with a wildcard Key Vault origin and under
        Azure Double's own cloud. The released client keeps its default challenge-resource
        verification and requests a token for that resource from the test issuer, then sets and
        reads a secret."""
        for suffix, options in [
            ("azure-double.localhost", []),
            ("team.localhost", ["--addressing", "named", "--name-suffix", "team.localhost"]),
        ]:
            with self.subTest(suffix=suffix):
                state = tempfile.mkdtemp(prefix=f"{suffix}-", dir=self.scratch.name)
                endpoints, root = self.start_product(
                    f"https://*.vault.{suffix}:0", state, options=options)
                port = urlparse(endpoints["keyVault"]).port
                self.assertEqual(endpoints["keyVault"], f"https://*.vault.{suffix}:{port}/")
                trust = str(Path(state) / "public-roots.pem")
                Path(trust).write_text(
                    root + self.issuer_root.read_text(encoding="ascii"), encoding="ascii")
                with local_session() as http:
                    http.verify = trust
                    response = http.post(endpoints["portal"] + "api/management/tenants",
                                         json={"document": self.tenant}, timeout=10)
                    self.assertEqual(response.status_code, 200, response.text)
                    response = http.put(
                        endpoints["portal"] + "api/management/key-vault/configuration",
                        json={"document": dict(self.configuration, vaultName="contoso")},
                        timeout=10)
                    self.assertEqual(response.status_code, 200, response.text)
                resource = f"https://vault.{suffix}:{port}"
                vault = f"https://contoso.vault.{suffix}:{port}/"
                observer = Observe(trust)
                with SecretClient(vault, self.credential, connection_verify=trust,
                                  transport=observer) as client:
                    client.set_secret("sample-secret", "synthetic-vault-name")
                    read = client.get_secret("sample-secret")
                self.assertEqual(read.value, "synthetic-vault-name")
                self.assertTrue(read.id.startswith(vault + "secrets/sample-secret/"), read.id)
                challenges = [call["challenge"] for call in observer.calls if call["status"] == 401]
                self.assertTrue(challenges)
                for challenge in challenges:
                    self.assertIn(f'resource="{resource}"', challenge)
                stats = self.http.get(self.authority + "stats", timeout=10).json()
                self.assertIn(f"{resource}/.default", stats["scopes"])

    def test_python_delete_recover_polling(self):
        for status in [404, 403]:
            self.client.set_secret("sample-secret", "synthetic-polling")
            for operation, path in [
                (self.client.begin_delete_secret, "/deletedsecrets/sample-secret"),
                (self.client.begin_recover_deleted_secret, "/secrets/sample-secret/"),
            ]:
                rule = self.fault(status, path)
                poller = operation("sample-secret")
                self.assertEqual(poller.result().name, "sample-secret")
                self.observer.calls.clear()
                done = threading.Event()
                failure = []

                def wait():
                    try:
                        poller.wait()
                    except Exception as error:
                        failure.append(error)
                    finally:
                        done.set()

                worker = threading.Thread(target=wait)
                worker.start()
                deadline = time.monotonic() + 10
                while not self.observer.calls and time.monotonic() < deadline:
                    time.sleep(0.01)
                self.assertTrue(self.observer.calls)
                if status == 404:
                    self.assertFalse(done.is_set())
                else:
                    self.assertTrue(done.wait(10))
                self.remove_fault(rule)
                worker.join(timeout=15)
                self.assertTrue(done.is_set())
                self.assertEqual(failure, [])
        self.assertTrue(all("Azure-AsyncOperation" not in call for call in self.observer.calls))

    def test_purge_protection_preserves_deleted_secret(self):
        self.configure({PRINCIPAL: PERMISSIONS})
        self.configuration["purgeProtection"] = True
        self.configure()
        secret = self.client.set_secret("sample-protected", "synthetic-protected")
        self.client.begin_delete_secret(secret.name).wait()
        with self.assertRaises(HttpResponseError):
            self.client.purge_deleted_secret(secret.name)
        deleted = self.client.get_deleted_secret(secret.name)
        self.assertEqual(deleted.name, secret.name)
        self.assertEqual(deleted.properties.version, secret.properties.version)
        self.assertEqual(int(deleted.deleted_date.timestamp()), TIME)
        self.assertEqual(int(deleted.scheduled_purge_date.timestamp()), TIME + 90 * 86400)
        self.client.begin_recover_deleted_secret(secret.name).wait()
        self.assertEqual(self.client.get_secret(secret.name, secret.properties.version).value,
                         "synthetic-protected")

    def register_certificate_client(self, certificate):
        """Import a fictional tenant whose application registers only the public `certificate`,
        then point the vault at the product's own authority and grant the client set and get."""
        document = {
            "organization": {"id": CERTIFICATE_TENANT, "displayName": "Synthetic Certificate Tenant",
                             "verifiedDomains": [{"name": "certificate.example", "isDefault": True}]},
            "applications": [{
                "id": "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "appId": CERTIFICATE_CLIENT,
                "displayName": "Synthetic Certificate Client",
                "keyCredentials": [{"keyId": "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
                                    "type": "AsymmetricX509Cert", "usage": "Verify",
                                    "key": base64.b64encode(certificate).decode("ascii")}]}],
            "servicePrincipals": [
                {"id": CERTIFICATE_PRINCIPAL, "appId": CERTIFICATE_CLIENT,
                 "displayName": "Synthetic Certificate Client"},
                {"id": "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
                 "appId": "cfa8b339-82a2-471a-a3c9-0fc0be7a4093", "displayName": "Synthetic Key Vault",
                 "servicePrincipalNames": [self.audience]}],
        }
        response = self.http.post(self.portal + "api/management/tenants", json={"document": document}, timeout=10)
        self.assertEqual(response.status_code, 200)
        self.configuration = {
            "tenant": CERTIFICATE_TENANT, "authority": self.sign_in,
            "grants": {CERTIFICATE_PRINCIPAL: ["set", "get"]},
        }
        self.configure()

    def certificate_client(self, pem, authority):
        """A Secrets client whose released certificate credential, with its production defaults,
        signs in at `authority`."""
        sign_in = Observe(self.trust)
        credential = CertificateCredential(
            CERTIFICATE_TENANT, CERTIFICATE_CLIENT, certificate_data=pem, authority=authority,
            transport=sign_in, connection_verify=self.trust)
        self.addCleanup(credential.close)
        vault = Observe(self.trust)
        client = SecretClient(self.vault, credential, connection_verify=self.trust, transport=vault)
        self.addCleanup(client.close)
        return client, sign_in, vault

    def test_python_certificate_needs_instance_discovery(self):
        """MSAL for Python 1.40.0 sends its first request for the product's authority to Microsoft
        Entra instance discovery at login.microsoftonline.com, which the loopback-only transport
        refuses. Under a dstsv2 path, it reads an OpenID Connect discovery document that the
        product answers with 501. Neither route reaches a token request."""
        pem, der = throwaway_certificate()
        self.register_certificate_client(der)
        origin = self.sign_in.rstrip("/")
        tenant = f"/{CERTIFICATE_TENANT}"
        routes = (
            (origin, ("login.microsoftonline.com", "/common/discovery/instance", {
                "authorization_endpoint": [f"https://localhost{tenant}/oauth2/v2.0/authorize"],
                "api-version": ["1.0"]}, None)),
            (origin + "/dstsv2", ("localhost", f"/dstsv2{tenant}/.well-known/openid-configuration", {}, 501)),
        )
        for authority, request in routes:
            with self.subTest(authority=authority):
                client, sign_in, vault = self.certificate_client(pem, authority)
                with self.assertRaises(ClientAuthenticationError):
                    client.set_secret("certificate-secret", "synthetic-certificate")
                self.assertEqual([(call["method"], call["scheme"], call["host"], call["path"],
                                   call["query"], call.get("status")) for call in sign_in.calls],
                                 [("GET", "https", *request)])
                self.assertFalse(any(call["authenticated"] for call in vault.calls))
                for call in sign_in.calls:
                    port = f":{call['port']}" if call["port"] else ""
                    evidence = {
                        "destination": f"{call['scheme']}://{call['host']}{port}", "method": call["method"],
                        "path": call["path"].replace(tenant, "/{tenant}"), "status": call.get("status"),
                        "authenticated": call["authenticated"],
                    }
                    print(f"request-evidence: {json.dumps(evidence)}")


if __name__ == "__main__":
    unittest.main()
