"""Read role definitions with the released Azure SDK for Python.

The client is `AuthorizationManagementClient` of azure-mgmt-authorization 4.0.0, with its default
policies unless a test names a change. Each test starts its own instance. Install
`requirements.txt`, then run every test, or name the tests to run:

    python3 role_definitions_sdk.py [test ...]
"""

from contextlib import contextmanager
import json
from pathlib import Path
import sys
import time

from azure.core.credentials import AccessToken
from azure.core.exceptions import ClientAuthenticationError, ResourceNotFoundError
from azure.core.pipeline.policies import SansIOHTTPPolicy
from azure.mgmt.authorization import AuthorizationManagementClient

sys.path.append(str(Path(__file__).resolve().parents[1]))
from locations_product import Product, SCOPE, SUBSCRIPTION, TENANT, Tenant, main  # noqa: E402

READER = "acdd72a7-3385-48ef-bd42-f606fba81ae7"
KEY_VAULT_DATA_ACCESS_ADMINISTRATOR = "8b54135c-b56d-4d72-a534-26097cfdc8d8"
UNKNOWN = "cccccccc-0000-4000-8000-000000000004"
AT_SUBSCRIPTION = f"/subscriptions/{SUBSCRIPTION}"
ROLES = "/providers/Microsoft.Authorization/roleDefinitions"


class Credential:
    """Returns one token for every request."""

    def __init__(self, token):
        self.token = token

    def get_token(self, *scopes, **_):
        assert scopes == (SCOPE,), scopes
        return AccessToken(self.token, int(time.time()) + 3600)


@contextmanager
def roles(**options):
    """The role definition operations of a client that is signed in to a new instance."""
    tenant = Tenant(TENANT, {SUBSCRIPTION: "First"})
    with Product(tenant) as product:
        with AuthorizationManagementClient(
                Credential(product.token(tenant)), SUBSCRIPTION, base_url=product.arm,
                connection_verify=str(product.root), **options) as client:
            yield client.role_definitions


def assert_reader(role, scope):
    assert role.id == f"{scope}{ROLES}/{READER}", role.id
    assert (role.name, role.role_name, role.role_type) == (READER, "Reader", "BuiltInRole"), role
    assert role.assignable_scopes == ["/"], role
    [permission] = role.permissions
    assert permission.actions == ["*/read"], permission
    assert (permission.not_actions, permission.data_actions, permission.not_data_actions) == (
        [], [], []), permission


def refusal(call, expected):
    """The status and error code of the refusal that `call` raises as `expected`."""
    try:
        call()
    except expected as error:
        assert type(error) is expected, type(error)
        return error.status_code, error.error.code
    raise AssertionError("the service didn't refuse the request")


def sdk_gets_a_role():
    with roles() as client:
        assert_reader(client.get(AT_SUBSCRIPTION, READER), AT_SUBSCRIPTION)


def sdk_gets_a_role_by_its_resource_id():
    with roles() as client:
        assert_reader(client.get_by_id(f"{AT_SUBSCRIPTION}{ROLES}/{READER}"), AT_SUBSCRIPTION)
        assert_reader(client.get_by_id(f"{ROLES}/{READER}"), "")


def sdk_lists_a_role_by_name():
    with roles() as client:
        [reader] = client.list(AT_SUBSCRIPTION, filter="roleName eq 'Reader'")
        assert_reader(reader, AT_SUBSCRIPTION)
        [lower] = client.list(AT_SUBSCRIPTION, filter="roleName eq 'reader'")
        assert_reader(lower, AT_SUBSCRIPTION)


def sdk_reads_a_condition_at_the_preview_version_only():
    answers = []
    with roles() as client:
        client.get(AT_SUBSCRIPTION, KEY_VAULT_DATA_ACCESS_ADMINISTRATOR,
                   raw_response_hook=answers.append)
    # The stable version's model has no condition, so read what the service sent.
    [answer] = answers
    assert "api-version=2022-04-01" in answer.http_request.url, answer.http_request.url
    permissions = json.loads(answer.http_response.text())["properties"]["permissions"]
    assert permissions and not any(
        name.startswith("condition") for entry in permissions for name in entry), permissions
    with roles(api_version="2022-05-01-preview") as client:
        role = client.get(AT_SUBSCRIPTION, KEY_VAULT_DATA_ACCESS_ADMINISTRATOR)
    [conditional] = [entry for entry in role.permissions if entry.condition]
    assert conditional.condition_version == "2.0", conditional
    assert "Microsoft.Authorization/roleAssignments/write" in conditional.actions, conditional
    # The published condition names Key Vault Administrator among the roles it allows.
    assert "00482a5a-887f-4fb3-b363-3b7fe8e74483" in conditional.condition.lower()


def sdk_unknown_role_is_not_found():
    with roles() as client:
        assert refusal(lambda: client.get(AT_SUBSCRIPTION, UNKNOWN), ResourceNotFoundError) == (
            404, "RoleDefinitionDoesNotExist")


def sdk_request_without_a_token_is_refused():
    with roles(authentication_policy=SansIOHTTPPolicy()) as client:
        assert refusal(lambda: client.get(AT_SUBSCRIPTION, READER), ClientAuthenticationError) == (
            401, "AuthenticationFailed")
        assert refusal(lambda: list(client.list(AT_SUBSCRIPTION)), ClientAuthenticationError) == (
            401, "AuthenticationFailed")


if __name__ == "__main__":
    main([sdk_gets_a_role, sdk_gets_a_role_by_its_resource_id, sdk_lists_a_role_by_name,
          sdk_reads_a_condition_at_the_preview_version_only, sdk_unknown_role_is_not_found,
          sdk_request_without_a_token_is_refused])
