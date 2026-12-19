# Run Azure Double with Docker

Azure Double's own instructions use [Podman](https://podman.io/). Docker runs the same release image. This page gives the Docker form of each step in [Installation](../README.md#installation), [Usage](../README.md#usage), and [Run in a container](container-image.md).

Install [Docker](https://docs.docker.com/get-started/get-docker/) and the [GitHub CLI](https://cli.github.com/), then sign in with `gh auth login`. On a Mac or Windows, start [Docker Desktop](https://docs.docker.com/desktop/), which runs Linux containers by default.

## Download and load the image

Set `version` to the newest build in Bash or PowerShell, as [Installation](../README.md#installation) shows. Then, in either shell, download the image for Docker's CPU and load it:

```shell
gh release download "v$version" --repo Azure/double --pattern "*-linux-$(docker version --format '{{.Server.Arch}}').tar.gz" --output azure-double.tar.gz --clobber
docker load -i azure-double.tar.gz
```

To check the image against the release's `SHA256SUMS` before you load it, follow [Run a release image](container-image.md#run-a-release-image), with `docker version --format '{{.Server.Arch}}'` in place of `podman info --format '{{.Host.Arch}}'`.

## Run it

The root file system is read-only, so give Docker a writable `/tmp`, where Azure Double keeps its state, with `--tmpfs /tmp`. Podman provides one by default.

```shell
docker run -d --name double --read-only --tmpfs /tmp --pull=never -p 127.0.0.1:7400-7404:7400-7404 "localhost/azure-double:$version"
docker logs double
```

Open the portal at http://127.0.0.1:7400/. Stop Azure Double with `docker rm -f double`.

For the other commands in [Run in a container](container-image.md), use `docker` in place of `podman`, and add `--tmpfs /tmp` to each `docker run` that uses `--read-only`.
