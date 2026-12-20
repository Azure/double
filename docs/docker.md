# Run Azure Double with Docker

Azure Double's own instructions use [Podman](https://podman.io/). Docker runs the same release image. This page gives the Docker form of each step in [Installation](../README.md#installation) and [Run Azure Double in a Container](container-image.md). For [Usage](../README.md#usage), use `docker` in place of `podman`.

Install [Docker](https://docs.docker.com/get-started/get-docker/) and the [GitHub CLI](https://cli.github.com/), then sign in with `gh auth login`. On a Mac or Windows, start [Docker Desktop](https://docs.docker.com/desktop/), which runs Linux containers by default.

## Download and run

To download the newest build, start it, and print the address of each fake, paste this in Bash or PowerShell. Paste it again later to replace it with a newer build. That removes the running Azure Double and everything it holds. The first time, `docker rm` reports that there's no container named `double`, and the rest runs.

```shell
docker rm -f double
gh release download $(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName') --repo Azure/double --pattern "*-linux-$(docker version --format '{{.Server.Arch}}').tar.gz" --output azure-double.tar.gz --clobber
docker load -i azure-double.tar.gz
docker run -d --name double --read-only --tmpfs /tmp --pull=never -p 127.0.0.1:7400-7404:7400-7404 "localhost/azure-double:$(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName[1:]')"
docker logs double
```

If `docker run` reports that it doesn't know the image, a newer build came out while the block ran: paste it again.

The root file system is read-only, so `--tmpfs /tmp` gives Azure Double a writable `/tmp`, where it keeps its state. Podman provides one by default. To check the image against the release's `SHA256SUMS` before you load it, follow [Run a release image](container-image.md#run-a-release-image), with `docker version --format '{{.Server.Arch}}'` in place of `podman info --format '{{.Host.Arch}}'`.

Open the portal at http://127.0.0.1:7400/. Stop Azure Double with `docker rm -f double`.

## Run the Bundled Azure CLI

With the container running, paste these commands in Bash or PowerShell:

```shell
docker exec double azure-double init --directory /tmp/seed
docker exec double azure-double tenant import --document /tmp/seed/tenant.json
docker exec double azure-double client run azure-cli --directory /tmp/seed --accept-local-authority -- account list --output table
```

The result is the fictional subscription `Contoso Test`. [Run a client scenario](cli.md#run-a-client-scenario) explains the separate client profile, certificate verification, and local-authority acknowledgment.

For the other commands in [Run Azure Double in a Container](container-image.md), use `docker` in place of `podman`, and add `--tmpfs /tmp` to each `docker run` that uses `--read-only`.
