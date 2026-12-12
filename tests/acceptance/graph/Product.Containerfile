FROM 6e10ed6affd40cef99bbc928e215675a16a63c4589cad33d9146de20787b595d
COPY --chown=dev:dev fixture /fixture
ENV AZURE_DOUBLE_GRAPH_AUTHORITY=https://localhost:8444 AZURE_DOUBLE_GRAPH_TIME=1800000000 XDG_STATE_HOME=/tmp/graph-evaluation-state
