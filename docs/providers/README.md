# Providers

Each provider emulates one Azure service. The [provider contract](../providers.md) describes what a provider implements.

| Page | Code | In the `azure-double` executable | What it does |
|---|---|---|---|
| [Azure DevOps](azure-devops/README.md) | [azure-double-devops](../../crates/azure-double-devops) | Yes; listener off by default | Runs local project, Git, and PR-extension workflows |
| [Azure Key Vault](key-vault/README.md) | [azure-double-keyvault](../../crates/azure-double-keyvault) | Yes | Emulates the Azure Key Vault secrets data plane |
| [Microsoft Entra ID](entra/README.md) | [azure-double-entra](../../crates/azure-double-entra) | Yes | Serves the local sign-in authority's flows and tokens |
| [Microsoft Graph](graph/README.md) | [azure-double graph](../../crates/azure-double/src/graph.rs) | Yes | Serves the v1.0 directory reads and membership checks |
| Managed identity listener | None | Listener only | Refuses requests without the App Service secret or the IMDS `Metadata` header; otherwise answers `501`, because no provider serves its token routes |
| Resource Manager listener | None | Listener only | Answers every request with `501` `unrouted`, because no provider serves Azure Resource Manager |
