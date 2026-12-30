# The product: the azure-double executable built for Azure Linux 4 from this commit, placed at the
# root of the build context. It exports its installation root, which the client image trusts. It
# starts with no tenant: the driver creates the tenant it signs in to through the management API.
FROM mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
ENV XDG_STATE_HOME=/tmp/service-bus-acceptance-state
COPY --chmod=0755 azure-double /usr/local/bin/azure-double
RUN mkdir -m 0755 /acceptance && chown 65532:65532 /acceptance
USER 65532:65532
RUN /usr/local/bin/azure-double certificate export > /acceptance/product-root.pem
ENTRYPOINT ["/usr/local/bin/azure-double"]
