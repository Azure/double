# Differences from Azure

[Resource groups](README.md) / Differences from Azure

Each row is a difference a test can see, from the [coverage matrix](clients.md#cases-by-client).

| Feature | Azure Double | Azure | Source |
|---|---|---|---|
| Deleting a resource group that still holds resources deletes those resources too. | Deletes only the group | Deletes its resources too | Matrix |
| `rg-created-vs-existing` | Doesn't implement the case | No source shows the status for an existing group | Matrix |
| `bearer-token-after-claims-challenge` | Never sends a claims challenge | Sends one when it revokes a session | Matrix |
