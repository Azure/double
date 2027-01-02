"""User-assigned managed identities through the synchronous Azure SDK on an isolated network."""

from importlib.metadata import version
from pathlib import Path
import sys
import unittest
from urllib.parse import parse_qs, urlsplit
from uuid import UUID, uuid4

from azure.core.exceptions import HttpResponseError, ResourceNotFoundError
from azure.core.pipeline.transport import RequestsTransport
from azure.identity import ClientSecretCredential
from azure.mgmt.msi import ManagedServiceIdentityClient
from azure.mgmt.resource.resources import ResourceManagementClient
import requests

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "arm"))
from locations_product import Product, SCOPE, Tenant


class Identities(unittest.TestCase):
    def setUp(self):
        for pin in Path(__file__).with_name("requirements.txt").read_text().splitlines():
            package, release = pin.split("==")
            self.assertEqual(version(package), release)
        self.subscription = str(uuid4())
        self.tenant = Tenant(str(uuid4()), {self.subscription: "Local"})
        self.product = self.enterContext(Product(self.tenant))
        self.credential = self.enterContext(ClientSecretCredential(
            self.tenant.id, self.tenant.client, self.tenant.secret,
            authority=self.product.endpoints["authority"].rstrip("/"),
            # WARNING: Don't keep this setting in production code. It turns off authority
            # validation, so the client doesn't confirm that its sign-in server is a genuine
            # Microsoft one. It's off here only because the client can't validate Azure
            # Double's authority:
            # https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
            # and https://github.com/Azure/double/issues/986
            disable_instance_discovery=True,
            transport=self.transport()))
        self.calls = []

        def client(cls, **options):
            return self.enterContext(cls(
                self.credential, self.subscription, base_url=self.product.arm,
                credential_scopes=[SCOPE], transport=self.transport(self.observe), **options))

        groups = client(ResourceManagementClient, api_version="2024-11-01").resource_groups
        for name in ("workers", "archive"):
            groups.create_or_update(name, {"location": "westus"})
        msi = client(ManagedServiceIdentityClient)
        self.identities = msi.user_assigned_identities
        self.credentials = msi.federated_identity_credentials
        self.calls.clear()

    def transport(self, observer=None):
        session = self.enterContext(requests.Session())
        session.trust_env = False
        if observer:
            session.hooks["response"].append(observer)
        return RequestsTransport(session=session, connection_verify=str(self.product.root))

    def observe(self, response, **kwargs):
        url = urlsplit(response.request.url)
        self.assertTrue(response.request.url.startswith(self.product.arm + "/"))
        if "/providers/microsoft.managedidentity/" in url.path.lower():
            self.assertEqual(parse_qs(url.query)["api-version"], ["2024-11-30"])
            link = response.json().get("nextLink") if response.request.method == "GET" else None
            self.calls.append(
                (response.request.method, response.status_code, response.request.url, link))

    def create(self, name, group="workers"):
        return self.identities.create_or_update(group, name, {"location": "westus"})

    def check_identity(self, identity, name, tags):
        self.assertEqual(identity.id.lower(), (
            f"/subscriptions/{self.subscription}/resourceGroups/workers/providers/"
            f"Microsoft.ManagedIdentity/userAssignedIdentities/{name}").lower())
        self.assertEqual(identity.name, name)
        self.assertEqual(identity.type, "Microsoft.ManagedIdentity/userAssignedIdentities")
        self.assertEqual(identity.location, "westus")
        self.assertEqual(identity.tags, tags)
        self.assertEqual(identity.tenant_id, self.tenant.id)
        self.assertEqual(identity.isolation_scope, "None")
        self.assertNotEqual(UUID(identity.principal_id), UUID(identity.client_id))

    def test_create_and_read(self):
        created = self.create("builder")
        self.assertEqual(self.calls[-1][:2], ("PUT", 201))
        self.check_identity(created, "builder", {})
        read = self.identities.get("workers", "builder")
        self.assertEqual(self.calls[-1][:2], ("GET", 200))
        self.assertEqual(read.as_dict(), created.as_dict())
        repeated = self.create("builder")
        self.assertEqual(self.calls[-1][:2], ("PUT", 200))
        self.assertEqual(repeated.as_dict(), created.as_dict())

    def test_update_tags(self):
        created = self.create("builder")
        updated = self.identities.update("workers", "builder", {"tags": {"team": "b"}})
        self.assertEqual(self.calls[-1][:2], ("PATCH", 200))
        self.check_identity(updated, "builder", {"team": "b"})
        self.assertEqual(updated.principal_id, created.principal_id)
        self.assertEqual(updated.client_id, created.client_id)

    def test_delete_and_confirm(self):
        self.create("builder")
        self.identities.delete("workers", "builder")
        self.assertEqual(self.calls[-1][:2], ("DELETE", 200))
        with self.assertRaises(ResourceNotFoundError) as raised:
            self.identities.get("workers", "builder")
        self.assertEqual(raised.exception.error.code, "ResourceNotFound")
        self.identities.delete("workers", "builder")
        self.assertEqual(self.calls[-1][:2], ("DELETE", 204))

    def test_list_by_resource_group(self):
        for name in ("builder", "runner"):
            self.create(name)
        self.create("keeper", "archive")
        self.calls.clear()
        names = [item.name for item in self.identities.list_by_resource_group("workers")]
        self.assertCountEqual(names, ["builder", "runner"])
        self.assertEqual([call[:2] for call in self.calls], [("GET", 200)])

    def test_list_by_subscription(self):
        self.create("builder")
        self.create("keeper", "archive")
        self.calls.clear()
        names = [item.name for item in self.identities.list_by_subscription()]
        self.assertCountEqual(names, ["builder", "keeper"])
        self.assertEqual([call[:2] for call in self.calls], [("GET", 200)])

    def test_list_pages(self):
        names = [f"id-{index:03}" for index in range(101)]
        for name in names:
            self.create(name)
        self.calls.clear()
        pages = [list(page) for page in self.identities.list_by_resource_group("workers").by_page()]
        self.assertEqual(len(pages), 2)
        self.assertCountEqual([item.name for page in pages for item in page], names)
        self.assertEqual([call[:2] for call in self.calls], [("GET", 200)] * 2)
        self.assertEqual(self.calls[1][2], self.calls[0][3])
        self.assertFalse(self.calls[1][3])

    def federate(self, name, subject):
        return self.credentials.create_or_update("workers", "builder", name, {"properties": {
            "issuer": "https://issuer.example/v2.0", "subject": subject,
            "audiences": ["api://AzureADTokenExchange"]}})

    def check_credential(self, credential, name, subject):
        self.assertEqual(credential.id.lower(), (
            f"/subscriptions/{self.subscription}/resourceGroups/workers/providers/"
            "Microsoft.ManagedIdentity/userAssignedIdentities/builder/"
            f"federatedIdentityCredentials/{name}").lower())
        self.assertEqual(credential.name, name)
        self.assertEqual(credential.type, (
            "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials"))
        self.assertEqual(credential.issuer, "https://issuer.example/v2.0")
        self.assertEqual(credential.subject, subject)
        self.assertEqual(credential.audiences, ["api://AzureADTokenExchange"])

    def test_federated_create_and_read(self):
        self.create("builder")
        created = self.federate("github", "repo:a")
        self.assertEqual(self.calls[-1][:2], ("PUT", 201))
        self.check_credential(created, "github", "repo:a")
        read = self.credentials.get("workers", "builder", "github")
        self.assertEqual(self.calls[-1][:2], ("GET", 200))
        self.assertEqual(read.as_dict(), created.as_dict())

    def test_federated_update(self):
        self.create("builder")
        self.federate("github", "repo:a")
        updated = self.federate("github", "repo:b")
        self.assertEqual(self.calls[-1][:2], ("PUT", 200))
        self.check_credential(updated, "github", "repo:b")

    def test_federated_delete_and_confirm(self):
        self.create("builder")
        self.federate("github", "repo:a")
        self.credentials.delete("workers", "builder", "github")
        self.assertEqual(self.calls[-1][:2], ("DELETE", 200))
        with self.assertRaises(ResourceNotFoundError) as raised:
            self.credentials.get("workers", "builder", "github")
        self.assertEqual(raised.exception.error.code, "ResourceNotFound")
        self.credentials.delete("workers", "builder", "github")
        self.assertEqual(self.calls[-1][:2], ("DELETE", 204))

    def test_federated_list_pages(self):
        self.create("builder")
        names = ["one", "two", "three"]
        for name in names:
            self.federate(name, name)
        self.calls.clear()
        pages = [list(page) for page in self.credentials.list("workers", "builder", top=2).by_page()]
        self.assertEqual([[item.name for item in page] for page in pages], [names[:2], names[2:]])
        self.assertEqual([call[:2] for call in self.calls], [("GET", 200)] * 2)
        self.assertEqual(self.calls[1][2], self.calls[0][3])
        self.assertFalse(self.calls[1][3])

    def test_federated_duplicate_is_refused(self):
        self.create("builder")
        self.federate("github", "repo:a")
        with self.assertRaises(HttpResponseError) as raised:
            self.federate("other", "repo:a")
        self.assertEqual(raised.exception.status_code, 400)
        self.assertEqual(raised.exception.error.message, (
            "Issuer and subject combination already exists for this Managed Identity."))
        names = [item.name for item in self.credentials.list("workers", "builder")]
        self.assertEqual(names, ["github"])

    def test_federated_deleted_with_identity(self):
        self.create("builder")
        self.federate("github", "repo:a")
        self.identities.delete("workers", "builder")
        with self.assertRaises(ResourceNotFoundError):
            self.credentials.get("workers", "builder", "github")
        self.create("builder")
        self.assertEqual(list(self.credentials.list("workers", "builder")), [])


if __name__ == "__main__":
    unittest.main()
