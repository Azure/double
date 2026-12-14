# Supported functionality that Azure Double emulates

Each row names an emulated service, its status, the listener that receives its requests, and its operations matrix.

## Services

| Service | Status | Listener | Operations |
|---|---|---|---|
| Azure Key Vault (vault data plane, `{vault-name}.vault.azure.net`) | Partially implemented: the secrets data plane only | Key Vault listener, port 7404 | [Operation coverage](providers/key-vault/README.md#operation-coverage) |
| Azure Monitor Activity Log (read-only, from the request log) | Partially implemented: Resource Manager writes only, with no HTTP endpoint | None: `azure-double monitor activity-log list` and the management API | [Operation coverage](providers/monitor/README.md#operation-coverage) |
