# List resource groups

[Resource groups](README.md) / List resource groups

This guide reads the seeded groups back.

Open the **Resource groups** page in the Portal to see the subscription's groups. The screenshots show the page with two fictional groups.

![The Resource groups page in the light theme, listing two fictional resource groups](images/resource-groups-light.png)

![The Resource groups page in the dark theme, listing two fictional resource groups](images/resource-groups-dark.png)

This command lists the subscription's groups:

```console
$ curl -s -X GET "$ENDPOINT/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups?api-version=2022-09-01"
{"value":[{"id":"/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/contoso-test-rg","name":"contoso-test-rg","type":"Microsoft.Resources/resourceGroups","location":"eastus","properties":{"provisioningState":"Succeeded"}}]}
```
