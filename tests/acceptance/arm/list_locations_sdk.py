"""List a subscription's locations with the released Azure SDK for Python.

The client is `SubscriptionClient` of azure-mgmt-resource-subscriptions 1.0.0, with its default
policies unless a test names a change. Each test starts its own instance. Install
`requirements.txt`, then run every test, or name the tests to run:

    python3 list_locations_sdk.py [test ...]
"""

import base64
from importlib.metadata import version
import json
import time
from urllib.parse import parse_qs, urlsplit, urlunsplit

from azure.core.credentials import AccessToken
from azure.core.exceptions import (
    ClientAuthenticationError, HttpResponseError, ResourceNotFoundError)
from azure.core.pipeline.policies import SansIOHTTPPolicy
from azure.mgmt.resource.subscriptions import SubscriptionClient

from locations_product import (
    OTHER_TENANT, Product, SCOPE, SUBSCRIPTION, TENANT, Tenant, by_name, main, recorded, regions)

SECOND = "aaaaaaaa-0000-4000-8000-000000000002"
FOREIGN = "bbbbbbbb-0000-4000-8000-000000000003"
UNKNOWN = "cccccccc-0000-4000-8000-000000000004"
PUBLIC = set("""
australiacentral australiacentral2 australiaeast australiasoutheast austriaeast belgiumcentral
brazilsouth brazilsoutheast canadacentral canadaeast centralindia centralus chilecentral
denmarkeast eastasia eastus eastus2 francecentral francesouth germanynorth germanywestcentral
indiasouthcentral indonesiacentral israelcentral italynorth japaneast japanwest koreacentral
koreasouth malaysiawest mexicocentral newzealandnorth northcentralus northeurope norwayeast
norwaywest polandcentral qatarcentral southafricanorth southafricawest southcentralus
southeastasia southindia spaincentral swedencentral switzerlandnorth switzerlandwest taiwannorth
uaecentral uaenorth uksouth ukwest westcentralus westeurope westindia westus westus2 westus3
""".split())
WITHOUT_ZONES = set("""
australiacentral australiacentral2 australiasoutheast brazilsoutheast canadaeast francesouth
germanynorth koreasouth northcentralus norwaywest southafricawest southindia switzerlandwest
uaecentral ukwest westcentralus westindia westus
""".split())
WITH_ZONES = PUBLIC - WITHOUT_ZONES
# The regions and pairs that the open scenarios cover, on which no test here passes or fails.
OPEN_REGIONS = {"southeastasia3", "saudiarabiaeast"}
OPEN_PAIRS = {"swedencentral", "taiwannorth"}


class Credential:
    """Returns one token for every request, with an expiry far in the future."""

    def __init__(self, token):
        self.token = token

    def get_token(self, *scopes, **_):
        assert scopes == (SCOPE,), scopes
        return AccessToken(self.token, int(time.time()) + 10 * 365 * 24 * 3600)


class Client:
    """The released client, which records each exchange that `get` and `list` cause."""

    def __init__(self, product, token, **options):
        self.client = SubscriptionClient(
            Credential(token), base_url=product.arm, connection_verify=str(product.root),
            **options)
        self.exchanges = []

    def list(self, subscription=SUBSCRIPTION, **options):
        self.exchanges = []
        return list(self.client.subscriptions.list_locations(
            subscription, raw_response_hook=self.exchanges.append, **options))

    def raw(self, subscription=SUBSCRIPTION, **options):
        """The entries of the one 200 answer of a list, as JSON."""
        listed = self.list(subscription, **options)
        [exchange] = self.exchanges
        assert exchange.http_response.status_code == 200
        body = exchange.http_response.json()
        assert list(body) == ["value"], list(body)
        assert len(listed) == len(body["value"])
        return body["value"]

    def refusal(self, call, expected):
        """The one refusal that `call` raises as `expected`, as what a test compares."""
        self.exchanges = []
        try:
            call()
        except HttpResponseError as error:
            assert type(error) is expected, type(error)
        else:
            raise AssertionError("the service didn't refuse the request")
        # One exchange, so the client didn't send the request again.
        [exchange] = self.exchanges
        response = exchange.http_response
        error = response.json()["error"]
        return {"status": response.status_code, "code": error["code"], "message": error["message"],
                "cause": response.headers.get("x-ms-failure-cause"),
                "challenge": response.headers.get("WWW-Authenticate"),
                "request": exchange.http_request}

    def refusals(self, subscription, expected):
        """The refusals of Subscriptions - Get and of the location list for `subscription`."""
        read = self.refusal(lambda: self.client.subscriptions.get(
            subscription, raw_response_hook=self.exchanges.append), expected)
        listed = self.refusal(lambda: list(self.client.subscriptions.list_locations(
            subscription, raw_response_hook=self.exchanges.append)), expected)
        assert urlsplit(listed["request"].url).path == f"/subscriptions/{subscription}/locations"
        return read, listed


def same(read, listed, status, code, *, ignore=("request",)):
    """Check the refusal of a list, and that Subscriptions - Get refuses with the same answer."""
    assert (listed["status"], listed["code"]) == (status, code), (listed["status"], listed["code"])
    assert listed["cause"] is not None
    for member in read:
        assert member in ignore or read[member] == listed[member], (
            member, read[member], listed[member])


def one_tenant(subscriptions=None):
    return Tenant(TENANT, subscriptions or {SUBSCRIPTION: "First"})


def zones(entry):
    """The physical zone of each logical zone."""
    mappings = entry["availabilityZoneMappings"]
    found = {mapping["logicalZone"]: mapping["physicalZone"] for mapping in mappings}
    assert len(found) == len(mappings), "a logical zone repeats"
    assert len(set(found.values())) == len(found), "a physical zone repeats"
    return found


def first_three(entry):
    """The physical zone numbers of logical zones 1, 2 and 3, which are 1, 2 and 3 in some order."""
    found = zones(entry)
    prefix = entry["name"] + "-az"
    assert all(zone.startswith(prefix) for zone in found.values()), found
    order = tuple(found[logical].removeprefix(prefix) for logical in ("1", "2", "3"))
    assert sorted(order) == ["1", "2", "3"], (entry["name"], order)
    return order


def one_order(entries):
    """The zone order that every region with three zones uses."""
    three = WITH_ZONES - {"eastus2"}
    assert len(three) == 39
    orders = set()
    for name in three:
        assert set(zones(entries[name])) == {"1", "2", "3"}, name
        orders.add(first_three(entries[name]))
    [order] = orders
    return order


def sdk_reads_the_zone_mapping_of_a_region():
    tenant = one_tenant()
    with Product(tenant) as product:
        client = Client(product, product.token(tenant))
        [east] = [entry for entry in client.list() if entry.name == "eastus"]
        [exchange] = client.exchanges
        assert parse_qs(urlsplit(exchange.http_request.url).query) == {
            "api-version": ["2022-12-01"]}
        assert exchange.http_response.status_code == 200
        assert "nextLink" not in exchange.http_response.json()
        assert east.id == f"/subscriptions/{SUBSCRIPTION}/locations/eastus"
        assert east.type == "Region"
        mappings = east.availability_zone_mappings
        assert sorted(mapping.logical_zone for mapping in mappings) == ["1", "2", "3"]
        assert sorted(mapping.physical_zone for mapping in mappings) == [
            "eastus-az1", "eastus-az2", "eastus-az3"]


def sdk_lists_every_public_region():
    tenant = one_tenant()
    with Product(tenant) as product:
        listed = by_name(Client(product, product.token(tenant)).raw())
    assert set(listed) - OPEN_REGIONS == PUBLIC, set(listed) ^ PUBLIC
    source = recorded()
    path = f"/subscriptions/{SUBSCRIPTION}/locations/"
    assert source["mexicocentral"]["metadata"]["physicalLocation"] == "Quer\u00e9taro State"
    assert source["swedencentral"]["metadata"]["physicalLocation"] == "G\u00e4vle"
    for name in PUBLIC:
        expected = {key: value for key, value in source[name].items() if key != "physicalZones"}
        expected["id"] = path + name
        expected["metadata"] = dict(expected["metadata"], pairedRegion=[
            {"name": pair, "id": path + pair} for pair in expected["metadata"]["pairedRegion"]])
        found = {key: value for key, value in listed[name].items()
                 if key != "availabilityZoneMappings"}
        assert found["type"] == "Region" and found["metadata"]["regionType"] == "Physical", name
        if name in OPEN_PAIRS:
            found["metadata"] = dict(found["metadata"], pairedRegion=[])
            expected["metadata"]["pairedRegion"] = []
        assert found == expected, (name, found, expected)


def sdk_maps_each_zone_once():
    tenant = one_tenant()
    with Product(tenant) as product:
        listed = by_name(Client(product, product.token(tenant)).raw())
    with_zones = {name for name, region in recorded().items() if "physicalZones" in region}
    assert with_zones - OPEN_REGIONS == WITH_ZONES and len(WITH_ZONES) == 40
    order = one_order(listed)
    found = zones(listed["eastus2"])
    assert set(found) == {"1", "2", "3", "4"}, found
    assert found["4"] == "eastus2-az5", found
    assert first_three(listed["eastus2"]) == order, found


def sdk_omits_mappings_for_a_region_without_zones():
    tenant = one_tenant()
    with Product(tenant) as product:
        client = Client(product, product.token(tenant))
        listed = {entry.name: entry for entry in client.list()}
        raw = by_name(client.exchanges[0].http_response.json()["value"])
    assert len(WITHOUT_ZONES) == 18
    for name in WITHOUT_ZONES:
        assert "availabilityZoneMappings" not in raw[name], raw[name]
        assert listed[name].availability_zone_mappings is None, name


def sdk_zone_order_survives_a_restart():
    lists = []
    for tenant in (one_tenant(), Tenant(OTHER_TENANT, {SUBSCRIPTION: "Renamed"})):
        with Product(tenant) as product:
            lists.append(by_name(Client(product, product.token(tenant)).raw()))
    first, second = lists
    assert one_order(first) == one_order(second)
    for name in WITH_ZONES:
        assert zones(first[name]) == zones(second[name]), name


def sdk_two_fixed_subscriptions_differ():
    tenant = one_tenant({SUBSCRIPTION: "First", SECOND: "Second"})
    with Product(tenant) as product:
        client = Client(product, product.token(tenant))
        first = by_name(client.raw("aaaaaaaa-0000-4000-8000-000000000001"))["uksouth"]
        second = by_name(client.raw("aaaaaaaa-0000-4000-8000-000000000002"))["uksouth"]
    for entry in (first, second):
        assert set(zones(entry)) == {"1", "2", "3"}, entry
        first_three(entry)
    assert zones(first) != zones(second), zones(first)


def sdk_subscriptions_can_share_a_zone_order():
    subscriptions = {f"dddddddd-0000-4000-8000-00000000000{last}": f"Subscription {last}"
                     for last in range(1, 8)}
    tenant = one_tenant(subscriptions)
    with Product(tenant) as product:
        client = Client(product, product.token(tenant))
        found = [by_name(client.raw(subscription))["uksouth"] for subscription in subscriptions]
    assert all(set(zones(entry)) == {"1", "2", "3"} for entry in found)
    orders = [first_three(entry) for entry in found]
    assert len(orders) == 7 and len(set(orders)) < 7, orders


def sdk_location_data_is_shared():
    first = one_tenant()
    second = Tenant(OTHER_TENANT, {FOREIGN: "Foreign"})
    lists = []
    with Product(first, second) as product:
        for tenant, subscription in ((first, SUBSCRIPTION), (second, FOREIGN)):
            listed = by_name(Client(product, product.token(tenant)).raw(subscription))
            path = f"/subscriptions/{subscription}/locations/"
            for name, entry in listed.items():
                assert entry.pop("id") == path + name, name
                entry.pop("subscriptionId", None)
                entry.pop("availabilityZoneMappings", None)
                for pair in entry["metadata"]["pairedRegion"]:
                    assert pair.pop("id") == path + pair["name"], (name, pair)
            lists.append(listed)
    assert "eastus" in lists[0] and lists[0] == lists[1]


def sdk_extended_locations_flag_keeps_regions():
    tenant = one_tenant()
    with Product(tenant) as product:
        client = Client(product, product.token(tenant))
        plain = regions(client.raw())
        assert "eastus" in plain
        for flag, sent in ((True, "true"), (False, "false")):
            assert regions(client.raw(include_extended_locations=flag)) == plain, flag
            query = parse_qs(urlsplit(client.exchanges[0].http_request.url).query)
            assert query["includeExtendedLocations"] == [sent], query


def sdk_unknown_subscription_matches_get():
    tenant = one_tenant()
    with Product(tenant) as product:
        client = Client(product, product.token(tenant))
        read, listed = client.refusals(UNKNOWN, ResourceNotFoundError)
    same(read, listed, 404, "SubscriptionNotFound")


def sdk_other_tenant_subscription_matches_get():
    tenant = one_tenant()
    with Product(tenant, Tenant(OTHER_TENANT, {FOREIGN: "Foreign"})) as product:
        client = Client(product, product.token(tenant))
        read, listed = client.refusals(FOREIGN, ClientAuthenticationError)
    same(read, listed, 401, "InvalidAuthenticationTokenTenant")
    assert listed["challenge"] is not None


def sdk_missing_token_matches_get():
    tenant = one_tenant()
    with Product(tenant) as product:
        client = Client(product, product.token(tenant), authentication_policy=SansIOHTTPPolicy())
        read, listed = client.refusals(SUBSCRIPTION, ClientAuthenticationError)
        authority = product.endpoints["authority"]
    for refusal in (read, listed):
        assert "Authorization" not in refusal["request"].headers
    same(read, listed, 401, "AuthenticationFailed")
    assert f'authorization_uri="{authority}{TENANT}"' in listed["challenge"], listed["challenge"]


def sdk_invalid_token_matches_get():
    tenant = one_tenant()
    with Product(tenant) as product:
        head, payload, signature = product.token(tenant).split(".")
        # The first character carries six signature bits, so another one is another signature.
        changed = ("B" if signature[0] == "A" else "A") + signature[1:]
        client = Client(product, ".".join((head, payload, changed)))
        read, listed = client.refusals(SUBSCRIPTION, ClientAuthenticationError)
    same(read, listed, 401, "InvalidAuthenticationToken")
    assert listed["challenge"] is not None


def sdk_expired_token_matches_get():
    tenant = one_tenant()
    with Product(tenant) as product:
        product.manage("POST", "time/stop")
        token = product.token(tenant)
        client = Client(product, token)
        assert "eastus" in by_name(client.raw())
        payload = token.split(".")[1]
        claims = json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))
        instant = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(claims["exp"] + 3600))
        product.manage("PUT", "time", {"instant": instant})
        read, listed = client.refusals(SUBSCRIPTION, ClientAuthenticationError)
    same(read, listed, 401, "ExpiredAuthenticationToken")
    assert listed["challenge"] is not None


class WithoutApiVersion(SansIOHTTPPolicy):
    """Removes the api-version query parameter from each request."""

    def on_request(self, request):
        parts = urlsplit(request.http_request.url)
        query = "&".join(field for field in parts.query.split("&")
                         if not field.startswith("api-version="))
        request.http_request.url = urlunsplit(parts._replace(query=query))


def sdk_missing_api_version_matches_get():
    tenant = one_tenant()
    with Product(tenant) as product:
        client = Client(product, product.token(tenant), per_call_policies=[WithoutApiVersion()])
        read, listed = client.refusals(SUBSCRIPTION, HttpResponseError)
    for refusal in (read, listed):
        assert "api-version" not in refusal["request"].url
    same(read, listed, 400, "MissingApiVersionParameter")


def sdk_unsupported_api_version_matches_get():
    tenant = one_tenant()
    with Product(tenant) as product:
        client = Client(product, product.token(tenant), api_version="2099-01-01")
        read, listed = client.refusals(SUBSCRIPTION, HttpResponseError)
    # The lists of supported versions in the two messages differ, so the messages aren't compared.
    same(read, listed, 400, "InvalidApiVersionParameter", ignore=("request", "message"))
    assert "2099-01-01" in listed["message"], listed["message"]


if __name__ == "__main__":
    assert version("azure-mgmt-resource-subscriptions") == "1.0.0"
    main([
        sdk_reads_the_zone_mapping_of_a_region,
        sdk_lists_every_public_region,
        sdk_maps_each_zone_once,
        sdk_omits_mappings_for_a_region_without_zones,
        sdk_zone_order_survives_a_restart,
        sdk_two_fixed_subscriptions_differ,
        sdk_subscriptions_can_share_a_zone_order,
        sdk_location_data_is_shared,
        sdk_extended_locations_flag_keeps_regions,
        sdk_unknown_subscription_matches_get,
        sdk_other_tenant_subscription_matches_get,
        sdk_missing_token_matches_get,
        sdk_invalid_token_matches_get,
        sdk_expired_token_matches_get,
        sdk_missing_api_version_matches_get,
        sdk_unsupported_api_version_matches_get,
    ])
