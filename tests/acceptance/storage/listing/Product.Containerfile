FROM mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
ENV XDG_STATE_HOME=/tmp/storage-listing-state
COPY --chmod=0755 azure-double /usr/local/bin/azure-double
USER 65532:65532
RUN /usr/local/bin/azure-double certificate export > /tmp/product-root.pem
ENTRYPOINT ["/usr/local/bin/azure-double"]
