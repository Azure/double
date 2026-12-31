"""List a subscription's locations with the released Azure CLI 2.94.1.

Each test starts its own instance, registers it as a cloud in a new CLI configuration folder, and
signs in as a service principal. Run every test, or name the tests to run:

    python3 list_locations_cli.py [test ...]
"""

import json
import re
import subprocess
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from locations_product import Product, SUBSCRIPTION, TENANT, Tenant, main, regions

# The sample that docs/clients/azure-cli.md shows.
SAMPLE = Path(__file__).with_name("azure-cli-sign-in.sh")


class Cli:
    """The Azure CLI, signed in to the cloud that `product` serves."""

    def __init__(self, product, tenant):
        self.env = dict(
            product.env, AZURE_CONFIG_DIR=str(product.home / "cli"),
            REQUESTS_CA_BUNDLE=str(product.root),
            AZURE_CORE_COLLECT_TELEMETRY="false", AZURE_CORE_CHECK_VERSION="false",
            AZURE_EXTENSION_USE_DYNAMIC_INSTALL="no", NO_PROXY="*")
        assert self.az("version")["azure-cli"] == "2.94.1"
        self.sign_in(product, tenant)
        # The sample's own setting ends with it, and the commands that follow need one too.
        self.env.update(
            # WARNING: Don't keep this setting in production code. It turns off authority
            # validation, so the client doesn't confirm that its sign-in server is a genuine
            # Microsoft one. It's off here only because the client can't validate Azure
            # Double's authority:
            # https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
            # and https://github.com/Azure/double/issues/986
            AZURE_CORE_INSTANCE_DISCOVERY="false")
        assert self.az("account", "show")["id"] == SUBSCRIPTION

    def sign_in(self, product, tenant):
        """Run the sample, which registers the cloud, signs in and lists the subscriptions."""
        env = dict(self.env, RESOURCE_MANAGER=product.arm, TENANT_ID=tenant.id,
                   CLIENT_ID=tenant.client, CLIENT_SECRET=tenant.secret)
        result = subprocess.run(["sh", str(SAMPLE)], env=env, capture_output=True, text=True,
                                timeout=240, check=False)
        assert result.returncode == 0, (SAMPLE.name, result.returncode, result.stderr)
        assert SUBSCRIPTION in result.stdout, result.stdout

    def az(self, *args):
        return self.run(*args)[0]

    def run(self, *args):
        """The JSON that the command prints, and its error output, which holds `--debug` logs."""
        result = subprocess.run(["az", *args, "--output", "json"], env=self.env,
                                capture_output=True, text=True, timeout=120, check=False)
        # The arguments of a sign-in hold a secret, so a failure names only the command.
        assert result.returncode == 0, (args[:2], result.returncode, result.stderr)
        return json.loads(result.stdout or "null"), result.stderr


def cli_lists_locations():
    tenant = Tenant(TENANT, {SUBSCRIPTION: "First"})
    with Product(tenant) as product:
        cli = Cli(product, tenant)
        listed = cli.az("account", "list-locations")
        assert [(entry["method"], entry["path"], entry["query"], entry["status"])
                for entry in product.location_requests()] == [
            ("GET", f"/subscriptions/{SUBSCRIPTION}/locations", "api-version=2022-12-01", 200)]
        [east] = [entry for entry in listed if entry["name"] == "eastus"]
        assert east["id"] == f"/subscriptions/{SUBSCRIPTION}/locations/eastus", east
        assert (east["type"], east["displayName"]) == ("Region", "East US"), east
        mappings = east["availabilityZoneMappings"]
        assert len(mappings) == 3, mappings
        assert {mapping["logicalZone"] for mapping in mappings} == {"1", "2", "3"}, mappings
        assert {mapping["physicalZone"] for mapping in mappings} == {
            "eastus-az1", "eastus-az2", "eastus-az3"}, mappings
        # The CLI prints only the array, so read the whole answer with the CLI's own token.
        token = cli.az("account", "get-access-token")["accessToken"]
        status, answer = product.send(
            "GET", f"{product.arm}/subscriptions/{SUBSCRIPTION}/locations?api-version=2022-12-01",
            headers={"Authorization": f"Bearer {token}"})
        assert status == 200 and list(answer) == ["value"], (status, list(answer))
        assert regions(answer["value"]) == regions(listed)


def cli_extended_locations_flag_keeps_regions():
    tenant = Tenant(TENANT, {SUBSCRIPTION: "First"})
    with Product(tenant) as product:
        cli = Cli(product, tenant)
        plain = regions(cli.az("account", "list-locations"))
        listed, debug = cli.run("account", "list-locations",
                                "--include-extended-locations", "true", "--debug")
        extended = regions(listed)
        # The request log redacts the value, so the CLI's debug output shows what it sent.
        urls = [urlsplit(url) for url in re.findall(r"Request URL: '([^']+)'", debug)]
        assert [parse_qs(url.query) for url in urls if url.path.endswith("/locations")] == [
            {"api-version": ["2022-12-01"], "includeExtendedLocations": ["true"]}], urls
        requests = product.location_requests()
        assert [entry["status"] for entry in requests] == [200, 200], requests
        sent = [sorted(entry["query"].split("&")) for entry in requests]
        assert sorted(sent, key=len) == [
            ["api-version=2022-12-01"],
            ["api-version=2022-12-01", "includeExtendedLocations=REDACTED"]], sent
        assert "eastus" in plain and plain == extended


if __name__ == "__main__":
    main([cli_lists_locations, cli_extended_locations_flag_keeps_regions])
