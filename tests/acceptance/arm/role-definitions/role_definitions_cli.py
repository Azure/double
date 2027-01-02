"""Read role definitions with the released Azure CLI 2.94.1.

Each test starts its own instance and signs the CLI in as a service principal. Run every test, or
name the tests to run:

    python3 role_definitions_cli.py [test ...]
"""

from contextlib import contextmanager
from pathlib import Path
import sys

sys.path.append(str(Path(__file__).resolve().parents[1]))
from list_locations_cli import Cli  # noqa: E402
from locations_product import Product, SUBSCRIPTION, TENANT, Tenant, main  # noqa: E402

READER = "acdd72a7-3385-48ef-bd42-f606fba81ae7"
# Roles that Azure's published list gives these IDs.
PUBLISHED = {
    "Owner": "8e3af657-a8ff-443c-a75c-2fe8c4bcb635",
    "Contributor": "b24988ac-6180-42a0-ab88-20f7382dd24c",
    "Reader": READER,
    "Key Vault Administrator": "00482a5a-887f-4fb3-b363-3b7fe8e74483",
    "Storage Blob Data Reader": "2a2b9908-6ea1-4ae2-8e65-a410df84e7d1",
    "AcrPull": "7f951dda-4ed3-4680-a7ca-43fe172d538d",
}


@contextmanager
def signed_in():
    tenant = Tenant(TENANT, {SUBSCRIPTION: "First"})
    with Product(tenant) as product:
        yield product, Cli(product, tenant)


def role_requests(product):
    """The method, path and status of each role definition request the product received."""
    return [(entry["method"], entry["path"], entry["status"])
            for entry in product.manage("GET", "requests?host=resourceManager")
            if "/roleDefinitions" in entry["path"]]


def roles_path(scope):
    return f"{scope}/providers/Microsoft.Authorization/roleDefinitions"


def assert_reader(role):
    assert (role["name"], role["roleName"], role["roleType"]) == (
        READER, "Reader", "BuiltInRole"), role
    assert role["type"] == "Microsoft.Authorization/roleDefinitions", role
    assert role["assignableScopes"] == ["/"], role
    [permission] = role["permissions"]
    assert permission["actions"] == ["*/read"], permission
    for empty in ("notActions", "dataActions", "notDataActions"):
        assert permission[empty] == [], permission


def cli_lists_the_built_in_roles():
    with signed_in() as (product, cli):
        listed = cli.az("role", "definition", "list")
        assert role_requests(product) == [
            ("GET", roles_path(f"/subscriptions/{SUBSCRIPTION}"), 200)], role_requests(product)
        names = {role["roleName"]: role["name"] for role in listed}
        assert len(names) == len(listed), "a role name repeats"
        assert {name: names.get(name) for name in PUBLISHED} == PUBLISHED
        assert {role["roleType"] for role in listed} == {"BuiltInRole"}


def cli_finds_a_role_by_name():
    with signed_in() as (_, cli):
        [reader] = cli.az("role", "definition", "list", "--name", "Reader")
        assert_reader(reader)


def cli_finds_a_role_by_id():
    with signed_in() as (_, cli):
        [reader] = cli.az("role", "definition", "list", "--name", READER)
        assert_reader(reader)


def cli_shows_a_role():
    with signed_in() as (product, cli):
        scope = f"/subscriptions/{SUBSCRIPTION}"
        assert_reader(cli.az("role", "definition", "show", "--scope", scope, "--name", READER))
        assert_reader(cli.az("role", "definition", "show", "--id",
                             f"{roles_path(scope)}/{READER}"))
        path = f"{roles_path(scope)}/{READER}"
        assert role_requests(product) == [("GET", path, 200)] * 2, role_requests(product)


def cli_finds_a_role_at_a_resource_group():
    with signed_in() as (product, cli):
        group = cli.az("group", "create", "--name", "app", "--location", "westus")["id"]
        [reader] = cli.az("role", "definition", "list", "--name", "Reader", "--scope", group)
        assert_reader(reader)
        assert role_requests(product) == [("GET", roles_path(group), 200)], role_requests(product)


def cli_finds_no_role_with_an_unknown_name():
    with signed_in() as (_, cli):
        assert cli.az("role", "definition", "list", "--name", "No Such Role") == []


if __name__ == "__main__":
    main([cli_lists_the_built_in_roles, cli_finds_a_role_by_name, cli_finds_a_role_by_id,
          cli_shows_a_role, cli_finds_a_role_at_a_resource_group, cli_finds_no_role_with_an_unknown_name])
