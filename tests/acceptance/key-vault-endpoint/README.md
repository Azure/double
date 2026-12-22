# Vault endpoints with released clients

This check shows that a vault created through Azure Double's local Resource Manager gets a local endpoint that the released .NET clients use as is. It runs in one container whose only network interface is loopback.

[`dotnet/Program.cs`](dotnet/Program.cs) uses `Azure.ResourceManager` 1.14.0 to create a resource group, at api-version `2024-11-01`, which it sets because the client's default for resource groups is older. Its `ArmEnvironment` names the audience `https://management.azure.com/`, as the public cloud does, which the resource group routes and the vault routes both accept. It uses `Azure.ResourceManager.KeyVault` 1.5.0 to create a vault in that group, checks that `properties.vaultUri` names a host under `vault.azure-double.localhost` that resolves to loopback, and reads the vault back. Its access policy names the client's service principal in capitals while the directory spells it in lowercase. An update with two policies for the same object ID in two letter cases is then refused with 400 and leaves that policy in place. It hands the vault's `vaultUri` to `Azure.Security.KeyVault.Secrets` 4.12.0 and sets and reads a secret. An update whose `AccessPolicies` the management client leaves unset, which the client sends as an empty array, is accepted, and the secret client then gets 403. It then deletes the vault and checks that the endpoint and the vault are both gone. Every request the two clients send is recorded by host, and the last case checks that each host was a local name that resolves to loopback.

The clients keep their defaults: challenge resource verification stays on, instance discovery stays on, and the client trusts Azure Double's root certificate through `SSL_CERT_FILE` only. With default options, the credential also asks the public cloud's instance discovery endpoint about the authority. That request fails because the container has no network, and the credential goes on with the authority as given. The run prints the hosts the credential asked as a `NOTE` line.

## Run it

The reported runs used two images built on Azure Linux 3.0 (glibc 2.38) and ran as uid 65534 with `--network none`. Another image can work if it provides the same pieces:

- Bash 5 with coreutils, `grep` and glibc's `getent`. The script uses `mktemp`, `seq`, `cut`, `sort`, `tr`, `head`, `tail`, `ls`, `id` and `sleep`.
- Python 3 (3.12 in the reported runs), standard library only. The script uses it to read JSON and to import the synthetic tenant.
- The .NET 10 SDK (10.0.405 in the reported runs) on `PATH`, and a directory with the NuGet packages that [`packages.lock.json`](dotnet/packages.lock.json) pins. The restore runs offline from that directory.
- The `azure-double` executable built for the image's architecture.
- A resolver that maps names under `localhost` to loopback. On Azure Linux 3.0, glibc's `myhostname` module comes from the `systemd-libs` package (`/usr/lib64/libnss_myhostname.so.2`), which the base `core` image doesn't include, and the `hosts` line of `/etc/nsswitch.conf` must list it. The reported images installed `systemd-libs` and set `hosts: files myhostname dns`. Once the module is installed, [`nsswitch.conf`](nsswitch.conf) (`hosts: files myhostname`) does the same; mount it if the image's own file doesn't list `myhostname`:

```bash
podman run --rm --init --network none --user 65534 \
  -v "$PWD/tests:/work/tests:ro" -v "$PWD/azure-double:/work/azure-double:ro" \
  -v "$PWD/tests/acceptance/key-vault-endpoint/nsswitch.conf:/etc/nsswitch.conf:ro" \
  -v "$PACKAGES:/packages:ro" "$IMAGE" \
  bash /work/tests/acceptance/key-vault-endpoint/run.sh /work/azure-double /packages
```

The script stops with `FAIL setup` if the container has a network interface other than loopback, or if `probe.vault.azure-double.localhost` doesn't resolve to loopback. Otherwise it prints one `PASS` or `FAIL` line per case and ends with `result: passed` or `result: failed`.

## What it doesn't show

- The Python clients aren't covered. With default options, `azure-identity` 1.27.1 asks the public cloud's instance discovery endpoint before it requests a token from an authority it doesn't know, and fails when that request can't be sent.
- A resolver that doesn't follow RFC 6761 for names under `localhost` can't reach a created vault without a custom transport or a hosts-file entry.
- It doesn't compare any answer with live Azure.
