FROM mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
COPY --chown=65532:65532 fixture /fixture
ENV AZURE_DOUBLE_GRAPH_AUTHORITY=https://localhost:8444 XDG_STATE_HOME=/tmp/graph-evaluation-state
COPY --chmod=0755 azure-double /workspace/target/debug/azure-double
USER 65532:65532
RUN /workspace/target/debug/azure-double certificate export > /fixture/product-root.pem
ENTRYPOINT ["/workspace/target/debug/azure-double"]
