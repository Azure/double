"""Run the Key Vault suite's version commands against synthetic installed metadata."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import unittest


DOTNET = Path("/acceptance/dotnet")
ASSEMBLY = DOTNET / "KeyVaultAcceptance.dll"


class VersionProbes(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        suite = Path(__file__).with_name("suite.toml")
        cls.clients = {
            client["name"]: client
            for client in tomllib.loads(suite.read_text(encoding="utf-8"))["client"]
        }

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.metadata = Path(directory.name)

    def probe(self, name):
        client = self.clients[name]
        # The acceptance harness appends package names in sorted order.
        return subprocess.run(
            [*client["version_command"], *sorted(client["versions"])],
            env=dict(os.environ, PYTHONPATH=str(self.metadata), PYTHONNOUSERSITE="1"),
            capture_output=True,
            text=True,
            timeout=10,
        )

    def releases(self, name):
        declared = self.clients[name]["versions"]
        releases = {
            package: f"8.10.{index}"
            for index, package in enumerate(sorted(declared), start=1)
        }
        self.assertTrue(releases)
        for package, version in releases.items():
            self.assertNotEqual(declared[package], version)
        return releases

    def start_dotnet_fixture(self):
        # Fail if the disposable fixture already contains a runner. Never replace one.
        DOTNET.mkdir()
        self.addCleanup(shutil.rmtree, DOTNET)

    def dotnet_metadata(self):
        self.start_dotnet_fixture()
        ASSEMBLY.touch()
        releases = self.releases("dotnet-secrets")
        target = {}
        libraries = {}
        for package, version in releases.items():
            key = f"{package}/{version}"
            asset = f"{package}.dll"
            target[key] = {"runtime": {f"lib/net10.0/{asset}": {}}}
            libraries[key] = {"type": "package"}
            (DOTNET / asset).touch()
        ASSEMBLY.with_suffix(".deps.json").write_text(
            json.dumps({
                "runtimeTarget": {"name": "fixture"},
                "targets": {"fixture": target},
                "libraries": libraries,
            }),
            encoding="utf-8",
        )
        return releases

    def python_metadata(self):
        releases = self.releases("python-secrets")
        for package, version in releases.items():
            dist = self.distribution(package, version)
            dist.mkdir()
            (dist / "METADATA").write_text(
                f"Name: {package}\nVersion: {version}\n\n", encoding="utf-8"
            )
        return releases

    def distribution(self, package, version):
        return self.metadata / f"{package.replace('-', '_')}-{version}.dist-info"

    def assert_releases(self, name, releases):
        result = self.probe(name)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "".join(f"{v}\n" for v in releases.values()))

    def assert_missing(self, name, diagnostic):
        result = self.probe(name)
        self.assertNotEqual(result.returncode, 0, result)
        self.assertEqual(result.stdout, "")
        self.assertIn(diagnostic, result.stderr)

    def test_dotnet_reads_deployed_runtime_versions(self):
        self.assert_releases("dotnet-secrets", self.dotnet_metadata())

    def test_dotnet_rejects_missing_assembly(self):
        self.start_dotnet_fixture()
        self.assert_missing("dotnet-secrets", "missing runner assembly")

    def test_dotnet_rejects_missing_manifest(self):
        self.start_dotnet_fixture()
        ASSEMBLY.touch()
        self.assert_missing("dotnet-secrets", "KeyVaultAcceptance.deps.json")

    def test_dotnet_rejects_manifest_without_deployed_asset(self):
        first = next(iter(self.dotnet_metadata()))
        (DOTNET / f"{first}.dll").unlink()
        self.assert_missing("dotnet-secrets", f"{first}, got []")

    def test_python_reads_installed_distribution_versions(self):
        self.assert_releases("python-secrets", self.python_metadata())

    def test_python_rejects_missing_distribution(self):
        package, version = next(iter(self.python_metadata().items()))
        shutil.rmtree(self.distribution(package, version))
        self.assert_missing("python-secrets", f"No package metadata was found for {package}")


if __name__ == "__main__":
    unittest.main()
