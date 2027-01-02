# The product: the azure-double executable built for Azure Linux 4 from this commit, placed at the
# root of the build context. It exports its installation root, which the client image trusts, and
# seeds the synthetic tenant the client signs in to.
FROM mcr.microsoft.com/azurelinux/core:4-2026122201@sha256:52b703b16f917620c0d131d74d11921c31961371df87572b635575fa616d32e1
COPY --chown=65532:65532 tests/acceptance/storage/tenant.json /acceptance/tenant.json
ENV AZURE_DOUBLE_SEED=/acceptance/tenant.json XDG_STATE_HOME=/tmp/queue-acceptance-state
COPY --chmod=0755 azure-double /usr/local/bin/azure-double
USER 65532:65532
RUN /usr/local/bin/azure-double certificate export > /acceptance/product-root.pem
ENTRYPOINT ["/usr/local/bin/azure-double"]
