"""Probes that point released Python clients at plain-HTTP endpoints.

Each probe builds one released client with the configuration a caller would
use to reach a non-Azure endpoint, then makes one call. A probe reports
"accepted" when the call returns the stand-in's data, "unauthenticated" when
the request reached the stand-in without a token, and "refused" with the
exception text when the client raises for any other reason. Every probe runs
in its own process so environment variables and caches from one probe can't
reach another.

Run without arguments to print the installed package versions, then one JSON
line per probe.
"""

import asyncio
import json
import os
import subprocess
import sys
import time

TENANT_ID = os.environ["PROBE_TENANT_ID"]
CLIENT_ID = os.environ["PROBE_CLIENT_ID"]
SUBSCRIPTION_ID = os.environ["PROBE_SUBSCRIPTION_ID"]
USER_ID = os.environ["PROBE_USER_ID"]
PORT = int(os.environ["PROBE_PORT"])
NAMED_HOST = os.environ["PROBE_NAMED_HOST"]

ENDPOINTS = {
    "loopback": f"http://127.0.0.1:{PORT}",
    "named": f"http://{NAMED_HOST}:{PORT}",
}
ARM_SCOPE = "https://management.azure.com/.default"
ARM_RESOURCE = "https://management.azure.com/"
GRAPH_SCOPE = "https://graph.microsoft.com/.default"
CLIENT_SECRET = "stand-in-client-secret"
SECRET_VALUE = "stand-in-secret-value"
RESOURCE_GROUP = "stand-in-group"
# The messages that Azure Resource Manager and Microsoft Graph return for a
# request without an Authorization header. The stand-in returns the same
# recorded bodies, so either message means the request reached it without a
# token.
MISSING_TOKEN_MESSAGES = (
    "Authentication failed. The 'Authorization' header is missing.",
    "Access token is empty.",
)
PACKAGES = [
    "msal",
    "azure-identity",
    "azure-core",
    "msgraph-sdk",
    "msgraph-core",
    "microsoft-kiota-authentication-azure",
    "azure-mgmt-resource",
    "azure-mgmt-core",
    "azure-keyvault-secrets",
]

PROBES = {}


def probe(probe_id, variant, environment=None):
    """Register a probe. Environment values may contain {endpoint}."""

    def register(function):
        PROBES[probe_id] = (function, variant, environment or {})
        return function

    return register


class StaticCredential:
    """A token credential that returns a fixed token, so a probe isolates the client under test."""

    def get_token(self, *scopes, **kwargs):
        from azure.core.credentials import AccessToken

        return AccessToken("stand-in-token", int(time.time()) + 3600)

    def get_token_info(self, *scopes, options=None):
        from azure.core.credentials import AccessTokenInfo

        return AccessTokenInfo("stand-in-token", int(time.time()) + 3600)


class AsyncStaticCredential:
    async def get_token(self, *scopes, **kwargs):
        return StaticCredential().get_token(*scopes)

    async def get_token_info(self, *scopes, options=None):
        return StaticCredential().get_token_info(*scopes)

    async def close(self):
        return None

    async def __aenter__(self):
        return self

    async def __aexit__(self, *args):
        return None


def token_detail(token):
    if token.count(".") != 2:
        raise RuntimeError(f"unexpected token {token!r}")
    return "token received"


# MSAL for Python: authority


def msal_client_credentials(endpoint, **authority_options):
    import msal

    app = msal.ConfidentialClientApplication(CLIENT_ID, client_credential=CLIENT_SECRET, **authority_options)
    result = app.acquire_token_for_client(scopes=[ARM_SCOPE])
    if "access_token" not in result:
        raise RuntimeError(json.dumps(result))
    return token_detail(result["access_token"])


@probe("python-msal.authority.loopback", "loopback")
@probe("python-msal.authority.named", "named")
def msal_authority(endpoint):
    return msal_client_credentials(
        endpoint,
        authority=f"{endpoint}/{TENANT_ID}",
        # WARNING: Don't keep this setting in production code. It turns off authority
        # validation, so the client doesn't confirm that its sign-in server is a genuine
        # Microsoft one. It's off here only because the client can't validate Azure
        # Double's authority:
        # https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
        # and https://github.com/Azure/double/issues/986
        validate_authority=False, instance_discovery=False,
    )


@probe("python-msal.oidc-authority.loopback", "loopback")
def msal_oidc_authority(endpoint):
    return msal_client_credentials(endpoint, oidc_authority=f"{endpoint}/{TENANT_ID}/v2.0")


# MSAL for Python: managed identity


def msal_managed_identity():
    import msal
    import requests

    client = msal.ManagedIdentityClient(msal.SystemAssignedManagedIdentity(), http_client=requests.Session())
    result = client.acquire_token_for_client(resource=ARM_RESOURCE)
    if "access_token" not in result:
        raise RuntimeError(json.dumps(result))
    return token_detail(result["access_token"])


APP_SERVICE = {"IDENTITY_ENDPOINT": "{endpoint}/msi/token", "IDENTITY_HEADER": "stand-in-identity-header"}
IMDS = {"AZURE_POD_IDENTITY_AUTHORITY_HOST": "{endpoint}"}
CLOUD_SHELL = {"MSI_ENDPOINT": "{endpoint}/msi/cloudshell"}


@probe("python-msal.managed-identity-app-service.loopback", "loopback", APP_SERVICE)
@probe("python-msal.managed-identity-app-service.named", "named", APP_SERVICE)
@probe("python-msal.managed-identity-imds.loopback", "loopback", IMDS)
@probe("python-msal.managed-identity-imds.named", "named", IMDS)
def msal_managed_identity_probe(endpoint):
    return msal_managed_identity()


# Azure Identity for Python


@probe("python-azure-identity.authority.loopback", "loopback")
@probe("python-azure-identity.authority.named", "named")
def identity_authority(endpoint):
    from azure.identity import ClientSecretCredential

    credential = ClientSecretCredential(
        TENANT_ID, CLIENT_ID, CLIENT_SECRET, authority=endpoint,
        # WARNING: Don't keep this setting in production code. It turns off authority
        # validation, so the client doesn't confirm that its sign-in server is a genuine
        # Microsoft one. It's off here only because the client can't validate Azure
        # Double's authority:
        # https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
        # and https://github.com/Azure/double/issues/986
        disable_instance_discovery=True,
    )
    return token_detail(credential.get_token(ARM_SCOPE).token)


@probe("python-azure-identity.authority-host-variable.loopback", "loopback", {"AZURE_AUTHORITY_HOST": "{endpoint}"})
def identity_authority_variable(endpoint):
    from azure.identity import ClientSecretCredential

    credential = ClientSecretCredential(
        TENANT_ID, CLIENT_ID, CLIENT_SECRET,
        # WARNING: Don't keep this setting in production code. It turns off authority
        # validation, so the client doesn't confirm that its sign-in server is a genuine
        # Microsoft one. It's off here only because the client can't validate Azure
        # Double's authority:
        # https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
        # and https://github.com/Azure/double/issues/986
        disable_instance_discovery=True,
    )
    return token_detail(credential.get_token(ARM_SCOPE).token)


@probe("python-azure-identity.managed-identity-app-service.loopback", "loopback", APP_SERVICE)
@probe("python-azure-identity.managed-identity-app-service.named", "named", APP_SERVICE)
@probe("python-azure-identity.managed-identity-imds.loopback", "loopback", IMDS)
@probe("python-azure-identity.managed-identity-imds.named", "named", IMDS)
@probe("python-azure-identity.managed-identity-cloud-shell.loopback", "loopback", CLOUD_SHELL)
def identity_managed_identity(endpoint):
    from azure.identity import ManagedIdentityCredential

    return token_detail(ManagedIdentityCredential().get_token(ARM_SCOPE).token)


# Microsoft Graph SDK for Python


@probe("python-msgraph.graph.loopback", "loopback")
@probe("python-msgraph.graph.named", "named")
def graph_user(endpoint):
    from kiota_authentication_azure.azure_identity_authentication_provider import (
        AzureIdentityAuthenticationProvider,
    )
    from msgraph import GraphRequestAdapter, GraphServiceClient

    adapter = GraphRequestAdapter(AzureIdentityAuthenticationProvider(AsyncStaticCredential(), scopes=[GRAPH_SCOPE]))
    adapter.base_url = f"{endpoint}/v1.0"
    client = GraphServiceClient(request_adapter=adapter)
    user = asyncio.run(client.users.by_user_id(USER_ID).get())
    if user.id != USER_ID:
        raise RuntimeError(f"unexpected user {user.id}")
    return f"user {user.display_name}"


# Azure Resource Manager client for Python


def resource_group(endpoint, **call_options):
    from azure.mgmt.resource.resources import ResourceManagementClient

    client = ResourceManagementClient(
        StaticCredential(), SUBSCRIPTION_ID, base_url=endpoint, credential_scopes=[ARM_SCOPE]
    )
    group = client.resource_groups.get(RESOURCE_GROUP, **call_options)
    return f"resource group {group.name}"


@probe("python-azure-mgmt-resource.resource-manager.loopback", "loopback")
@probe("python-azure-mgmt-resource.resource-manager.named", "named")
def resource_manager(endpoint):
    return resource_group(endpoint)


@probe("python-azure-mgmt-resource.resource-manager-enforce-https-off.loopback", "loopback")
@probe("python-azure-mgmt-resource.resource-manager-enforce-https-off.named", "named")
def resource_manager_without_https(endpoint):
    return resource_group(endpoint, enforce_https=False)


# Key Vault secrets client for Python


def vault_secret(endpoint, **call_options):
    from azure.keyvault.secrets import SecretClient

    client = SecretClient(endpoint, StaticCredential())
    secret = client.get_secret("stand-in", **call_options)
    if secret.value != SECRET_VALUE:
        raise RuntimeError(f"unexpected secret {secret.value!r}")
    return "secret received"


@probe("python-azure-keyvault-secrets.vault.loopback", "loopback")
@probe("python-azure-keyvault-secrets.vault.named", "named")
def key_vault(endpoint):
    return vault_secret(endpoint)


@probe("python-azure-keyvault-secrets.vault-enforce-https-off.loopback", "loopback")
def key_vault_without_https(endpoint):
    return vault_secret(endpoint, enforce_https=False)


def run_one(probe_id):
    function, variant, _ = PROBES[probe_id]
    try:
        detail = function(ENDPOINTS[variant])
        outcome = "accepted"
    except Exception as error:  # A probe records any refusal the client raises.
        detail = " ".join(f"{type(error).__name__}: {error}".split())
        outcome = "unauthenticated" if any(message in detail for message in MISSING_TOKEN_MESSAGES) else "refused"
    print(json.dumps({"id": probe_id, "outcome": outcome, "detail": detail}), flush=True)


def run_all():
    from importlib.metadata import version

    print(json.dumps({"versions": {name: version(name) for name in PACKAGES}}), flush=True)
    for probe_id in sorted(PROBES):
        _, variant, environment = PROBES[probe_id]
        values = {name: value.format(endpoint=ENDPOINTS[variant]) for name, value in environment.items()}
        completed = subprocess.run(
            [sys.executable, __file__, probe_id],
            env=dict(os.environ, **values),
            capture_output=True,
            text=True,
            timeout=180,
            check=False,
        )
        lines = [line for line in completed.stdout.splitlines() if line.startswith("{")]
        if lines:
            print(lines[-1], flush=True)
        else:
            detail = (completed.stderr.strip().splitlines() or ["no output"])[-1]
            print(json.dumps({"id": probe_id, "outcome": "error", "detail": detail}), flush=True)


if __name__ == "__main__":
    if len(sys.argv) > 1:
        run_one(sys.argv[1])
    else:
        run_all()
