FROM mcr.microsoft.com/azurelinux/core:4-2026122201@sha256:52b703b16f917620c0d131d74d11921c31961371df87572b635575fa616d32e1
ENV XDG_STATE_HOME=/tmp/storage-listing-state
COPY --chmod=0755 azure-double /usr/local/bin/azure-double
USER 65532:65532
RUN /usr/local/bin/azure-double certificate export > /tmp/product-root.pem
ENTRYPOINT ["/usr/local/bin/azure-double"]
