# Azurite's image declares a /data volume, which Podman mounts and the acceptance check refuses.
# Copying its file system into an image without that declaration runs the same Azurite release
# with no mount; the suite keeps Azurite's storage in memory.
FROM mcr.microsoft.com/azure-storage/azurite:3.38.0@sha256:c26024d62bf4a5b88a40968afd217234c00e1fc9a4790dc6105d1ca7979f6eec AS azurite

FROM scratch
COPY --from=azurite / /
# The environment, working directory, and entry point repeat the pinned image's configuration, as
# `podman image inspect` prints it, because a copy of the file system doesn't carry them.
ENV PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin NODE_VERSION=22.23.4 YARN_VERSION=1.22.22 NODE_ENV=production
WORKDIR /opt/azurite
ENTRYPOINT ["docker-entrypoint.sh"]
