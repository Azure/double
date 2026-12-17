# Supported functionality that Azure Double emulates

Each row names an emulated service, its status, the listener that receives its requests, and its operations matrix.

## Services

| Service | Status | Listener | Operations |
|---|---|---|---|
| Azure DevOps | Local client compatibility only; not reference-validated | Opt-in DevOps listener (`--devops-port` or `--devops-origin`) | [Operation coverage](services/azure-devops/operations.md) |
| Azure Key Vault (vault data plane) | Partially implemented: the secrets data plane, at the listener's own address and at the [local endpoint of each vault created through Resource Manager](services/key-vault/vaults.md) | Key Vault listener, at the loopback vault address Azure Double reports (for example `https://localhost:7404/`; the port is an example, not a fixed value) | [Operation coverage](services/key-vault/README.md#operation-coverage) |
| Microsoft Entra ID authority (sign-in, tokens, discovery and sign-out) | Partially implemented: the flows that the authority page describes | Authority listener, port 7402 | [Microsoft Entra ID authority](services/entra/README.md) |
| Microsoft Graph (v1.0 directory reads and membership checks) | Partially implemented: the directory reads that the Graph page describes | Microsoft Graph listener, port 7403 | [Microsoft Graph](services/graph/README.md) |
| Managed identity (IMDS and App Service token endpoints) | Not implemented: no provider serves its token routes, so the listener answers `501` to every path it doesn't check first | Managed identity listener, at the origin that `--managed-identity-origin` names | [Run the managed identity listener](start-azure-double.md#run-the-managed-identity-listener) |
| Azure Resource Manager | Partially implemented: cloud discovery and three Key Vault vault operations, [Vaults - Create Or Update, Vaults - Get and Vaults - Delete](services/key-vault/vaults.md). Other resource operations return `501` | Resource Manager listener, port 7401 | [Register a local cloud](services/arm/README.md) |

## Not emulated

- Azure RBAC: no provider emulates it. There are no role definitions, role assignments at any scope, scope inheritance or deny assignments. Key Vault's `grants` emulate its access-policy model.
- Regions: no provider has a region concept or a regional endpoint.
