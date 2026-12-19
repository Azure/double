FROM 6e10ed6affd40cef99bbc928e215675a16a63c4589cad33d9146de20787b595d
COPY --chown=dev:dev fixture /fixture
ENV AZURE_DOUBLE_GRAPH_AUTHORITY=https://localhost:8444 XDG_STATE_HOME=/tmp/graph-evaluation-state
COPY --chown=dev:dev azure-double /workspace/target/debug/azure-double
RUN /workspace/target/debug/azure-double certificate export > /fixture/product-root.pem
