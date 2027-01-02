# Differences from Azure

[Managed Identities for Azure Resources](README.md) / Differences from Azure

Where a test that passes locally can behave differently in Azure, with the source behind each row.

| Feature | Azure Double | Azure | Source |
|---|---|---|---|
| <a id="tokens"></a>Tokens | A request that passes the checks gets `501` and no token.<br>The installed `azure-double` executable includes no token provider. | IMDS and App Service issue a token for the identity. | [Get a token using HTTP](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http) |
| <a id="imds-address"></a>IMDS address | Serves `169.254.169.254` only when an interface has it.<br>Otherwise a client must read `AZURE_POD_IDENTITY_AUTHORITY_HOST`. | A virtual machine reaches IMDS at `169.254.169.254`.<br>Microsoft Learn doesn't document `AZURE_POD_IDENTITY_AUTHORITY_HOST`. | [Serve the IMDS address](../../start-azure-double.md#serve-the-imds-address) |
| <a id="other-token-sources"></a>Other token sources | These endpoints aren't emulated:<br>Azure Machine Learning<br>Service Fabric<br>Cloud Shell<br>Azure Arc | Each of these hosts has its own managed identity endpoint. | [Managed identities overview](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview) |
| <a id="user-assigned-identities"></a>User-assigned identity resources | Resource Manager serves no `userAssignedIdentities` operation. | Resource Manager creates, reads, lists, and deletes them. | [User-assigned identities REST reference](https://learn.microsoft.com/en-us/rest/api/managedidentity/user-assigned-identities) |
