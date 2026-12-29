# The product: the azure-double executable built for Azure Linux 4 from this commit, placed at the
# root of the build context. It exports its installation root, which the client image trusts, and
# seeds the synthetic tenant the client signs in to.
FROM mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
COPY --chown=65532:65532 tests/acceptance/storage/tenant.json /acceptance/tenant.json
ENV AZURE_DOUBLE_SEED=/acceptance/tenant.json XDG_STATE_HOME=/tmp/queue-acceptance-state
COPY --chmod=0755 azure-double /usr/local/bin/azure-double
USER 65532:65532
RUN /usr/local/bin/azure-double certificate export > /acceptance/product-root.pem
ENTRYPOINT ["/usr/local/bin/azure-double"]
