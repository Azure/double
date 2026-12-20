# Run Azure Double in a container

Azure Double runs in a container image built on Azure Linux 4 core, with its Linux executable and the released [Azure CLI](https://learn.microsoft.com/cli/azure/). [Usage](../README.md#usage) shows how to run the bundled client without installing it on the host.

The image needs no network when it runs, runs as a non-root user, and works with a read-only root file system.

## The Containerfile

[`container/Containerfile`](../container/Containerfile) has these instructions:

```dockerfile
# cargo xtask image passes the runtime prepared by cargo xtask image --prepare.
ARG AZURE_DOUBLE_RUNTIME
FROM ${AZURE_DOUBLE_RUNTIME}

COPY --chmod=0755 azure-double /usr/local/bin/azure-double
ENV XDG_STATE_HOME=/tmp
USER 65532:65532
EXPOSE 7400 7401 7402 7403 7404
ENTRYPOINT ["/usr/local/bin/azure-double"]
CMD ["start", "--bind", "0.0.0.0", "--portal-bind", "0.0.0.0", "--resource-manager-origin", "https://localhost:7401", "--authority-origin", "https://localhost:7402", "--graph-origin", "https://localhost:7403", "--key-vault-origin", "https://localhost:7404"]
```

Each line is there for a reason:

- `FROM` uses the prepared runtime: the pinned Azure Linux 4 core, the pinned Python package, and the official Azure CLI archive checked against its SHA-256. The runtime keeps the archive's license and notices and the RPM licenses, and adds the license texts of two Python packages that the archive ships without one. `cargo xtask image` fails when another package of the Azure CLI has no license text. With Azure CLI 2.94.1 the runtime is about 514 MB, which makes the release image about 525 MB uncompressed. The release image before the client was about 90 MB. It includes a shell, `cat`, `stat` and `curl`. The checks below use the shell's `/dev/tcp` for plain HTTP, and `curl` for HTTPS.
- `COPY` puts the executable in `/usr/local/bin` with mode `0755`. This final file-system layer adds only that executable.
- `ENV XDG_STATE_HOME=/tmp` moves the installation root, where Azure Double keeps its state, to `/tmp/azure-double`. The default location is under the user's home directory, which is read-only or absent in a container. Podman mounts a writable memory file system on `/tmp` when the root file system is read-only, so the state has a place to live. It lasts as long as the container, and removing the container removes it.
- `USER 65532:65532` runs the executable as an unprivileged user and group, so the process has no root rights in the container.
- `EXPOSE` documents the portal's port, 7400, and the four ports that serve the emulated services: 7401 Resource Manager, 7402 sign-in authority, 7403 Microsoft Graph and 7404 Key Vault.
- `ENTRYPOINT` makes the container the executable, so arguments after the image name are `azure-double` arguments.
- `CMD` is the default arguments. `--bind 0.0.0.0 --portal-bind 0.0.0.0` makes the portal and the services listen on every address in the container, which is what lets a published port reach them. `--resource-manager-origin`, `--authority-origin`, `--graph-origin` and `--key-vault-origin` serve Resource Manager, the sign-in authority, Microsoft Graph and Key Vault over HTTPS at `localhost`, which the Azure CLI and other clients that refuse plain HTTP need. The portal stays on plain HTTP. Without a default command the executable prints its help and exits, and the container stops at once.

The image needs no network when it runs: the services are in the executable, and the test runs the image with `--network none`.

## Run a release image

Each GitHub Release of Azure Double holds the image for each Linux architecture: `azure-double-<version>-linux-amd64.tar.gz` for x86-64 and `azure-double-<version>-linux-arm64.tar.gz` for arm64. Each file is the image that the Containerfile above builds around the release's static executable for that architecture, saved with `podman save --format docker-archive` and compressed with gzip. Inside, the image is named `localhost/azure-double:<version>`. The release doesn't push the image to a registry. A [next pre-release](releases.md#next-pre-releases) holds the same files with its build version, such as `0.1.0-next.3`.

Set up the container engine as [Installation](../README.md#installation) describes, or use [Docker](docker.md). The image to download is for the CPU of the machine that runs your containers, which the engine reports. A Mac with Apple silicon runs arm64 Linux containers, and an Intel Mac runs amd64 ones. In Bash, set the version and the architecture, download the image file and `SHA256SUMS`, then check the file before you load it:

```shell
version=1.2.3
arch=$(podman info --format '{{.Host.Arch}}')
gh release download "v$version" --repo Azure/double --pattern "*-$version-linux-$arch.tar.gz" --pattern SHA256SUMS
grep -- "-$version-linux-$arch.tar.gz" SHA256SUMS | sha256sum -c
```

Replace `1.2.3` with the release's version. On macOS, use `shasum -a 256 -c` in place of `sha256sum -c`. Either command must print the file name and `OK`. In PowerShell, set `$version = '1.2.3'` and `$arch = podman info --format '{{.Host.Arch}}'`, run the same `gh release download` line, then compare `(Get-FileHash "azure-double-$version-linux-$arch.tar.gz").Hash` with the file's line in `SHA256SUMS`, ignoring letter case. Then load the image and run it with a read-only root file system, with the portal and the four service ports published on the loopback address of the host:

```shell
podman load -i "azure-double-$version-linux-$arch.tar.gz"
podman run -d --name double --read-only --pull=never -p 127.0.0.1:7400-7404:7400-7404 "localhost/azure-double:$version"
```

`podman load` prints `Loaded image: localhost/azure-double:<version>`. The rest of this page applies to the release image as well as to one you build.

`--pull=never` makes the command fail rather than contact a registry if the image isn't loaded.

## Build the Image

Prepare the client runtime with network access, then package the executable and build the final image offline:

```shell
cargo xtask image --prepare
cargo xtask package --target x86_64-unknown-linux-musl
cargo xtask image
cargo xtask artifact-check
podman load --input <image-archive>
```

Use `aarch64-unknown-linux-musl` on an arm64 engine. Replace `<image-archive>` with the path to the saved `*-linux-amd64.tar.gz` or `*-linux-arm64.tar.gz` image that the task lists. The build and artifact checker remove their image tags, so load this archive before running it. [The image task](xtask.md#cargo-xtask-image) describes the runtime cache and checks. The final build uses `--network none --pull=never`, so a missing prepared runtime fails with instructions instead of downloading anything.

## Run the Image

Run it with a read-only root file system and publish the portal and the four service ports on the loopback address of the host. Replace `<image-reference>` with the complete reference that `cargo xtask image` prints, such as `localhost/azure-double:0.1.0`:

```shell
podman run --detach --name double --read-only --pull=never --publish 127.0.0.1:7400-7404:7400-7404 "<image-reference>"
```

Naming `127.0.0.1` keeps the ports reachable from the host only. A `--publish` without a host address, or with `0.0.0.0`, exposes the portal and the sign-in authority, Microsoft Graph, Key Vault and Resource Manager emulators to every machine that reaches the host, and any of those machines can call them, so publish on a wider address only on purpose.

Add `--network none` and the container still starts, and nothing outside it can reach it.

`podman logs double` lists the endpoints and two warnings about `0.0.0.0`.

The image's command binds `0.0.0.0`, because inside a container `127.0.0.1` is the container's own loopback address, which a published port can't reach. Open the portal at `http://127.0.0.1:7400/` on the host. The management API has no authentication, so publish port 7400 only on the host's loopback address. That limits the host's side. Another container on the same container network reaches the container's own address directly, so don't run untrusted containers on its network. [Choose the addresses that listeners bind](start-azure-double.md#choose-the-addresses-that-listeners-bind) explains both options.

## Check that it is ready

The readiness endpoint is `GET /api/status` on the portal. It answers `200` with `"status":"ready"` when the services are up. From the host, through the published port:

```console
$ curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:7400/api/status
200
```

In a container with `--network none`, ask from inside it. The shell's `/dev/tcp` needs nothing else:

```console
$ podman exec double bash -c 'exec 3<>/dev/tcp/127.0.0.1/7400; printf "GET /api/status HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n" >&3; cat <&3'
HTTP/1.0 200 OK
content-type: application/json
...
```

The response body includes the provider roster:

```json
{
  "status": "ready",
  "version": "0.1.0",
  "portal": {"status": "running", "address": "http://127.0.0.1:7400/"},
  "capabilities": ["directory check"],
  "providers": {
    "integrations": [],
    "notStarted": [],
    "running": [
      {"name": "clock", "reason": "core", "summary": "The instance's one service clock."},
      {"name": "arm", "reason": "asked", "summary": "Azure Resource Manager cloud metadata."},
      {"name": "devops", "reason": "asked", "summary": "The Azure DevOps emulator."},
      {"name": "directory", "reason": "asked", "summary": "The tenant store, and the tenant management operations."},
      {"name": "authority", "reason": "asked", "summary": "The Microsoft Entra sign-in authority."},
      {"name": "key-vault", "reason": "asked", "summary": "Azure Key Vault secrets."},
      {"name": "mail", "reason": "asked", "summary": "The fake mail system."},
      {"name": "monitor", "reason": "asked", "summary": "The request view and the Activity Log."},
      {"name": "graph", "reason": "asked", "summary": "Microsoft Graph v1.0 reads."},
      {"name": "faults", "reason": "core", "summary": "The instance's fault rules."}
    ]
  }
}
```

A script polls until the answer arrives.

## Export the root certificate

Export the root certificate from the running container, to give it to a client on the host:

```console
$ podman exec double azure-double certificate export > azure-double-root.pem
$ head -1 azure-double-root.pem
-----BEGIN CERTIFICATE-----
```

The installation root is `/tmp/azure-double`, owned by `65532:65532` with mode `0700`. The image's command serves HTTPS, so `start` creates it.

The services present a certificate for `localhost` from that root. A client on the host that trusts the root reaches them through the published ports:

```console
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert azure-double-root.pem https://localhost:7403/
501
```

`501` is the answer for a path no provider serves, so the handshake worked. Each container makes its own root, so export it again after you replace the container. The [Azure CLI](https://learn.microsoft.com/cli/azure/use-azure-cli-successfully-troubleshooting#work-behind-a-proxy) reads one bundle of trusted certificates, named by `REQUESTS_CA_BUNDLE`, in place of the system's, so give it the public certificate authorities and this root together. On Debian or Ubuntu, for one shell:

```console
$ cat /etc/ssl/certs/ca-certificates.crt azure-double-root.pem > azure-double-bundle.pem
$ export REQUESTS_CA_BUNDLE="$PWD/azure-double-bundle.pem"
```

On macOS, use `/etc/ssl/cert.pem` in place of `/etc/ssl/certs/ca-certificates.crt`. To sign in with the Azure CLI, follow [Sign in with the Azure CLI](services/arm/README.md#sign-in-with-the-azure-cli).

## Import a tenant

The image holds the `azure-double` command, so `podman exec` runs the management commands without installing anything on the host. The command in the container reaches the portal at `127.0.0.1:7400`, and the tenant seed document has to reach the container. Copy it in and import it:

```console
$ podman cp contoso.json double:/tmp/contoso.json
$ podman exec double azure-double tenant import --document /tmp/contoso.json
tenant                  96105bea-7666-4165-8e4e-220407addb9b
displayName             Contoso Harness
users                   4
...
```

Reading the document from standard input works too: `podman exec -i double azure-double tenant import --document /dev/stdin < contoso.json`. A tenant that already exists needs the version you read, and the command says so: it answers `VersionRequired` and shows the `--if-match` value to send. A new container starts without the tenant, so import it again after you replace the container. Pasting the quickstart on the same container again reports that the seed directory and the tenant exist, then runs the client as before. The [management guide](management.md) describes the other management commands.

## The behavior test

The [`container_image`](../xtask/tests/container_image.rs) test builds this image, runs it with `--network none` and a read-only root file system, waits for the readiness answer, and checks that the container runs as `65532:65532`, answers a management operation, and writes the installation root under `XDG_STATE_HOME`. See [Run the checks locally](local-checks.md#container-image-test) for the command.
