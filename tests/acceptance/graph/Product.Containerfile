FROM mcr.microsoft.com/azurelinux/core:4-2026122201@sha256:52b703b16f917620c0d131d74d11921c31961371df87572b635575fa616d32e1
COPY --chown=65532:65532 fixture /fixture
ENV AZURE_DOUBLE_GRAPH_AUTHORITY=https://localhost:8444 XDG_STATE_HOME=/tmp/graph-evaluation-state
COPY --chmod=0755 azure-double /workspace/target/debug/azure-double
USER 65532:65532
RUN /workspace/target/debug/azure-double certificate export > /fixture/product-root.pem
ENTRYPOINT ["/workspace/target/debug/azure-double"]
