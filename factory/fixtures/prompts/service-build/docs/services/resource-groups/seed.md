# Seed test data

[Resource groups](README.md) / Seed test data

This guide creates a fictional resource group.

With the emulator's address in `ENDPOINT`, this command seeds a group:

```console
$ curl -s -X PUT "$ENDPOINT/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups/contoso-test-rg?api-version=2022-09-01" -H "Content-Type: application/json" -d '{"location": "eastus"}'
{"id":"/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/contoso-test-rg","name":"contoso-test-rg","type":"Microsoft.Resources/resourceGroups","location":"eastus","properties":{"provisioningState":"Succeeded"}}
```
