# Manage storage accounts

[Azure Storage](README.md) / Manage storage accounts

Create, list, update, and delete storage accounts with the Azure CLI against the local Resource Manager endpoint.

## Set up the Azure CLI

Start Azure Double with the listeners your test uses, as [Connect a client](connect.md#start-the-listeners) shows. Follow the [local Azure CLI routing and certificate setup](../../cli.md#run-a-client-scenario), and [sign in with the Azure CLI](../../clients/azure-cli.md#sign-in). The commands below were checked with Azure CLI 2.94.1.

## Create an account and read its keys

Create a [resource group](../arm/operations.md#create-and-read-resource-groups) and an account in it, as you would in Azure, then list the account's keys:

```sh
az group create --name queues --location westus
az storage account create --name contosoqueues --resource-group queues
az storage account keys list --account-name contosoqueues --resource-group queues
```

Creating an account generates `key1` and `key2`. `az storage account show` returns the account without its keys. Running `az storage account create` again for the same account updates its SKU and tags and keeps its keys, queues, containers, and blobs.

## List accounts

Use `az storage account list` for the selected subscription, or add `--resource-group <group>` to list one resource group. Group names ignore case. Each list returns the same documents as `az storage account show`, without keys, and a group or subscription without accounts gives an empty list. Compare membership without assuming an order.

## Update an account

Replace the tags, switch the standard SKU, and clear the tags of an existing `metadataclitags` account in the fictional resource group `metadata-group`:

```bash
az storage account update --resource-group metadata-group --name metadataclitags --tags env=new purpose=metadata
az storage account update --resource-group metadata-group --name metadataclitags --sku Standard_GRS
az storage account update --resource-group metadata-group --name metadataclitags --tags ""
az storage account show --resource-group metadata-group --name metadataclitags --query '{tags:tags,sku:sku.name}'
```

The final read shows an empty tag map and `Standard_GRS`. The Azure CLI reads the account before it sends the update (`PATCH`). The account keeps its keys, queues, containers, and blobs, and both lists show the change. A Python `azure-mgmt-storage` 25.3.0 client calls `storage_accounts.update` the same way, as [`test_sdk_switch_standard_sku`](../../../tests/acceptance/storage/update/run.py#L150) shows.

## Delete an account

Delete the account with `az storage account delete --name <account> --resource-group <group> --yes`. The delete frees the account's name and its hold on the resource group. A new account with the same name gets new keys and starts with no data, and old keys stop working. Other accounts keep theirs.

Delete the account before you [delete its resource group](../arm/operations.md#delete-resource-groups).

[Operations](operations.md#resource-manager) lists the request fields each command sends and what Azure Double answers.
