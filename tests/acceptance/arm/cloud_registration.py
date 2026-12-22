"""Register an isolated cloud through Azure CLI endpoint discovery on Azure Linux."""

import argparse
from configparser import ConfigParser
import json
import os
from pathlib import Path
import select
import ssl
import subprocess
import tempfile
from urllib.parse import urlsplit
from urllib.request import HTTPSHandler, ProxyHandler, build_opener


def register(env, endpoints):
    def configuration():
        saved = []
        for filename in ("config", "clouds.config"):
            config = ConfigParser(interpolation=None)
            path = Path(env["AZURE_CONFIG_DIR"], filename)
            if path.exists():
                config.read_string(path.read_text())
            saved.append(config)
        return saved

    def az(*args):
        result = subprocess.run(
            ["az", "cloud", *args, "--output", "json"],
            env=env, check=True, stdout=subprocess.PIPE, timeout=60,
        )
        if result.stdout.strip():
            return json.loads(result.stdout)

    name = "AzureDouble"
    versions = json.loads(subprocess.check_output(["az", "version", "--output", "json"], env=env, timeout=60))
    assert versions["azure-cli"] == versions["azure-cli-core"] == "2.94.1"
    before = az("list")
    saved = configuration()
    assert all(cloud["name"] != name for cloud in before)
    previous = next(cloud["name"] for cloud in before if cloud["isActive"])
    arm = endpoints["resourceManager"].removesuffix("/")
    context = ssl.create_default_context(cafile=env.get("REQUESTS_CA_BUNDLE"))
    local = build_opener(ProxyHandler({}), HTTPSHandler(context=context))
    try:
        az("register", "--name", name, "--endpoint-resource-manager", arm)
    finally:
        log = endpoints["portal"] + "api/management/requests?host=resourceManager"
        with local.open(log, timeout=10) as response:
            requests = json.load(response)
        for entry in requests:
            print(f"{entry['method']} {entry['path']}?{entry['query']} {entry['status']}")
    assert [(r["method"], r["path"], r["query"], r["status"]) for r in requests] == [
        ("GET", "/metadata/endpoints", "api-version=2022-09-01", 200)
    ], requests
    with local.open(arm + "/metadata/endpoints?api-version=2022-09-01", timeout=10) as response:
        assert response.status == 200
        metadata = json.load(response)
    assert metadata["name"] == name
    assert metadata["resourceManager"] == endpoints["resourceManager"]
    assert metadata["authentication"]["loginEndpoint"] == endpoints["authority"]
    az("set", "--name", name)
    cloud = az("show")
    assert cloud["name"] == name and cloud == az("show", "--name", name)
    assert [c["name"] for c in az("list") if c["isActive"]] == [name]
    found = cloud["endpoints"]
    print("CLI management:", found["management"], "Resource Manager:", found["resourceManager"])
    # The audiences are the public profile's, as the printed command gives them: token
    # identifiers, not request targets.
    audience = "https://management.core.windows.net/"
    assert metadata["authentication"]["audiences"] == [audience, "https://management.azure.com/"]
    assert found["management"] == found["activeDirectoryResourceId"] == audience
    assert found["resourceManager"] == arm
    assert found["activeDirectory"] == endpoints["authority"]
    assert found["microsoftGraphResourceId"] == endpoints["graph"]
    origins = {urlsplit(endpoints[key])[:2] for key in ("resourceManager", "authority", "graph", "keyVault")}
    for field, url in found.items():
        if url is not None and field not in ("management", "activeDirectoryResourceId"):
            assert urlsplit(url)[:2] in origins, (field, url)
    # The default Key Vault origin is an address, not a wildcard that serves vaults by name.
    assert "keyVaultDns" not in metadata["suffixes"]
    assert cloud["suffixes"].get("keyvaultDns") is None
    az("set", "--name", previous)
    az("unregister", "--name", name)
    assert az("list") == before
    assert configuration() == saved
    print("AzureDouble: discovered local endpoints, selected the cloud and restored the original list.")


def list_clouds(env, endpoints):
    """Read the metadata list as the Azure CLI does from ARM_CLOUD_METADATA_URL."""
    arm = endpoints["resourceManager"].removesuffix("/")
    env = dict(env, AZURE_CONFIG_DIR=str(Path(env["HOME"]) / "list"),
               ARM_CLOUD_METADATA_URL=arm + "/metadata/endpoints?api-version=2019-05-01")

    def az(*args):
        result = subprocess.run(
            ["az", "cloud", *args, "--output", "json"],
            env=env, check=True, stdout=subprocess.PIPE, timeout=30,
        )
        return json.loads(result.stdout or "null")

    clouds = [cloud["name"] for cloud in az("list")]
    assert sorted(clouds) == ["AzureDouble", "AzureStack"], clouds
    az("set", "--name", "AzureStack")
    cloud = az("show")
    assert cloud["name"] == "AzureStack", cloud
    assert cloud["endpoints"]["activeDirectory"] == endpoints["authority"], cloud
    print("AzureStack: listed the two clouds of the metadata list and selected the cloud.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("scheme", choices=("http", "https"), nargs="?", default="https")
    scheme = parser.parse_args().scheme
    if {device.name for device in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise RuntimeError("Run this test in a container with networking disabled.")
    with tempfile.TemporaryDirectory() as home:
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_STATE_HOME": home,
            "AZURE_CONFIG_DIR": str(Path(home) / "cli"),
            "AZURE_CORE_COLLECT_TELEMETRY": "false", "AZURE_CORE_CHECK_VERSION": "false",
            "AZURE_EXTENSION_USE_DYNAMIC_INSTALL": "no",
        }
        command = ["azure-double", "start", "--output", "json", "--portal-port", "0"]
        for service in ("resource-manager", "authority", "graph", "key-vault"):
            if scheme == "https":
                command.extend([f"--{service}-origin", "https://localhost:0"])
            else:
                command.extend([f"--{service}-port", "0"])
        with subprocess.Popen(command, env=env, stdout=subprocess.PIPE) as server:
            try:
                if not select.select([server.stdout], [], [], 10)[0]:
                    raise TimeoutError("Azure Double did not report readiness")
                endpoints = json.loads(server.stdout.readline())["endpoints"]
                for key in ("resourceManager", "authority", "graph", "keyVault", "portal"):
                    port = urlsplit(endpoints[key]).port
                    origin = "http://127.0.0.1" if key == "portal" else f"{scheme}://localhost"
                    assert port and endpoints[key] == f"{origin}:{port}/", (key, endpoints[key])
                if scheme == "https":
                    root = Path(home) / "root.pem"
                    root.write_bytes(subprocess.check_output(
                        ["azure-double", "certificate", "export"], env=env, timeout=10,
                    ))
                    env["REQUESTS_CA_BUNDLE"] = str(root)
                    # The fetch of ARM_CLOUD_METADATA_URL reads Python's default trust, not the bundle above.
                    env["SSL_CERT_FILE"] = str(root)
                register(env, endpoints)
                list_clouds(env, endpoints)
            finally:
                server.terminate()


if __name__ == "__main__":
    main()
