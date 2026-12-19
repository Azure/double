FROM 6e10ed6affd40cef99bbc928e215675a16a63c4589cad33d9146de20787b595d
COPY --chown=dev:dev fixture /fixture
COPY --chown=dev:dev product-state /tmp/graph-evaluation-state
COPY --chown=dev:dev azure-double /workspace/target/debug/azure-double
RUN chmod -R go-rwx /tmp/graph-evaluation-state
ENV AZURE_DOUBLE_GRAPH_AUTHORITY=https://localhost:8444 XDG_STATE_HOME=/tmp/graph-evaluation-state
