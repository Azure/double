# The product: the azure-double executable built for Azure Linux 4 from this commit, placed at the
# root of the build context. It exports its installation root, which the client image trusts. It
# starts with no tenant: the driver creates the tenant it signs in to through the management API.
FROM mcr.microsoft.com/azurelinux/core:4-2026122201@sha256:52b703b16f917620c0d131d74d11921c31961371df87572b635575fa616d32e1
ENV XDG_STATE_HOME=/tmp/service-bus-acceptance-state
COPY --chmod=0755 azure-double /usr/local/bin/azure-double
RUN mkdir -m 0755 /acceptance && chown 65532:65532 /acceptance
USER 65532:65532
RUN /usr/local/bin/azure-double certificate export > /acceptance/product-root.pem
ENTRYPOINT ["/usr/local/bin/azure-double"]
