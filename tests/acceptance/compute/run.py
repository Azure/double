"""Uniform scale sets through the synchronous Azure SDKs on an isolated network."""

from importlib.metadata import version
import json
from pathlib import Path
import sys
from time import time
import unittest
from urllib.parse import parse_qs, urlsplit
from uuid import uuid4

from azure.core.exceptions import HttpResponseError
from azure.core.pipeline.transport import RequestsTransport
from azure.identity import ClientSecretCredential
from azure.mgmt.compute import ComputeManagementClient
from azure.mgmt.resource.resources import ResourceManagementClient
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import rsa
import jwt
import requests

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "arm"))
from locations_product import Product, SCOPE, Tenant


def uniform(subscription):
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048).public_key()
    public = key.public_bytes(serialization.Encoding.OpenSSH, serialization.PublicFormat.OpenSSH)
    subnet = (f"/subscriptions/{subscription}/resourceGroups/workers/providers/"
              "Microsoft.Network/virtualNetworks/example/subnets/agents")
    nic = {"name": "primary", "properties": {
        "primary": True, "ipConfigurations": [
            {"name": "internal", "properties": {"subnet": {"id": subnet}}}]}}
    profile = {
        "storageProfile": {
            "imageReference": {"publisher": "Canonical", "offer": "0001-com-ubuntu-server-jammy",
                               "sku": "22_04-lts-gen2", "version": "latest"},
            "osDisk": {"caching": "ReadWrite", "managedDisk": {"storageAccountType": "Standard_LRS"},
                       "createOption": "FromImage"}},
        "osProfile": {
            "computerNamePrefix": "agent", "adminUsername": "dev",
            "linuxConfiguration": {
                "disablePasswordAuthentication": True, "ssh": {"publicKeys": [{
                    "path": "/home/dev/.ssh/authorized_keys", "keyData": public.decode("ascii")}]}}},
        "networkProfile": {"networkInterfaceConfigurations": [nic]},
    }
    return {"location": "westus", "sku": {"name": "Standard_DS1_v2", "capacity": 2},
            "tags": {"phase": "blue", "old": "yes"},
            "properties": {"orchestrationMode": "Uniform", "upgradePolicy": {"mode": "Manual"},
                           "virtualMachineProfile": profile}}


def matches_profile(actual, sent):
    if isinstance(sent, dict):
        return all(key in actual and matches_profile(actual[key], value)
                   for key, value in sent.items())
    if isinstance(sent, list):
        return len(actual) == len(sent) and all(matches_profile(a, b) for a, b in zip(actual, sent))
    return actual == sent


class ScaleSets(unittest.TestCase):
    def setUp(self):
        for pin in Path(__file__).with_name("requirements.txt").read_text().splitlines():
            package, release = pin.split("==")
            self.assertEqual(version(package), release)
        self.subscription = str(uuid4())
        tenant = Tenant(str(uuid4()), {self.subscription: "Local"})
        self.tenant_id = tenant.id
        self.product = self.enterContext(Product(tenant))
        self.authority = self.product.endpoints["authority"]
        self.assertTrue(self.authority.startswith("https://localhost:"))
        self.token_endpoint = None
        self.received_token = False
        self.credential = self.enterContext(ClientSecretCredential(
            tenant.id, tenant.client, tenant.secret,
            authority=self.authority.rstrip("/"),
            # WARNING: Don't keep this setting in production code. It turns off authority
            # validation, so the client doesn't confirm that its sign-in server is a genuine
            # Microsoft one. It's off here only because the client can't validate Azure
            # Double's authority:
            # https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
            # and https://github.com/Azure/double/issues/986
            disable_instance_discovery=True,
            transport=self.transport(self.observe_authority)))
        self.calls = []

    def transport(self, observer):
        session = self.enterContext(requests.Session())
        session.trust_env = False
        session.hooks["response"].append(observer)
        return RequestsTransport(session=session, connection_verify=str(self.product.root))

    def observe_authority(self, response, **kwargs):
        request = response.request
        tenant = self.authority + self.tenant_id
        self.assertEqual(response.status_code, 200)
        document = response.json()
        if request.method == "GET":
            self.assertEqual(request.url, tenant + "/v2.0/.well-known/openid-configuration")
            self.assertTrue(document["authorization_endpoint"].startswith(tenant + "/"))
            self.token_endpoint = document["token_endpoint"]
            self.assertEqual(self.token_endpoint, tenant + "/oauth2/v2.0/token")
        else:
            self.assertEqual(request.method, "POST")
            self.assertEqual(request.url, self.token_endpoint)
            body = request.body
            form = parse_qs(body.decode() if isinstance(body, bytes) else body)
            self.assertEqual(form["grant_type"], ["client_credentials"])
            self.assertEqual(form["scope"], [SCOPE])
            self.assertGreater(int(document["expires_in"]), 0)
            self.received_token = bool(document["access_token"])

    def sign_in(self):
        access = self.credential.get_token(SCOPE)
        self.assertGreater(access.expires_on, time())
        self.validate_arm_token(access.token)

    def test_local_arm_sign_in(self):
        self.sign_in()
        self.assertTrue(self.received_token)

    def test_local_tenant_endpoints(self):
        self.sign_in()
        self.assertIsNotNone(self.token_endpoint)
        self.assertTrue(self.received_token)

    def test_verify_local_arm_token(self):
        self.validate_arm_token(self.credential.get_token(SCOPE).token)

    def create_groups(self):
        self.sign_in()

        def client(cls, **options):
            return self.enterContext(cls(
                self.credential, self.subscription, base_url=self.product.arm,
                credential_scopes=[SCOPE], transport=self.transport(self.observe), **options))

        groups = client(ResourceManagementClient, api_version="2024-11-01").resource_groups
        self.groups = groups
        self.sets = client(ComputeManagementClient).virtual_machine_scale_sets
        for name in ("workers", "archive"):
            group = groups.create_or_update(name, {"location": "westus"})
            self.assertEqual(self.calls[-1][0], "PUT")
            self.assertIn(self.calls[-1][1], (200, 201))
            self.assertEqual(group.name.lower(), name)
            expected = f"/subscriptions/{self.subscription}/resourcegroups/{name}"
            self.assertEqual(group.id.lower(), expected)
            self.assertEqual(group.location, "westus")
        self.pool_id = (f"/subscriptions/{self.subscription}/resourceGroups/workers"
                        "/providers/Microsoft.Compute/virtualMachineScaleSets/pool")

    def observe(self, response, **kwargs):
        request = response.request
        self.assertTrue(request.url.startswith(self.product.arm + "/"))
        url = urlsplit(request.url)
        self.assertEqual(url.scheme, "https")
        self.assertTrue(request.headers.get("Authorization", "").startswith("Bearer "))
        if request.method == "PUT" and "/providers/" not in url.path.lower():
            self.validate_arm_token(request.headers["Authorization"].removeprefix("Bearer "))
        expected = "2026-03-01" if "/providers/" in url.path.lower() else "2024-11-01"
        self.assertEqual(parse_qs(url.query)["api-version"], [expected])
        continuation = response.headers.get("Location")
        if request.method == "GET" and url.path.lower().endswith("/virtualmachinescalesets"):
            self.assertIsInstance(response.json()["value"], list)
            continuation = response.json().get("nextLink")
        if request.method == "PATCH":
            self.patch_body = request.body
        self.calls.append((request.method, response.status_code, request.url, continuation))

    def validate_arm_token(self, token):
        # The ARM resource uses v1 access tokens even with the v2 token endpoint.
        _, metadata = self.product.send(
            "GET", f"{self.authority}{self.tenant_id}/.well-known/openid-configuration")
        self.assertEqual(metadata["issuer"], f"https://sts.windows.net/{self.tenant_id}/")
        self.assertTrue(metadata["jwks_uri"].startswith(self.authority))
        _, jwks = self.product.send("GET", metadata["jwks_uri"])
        kid = jwt.get_unverified_header(token)["kid"]
        keys = [key for key in jwks["keys"] if key.get("kid") == kid]
        self.assertEqual(len(keys), 1)
        jwt.decode(token, jwt.PyJWK(keys[0], algorithm="RS256"), algorithms=["RS256"],
                   issuer=metadata["issuer"], audience=SCOPE.removesuffix("/.default"),
                   options={"require": ["iss", "aud", "iat", "nbf", "exp"]})

    def put(self, model, name="pool", group="workers"):
        result = self.sets.begin_create_or_update(group, name, model).result()
        self.assertEqual(result.location, "westus")
        return result

    def test_offline_group_first(self):
        self.create_groups()
        requests_log = self.product.manage("GET", "requests?host=authority")
        successes = [(entry["method"], entry["path"]) for entry in requests_log
                     if entry["status"] == 200]
        self.assertIn(("GET", f"/{self.tenant_id}/v2.0/.well-known/openid-configuration"), successes)
        self.assertIn(("POST", f"/{self.tenant_id}/oauth2/v2.0/token"), successes)

    def check_poll(self):
        self.assertTrue(self.calls[0][3])
        self.assertIn(("GET", self.calls[0][3]), [(m, url) for m, _, url, _ in self.calls[1:]])

    def check_model(self, result, sent):
        self.assertEqual(result.id.lower(), self.pool_id.lower())
        self.assertEqual(result.name.lower(), "pool")
        self.assertEqual(result.type.lower(), "microsoft.compute/virtualmachinescalesets")
        self.assertEqual(result.location, sent["location"])
        self.assertEqual(result.tags, sent["tags"])
        self.assertEqual(result.sku.name, sent["sku"]["name"])
        self.assertIs(type(result.sku.capacity), int)
        self.assertEqual(result.sku.capacity, sent["sku"]["capacity"])
        properties = result.as_dict()["properties"]
        self.assertEqual(properties["orchestrationMode"], "Uniform")
        self.assertEqual(properties["upgradePolicy"]["mode"], "Manual")
        self.assertEqual(properties["provisioningState"].lower(), "succeeded")
        self.assertTrue(matches_profile(properties["virtualMachineProfile"],
                                        sent["properties"]["virtualMachineProfile"]),
                        "profile changed")

    def test_uniform_create_read_replace(self):
        self.create_groups()
        model = uniform(self.subscription)
        self.assertEqual(list(self.sets.list("workers")), [])
        before = len(self.product.manage("GET", "monitor/activity-log"))
        for status in (201, 200):
            self.calls.clear()
            self.check_model(self.put(model), model)
            self.assertEqual(self.calls[0][:2], ("PUT", status))
            if status == 201:
                self.check_poll()
                self.assertIn(("GET", 200), [call[:2] for call in self.calls[1:]])
            self.check_model(self.sets.get("workers", "pool"), model)
            self.assertEqual(self.calls[-1][:2], ("GET", 200))
            model["tags"] = {"phase": "green"}
        self.assertEqual([item.id.lower() for item in self.sets.list("workers")],
                         [self.pool_id.lower()])
        writes = self.product.manage("GET", "monitor/activity-log")[before:]
        self.assertEqual([event["resourceId"].lower() for event in writes],
                         [self.pool_id.lower()] * 2)

    def test_group_pages(self):
        self.create_groups()
        model = uniform(self.subscription)
        ids = [self.put(model, name).id.lower() for name in ("pool", "spare", "extra")]
        other = self.put(model, group="archive")
        self.assertNotIn(other.id.lower(), ids)
        self.calls.clear()
        pages = self.sets.list("workers").by_page()
        self.assertCountEqual([item.id.lower() for page in pages for item in page], ids)
        self.assertGreater(len(self.calls), 1)
        for index, (method, status, url, link) in enumerate(self.calls):
            self.assertEqual((method, status), ("GET", 200))
            if index:
                self.assertEqual(url, self.calls[index - 1][3])
        self.assertFalse(link)

    def test_subscription_pages(self):
        self.create_groups()
        model = uniform(self.subscription)
        ids = [self.put(model, name, group).id.lower()
               for name, group in (("pool", "workers"), ("spare", "workers"), ("pool", "archive"))]
        self.calls.clear()
        pages = self.sets.list_all().by_page()
        self.assertCountEqual([item.id.lower() for page in pages for item in page], ids)
        self.assertGreater(len(self.calls), 1)
        for index, (method, status, url, link) in enumerate(self.calls):
            self.assertEqual((method, status), ("GET", 200))
            if index:
                self.assertEqual(parse_qs(urlsplit(url).query),
                                 parse_qs(urlsplit(self.calls[index - 1][3]).query))
        self.assertFalse(link)
        self.assertIsNone(self.sets.begin_delete("archive", "pool").result())
        self.assertIsNone(self.groups.begin_delete("archive", polling_interval=1).result())
        self.assertCountEqual([item.id.lower() for item in self.sets.list_all()], ids[:2])

    def test_update_tags_and_capacity(self):
        self.create_groups()
        model = uniform(self.subscription)
        self.put(model)
        self.calls.clear()
        patch = {"tags": {"phase": "green"}, "sku": {"capacity": 5}}
        updated = self.sets.begin_update("workers", "pool", patch).result()
        self.assertEqual(self.calls[0][:2], ("PATCH", 200))
        model["tags"] = patch["tags"]
        model["sku"]["capacity"] = 5
        self.check_model(updated, model)
        self.check_model(self.sets.get("workers", "pool"), model)
        with self.assertRaises(HttpResponseError) as raised:
            self.sets.begin_update("workers", "pool", {
                "sku": {"capacity": 9},
                "properties": {"upgradePolicy": {"mode": "Automatic"}}}).result()
        self.assertEqual((raised.exception.status_code, raised.exception.error.code),
                         (501, "NotImplemented"))
        self.assertIn("properties.upgradePolicy", raised.exception.error.message)
        self.check_model(self.sets.get("workers", "pool"), model)
        for patch, field in (({"sku": {"capacity": 2 ** 63}}, "sku.capacity"),
                             ({"properties": {}, "sku": {"capacity": 9}}, "properties")):
            with self.subTest(field=field):
                with self.assertRaises(HttpResponseError) as raised:
                    self.sets.begin_update("workers", "pool", patch).result()
                self.assertEqual(json.loads(self.patch_body), patch)
                self.assertEqual((raised.exception.status_code, raised.exception.error.code),
                                 (501, "NotImplemented"))
                self.assertIn(f"'{field}'", raised.exception.error.message)
                self.check_model(self.sets.get("workers", "pool"), model)

    def test_power_actions_and_instance_view(self):
        self.create_groups()
        model = uniform(self.subscription)
        self.put(model)
        every = {"instanceIds": ["*"]}
        succeeded = "ProvisioningState/succeeded"
        expected = {
            "virtualMachine": {"statusesSummary": [{"code": succeeded, "count": 2}]},
            "statuses": [{"code": succeeded, "level": "Info",
                          "displayStatus": "Provisioning succeeded"}]}
        for action, ids, options in (
                ("power_off", None, {}),
                ("start", None, {}),
                ("restart", every, {}),
                ("deallocate", every, {"hibernate": False}),
                ("power_off", every, {"skip_shutdown": False}),
                ("deallocate", None, {}),
                ("start", every, {})):
            with self.subTest(action=action, ids=ids, options=options):
                self.calls.clear()
                begin = getattr(self.sets, f"begin_{action}")
                poller = begin("workers", "pool", ids, polling_interval=1, **options)
                self.assertIsNone(poller.result())
                self.assertEqual(self.calls[0][:2], ("POST", 202))
                self.check_poll()
                view = self.sets.get_instance_view("workers", "pool")
                self.assertEqual(view.as_dict(), expected)
        self.check_model(self.sets.get("workers", "pool"), model)

    def test_power_action_local_boundary(self):
        self.create_groups()
        model = uniform(self.subscription)
        self.put(model)
        for name, call, word in (
                ("pool", lambda name: self.sets.begin_deallocate(
                    "workers", name, {"instanceIds": ["0"]}), "instanceIds"),
                ("pool", lambda name: self.sets.begin_deallocate(
                    "workers", name, hibernate=True), "hibernate"),
                ("absent", lambda name: self.sets.begin_start("workers", name),
                 "existing scale sets"),
                ("absent", lambda name: self.sets.get_instance_view("workers", name),
                 "existing scale sets")):
            with self.subTest(name=name, word=word):
                with self.assertRaises(HttpResponseError) as raised:
                    call(name)
                self.assertEqual((raised.exception.status_code, raised.exception.error.code),
                                 (501, "NotImplemented"))
                self.assertIn(word, raised.exception.error.message)
        self.check_model(self.sets.get("workers", "pool"), model)
        self.assertEqual([item.name for item in self.sets.list("workers")], ["pool"])

    def test_delete_and_confirm(self):
        self.create_groups()
        model = uniform(self.subscription)
        pool = self.put(model)
        spare = self.put(model, "spare")
        self.assertEqual(self.sets.get("workers", "pool").id.lower(), pool.id.lower())
        self.calls.clear()
        self.assertIsNone(self.sets.begin_delete("workers", "pool").result())
        self.assertEqual(self.calls[0][:2], ("DELETE", 202))
        self.check_poll()
        self.assertEqual([item.id.lower() for item in self.sets.list("workers")],
                         [spare.id.lower()])
        self.assertEqual(self.sets.get("workers", "spare").id.lower(), spare.id.lower())
        self.calls.clear()
        self.assertIsNone(self.sets.begin_delete("workers", "pool").result())
        self.assertEqual(self.calls[0][:2], ("DELETE", 204))

    def test_flexible_local_boundary(self):
        self.create_groups()
        with self.assertRaisesRegex(HttpResponseError, "Flexible"):
            self.put({"location": "westus", "properties": {"orchestrationMode": "Flexible"}},
                     "flexpool")
        self.assertNotIn("flexpool", [item.name.lower() for item in self.sets.list("workers")])

    def test_extension_local_boundary(self):
        self.create_groups()
        model = uniform(self.subscription)
        model["properties"]["virtualMachineProfile"]["extensionProfile"] = {"extensions": [{
            "name": "setup", "properties": {
                "publisher": "Microsoft.Azure.Extensions", "type": "CustomScript",
                "typeHandlerVersion": "2.1", "settings": {"commandToExecute": "true"}}}]}
        before = [item.id.lower() for item in self.sets.list("workers")]
        with self.assertRaises(HttpResponseError) as raised:
            self.put(model, "extpool")
        self.assertEqual((raised.exception.status_code, raised.exception.error.code),
                         (501, "NotImplemented"))
        self.assertIn("extensionProfile", raised.exception.error.message)
        self.assertEqual([item.id.lower() for item in self.sets.list("workers")], before)

    def test_group_delete_after_sets(self):
        self.create_groups()
        self.put(uniform(self.subscription))
        with self.assertRaises(HttpResponseError) as raised:
            self.groups.begin_delete("workers", polling_interval=1).result()
        self.assertEqual((raised.exception.status_code, raised.exception.error.code),
                         (501, "NotImplemented"))
        self.assertTrue(self.groups.check_existence("workers"))
        self.assertEqual(self.sets.get("workers", "pool").id.lower(), self.pool_id.lower())
        self.assertIsNone(self.sets.begin_delete("workers", "pool").result())
        self.assertIsNone(self.groups.begin_delete("workers", polling_interval=1).result())
        self.assertFalse(self.groups.check_existence("workers"))


if __name__ == "__main__":
    unittest.main()
