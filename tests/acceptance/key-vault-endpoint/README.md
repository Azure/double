# Vault endpoints with released clients

This check shows that a vault created through Azure Double's local Resource Manager gets a local endpoint that the released .NET clients use as is. It runs in one Azure Linux 4 container whose only network interface is loopback.

[`dotnet/Program.cs`](dotnet/Program.cs) uses `Azure.ResourceManager.KeyVault` 1.5.0 to create a vault, checks that `properties.vaultUri` names a host under `vault.localhost` that resolves to loopback, and reads the vault back. It hands that address to `Azure.Security.KeyVault.Secrets` 4.12.0, sets and reads a secret, deletes the vault, and checks that the endpoint and the vault are both gone. Every request the two clients send is recorded by host, and the last case checks that each host was a local name that resolves to loopback.

The clients keep their defaults: challenge resource verification stays on, instance discovery stays on, and the client trusts Azure Double's root certificate through `SSL_CERT_FILE` only. With default options, the credential also asks the public cloud's instance discovery endpoint about the authority. That request fails because the container has no network, and the credential goes on with the authority as given. The run prints the hosts the credential asked as a `NOTE` line.

## Run it

You need an Azure Linux 4 image with Python 3 and the .NET 10 SDK, the `azure-double` executable, and a directory with the NuGet packages that [`packages.lock.json`](dotnet/packages.lock.json) pins. The image's resolver must map names under `localhost` to loopback; [`nsswitch.conf`](nsswitch.conf) does that with glibc's `myhostname` module. Mount it if the image has no `/etc/nsswitch.conf` of its own:

```bash
podman run --rm --init --network none --user 65534 \
  -v "$PWD/tests:/work/tests:ro" -v "$PWD/azure-double:/work/azure-double:ro" \
  -v "$PWD/tests/acceptance/key-vault-endpoint/nsswitch.conf:/etc/nsswitch.conf:ro" \
  -v "$PACKAGES:/packages:ro" "$IMAGE" \
  bash /work/tests/acceptance/key-vault-endpoint/run.sh /work/azure-double /packages
```

The script stops with `FAIL setup` if the container has a network interface other than loopback, or if `probe.vault.localhost` doesn't resolve to loopback. Otherwise it prints one `PASS` or `FAIL` line per case and ends with `result: passed` or `result: failed`.

## What it doesn't show

- The Python clients aren't covered. With default options, `azure-identity` 1.27.1 asks the public cloud's instance discovery endpoint before it requests a token from an authority it doesn't know, and fails when that request can't be sent.
- A resolver that doesn't follow RFC 6761 for names under `localhost` can't reach a created vault without a custom transport or a hosts-file entry.
- It doesn't compare any answer with live Azure.
