# Run Azure Double with Docker

Azure Double's own instructions use [Podman](https://podman.io/). Docker runs the same release image. This page gives the Docker form of each step in [Installation](../README.md#installation) and [Run Azure Double in a Container](container-image.md).

Install [Docker](https://docs.docker.com/get-started/get-docker/). On a Mac or Windows, start [Docker Desktop](https://docs.docker.com/desktop/), which runs Linux containers by default.

## Pull and Run

To pull the latest release, start it, and print the address of each fake, paste this in Bash or PowerShell. Paste it again later to replace it with a newer release. That removes the running Azure Double and everything it holds. The first time, `docker rm` reports that there's no container named `double`, and the rest runs.

```shell
docker rm -f double
docker run -d --name double --read-only --tmpfs /tmp --pull always -p 127.0.0.1:7400-7404:7400-7404 ghcr.io/azure/double:latest
docker logs double
```

The root file system is read-only, so `--tmpfs /tmp` gives Azure Double a writable `/tmp`, where it keeps its state. Podman provides one by default. To check the image against the release's `SHA256SUMS` before you load it, follow [Run a release image](container-image.md#run-a-release-image), with `docker version --format '{{.Server.Arch}}'` in place of `podman info --format '{{.Host.Arch}}'`.

Open the portal at http://127.0.0.1:7400/. Stop Azure Double with `docker rm -f double`.

To replace an existing container, follow [Pull and Run](#pull-and-run) above. When running an image loaded from a release archive, add `--tmpfs /tmp` to the [release image's run command](container-image.md#run-a-release-image) and use `docker` in place of `podman`.

For the [Getting Started](getting-started.md) walkthrough, use `docker` in place of `podman`. In the command that starts the Azure CLI container, omit `--replace`. If a previous walkthrough left a container named `az`, remove it first with `docker rm -f az`.
