# Resource groups

Azure Double emulates [resource groups](https://learn.microsoft.com/azure/azure-resource-manager/management/manage-resource-groups-python) in the Azure Resource Manager control plane at api-version 2022-09-01. A test creates, checks, lists, and deletes resource groups in a subscription that exists only in the emulator. The [services page](../../services.md) describes the rest of Azure Double.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Point the released client at the emulator. |
| [Seed test data](seed.md) | Create a resource group. |
| [List resource groups](list.md) | Read the groups back in the Portal and through the API. |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call? |
| [Coverage](coverage.md) | Which operations does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
