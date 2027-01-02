# Seed test data

[Azure Resource Manager](README.md) / Seed test data

Import a fictional tenant with two subscriptions, read their locations, create and check a resource group, deploy a template into it, and delete it.

A test seeds subscriptions by importing a tenant that holds them. The location list then answers for each one, and nothing needs to be seeded for the regions or zones.

Resource groups are created through Resource Manager and live in memory until Azure Double stops. The demonstrations below run in Bash with `curl`, in an empty folder on a machine where the default ports are free. Every name and ID in them is fictional.

## Start Azure Double

Set the addresses:

```text
export PORTAL=http://localhost:7400
export ARM=https://localhost:7401
export AUTHORITY=https://localhost:7402
```

Start Azure Double in the background, wait until it answers, and save the root certificate that `curl` checks the HTTPS listeners against:

```console
$ azure-double start > start.log 2>&1 &
$ curl -s -o /dev/null --retry 30 --retry-delay 1 --retry-connrefused "$PORTAL/api/management/tenants"
$ azure-double certificate export > root.pem
```

## Import a tenant with subscriptions

Generate a client secret, then import the tenant Contoso with an application, the Resource Manager service principal, and two subscriptions. The reply counts what the tenant holds, and `changes` lists the fields Azure Double filled in:

```console
$ SECRET=$(head -c 24 /dev/urandom | base64 | tr '+/' '-_')
$ curl -s -X POST "$PORTAL/api/management/tenants" -H "Content-Type: application/json" -d '{"document":{"organization":{"id":"11111111-1111-4111-8111-111111111111","displayName":"Contoso","verifiedDomains":[{"name":"contoso.example"}]},"applications":[{"id":"33333333-3333-4333-8333-333333333333","appId":"33333333-3333-4333-8333-333333333333","displayName":"Zone reader","passwordCredentials":[{"keyId":"44444444-4444-4444-8444-444444444444","secretText":"'"$SECRET"'","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"55555555-5555-4555-8555-555555555555","appId":"33333333-3333-4333-8333-333333333333"},{"id":"66666666-6666-4666-8666-666666666666","appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013","servicePrincipalNames":["https://management.azure.com/","https://management.azure.com"]}],"subscriptions":[{"subscriptionId":"aaaaaaaa-0000-4000-8000-000000000001","displayName":"Contoso Orders"},{"subscriptionId":"aaaaaaaa-0000-4000-8000-000000000002","displayName":"Contoso Billing"}]}}' -w '\n'
{"appRoleAssignments":0,"applications":1,"changes":{"applications[0].passwordCredentials[0].hint":"added","subscriptions[0].id":"added","subscriptions[0].state":"added","subscriptions[0].tenantId":"added","subscriptions[1].id":"added","subscriptions[1].state":"added","subscriptions[1].tenantId":"added"},"displayName":"Contoso","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":2,"subscriptions":2,"tenant":"11111111-1111-4111-8111-111111111111","users":0}
```

Read a subscription back with the CLI:

```console
$ azure-double tenant resource show --tenant 11111111-1111-4111-8111-111111111111 --collection subscriptions --id aaaaaaaa-0000-4000-8000-000000000001
id           aaaaaaaa-0000-4000-8000-000000000001
displayName  Contoso Orders
etag         "5"

resource:
  {
    "displayName": "Contoso Orders",
    "id": "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001",
    "state": "Enabled",
    "subscriptionId": "aaaaaaaa-0000-4000-8000-000000000001",
    "tenantId": "11111111-1111-4111-8111-111111111111"
  }

document:
  {
    "displayName": "Contoso Orders",
    "id": "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001",
    "state": "Enabled",
    "subscriptionId": "aaaaaaaa-0000-4000-8000-000000000001",
    "tenantId": "11111111-1111-4111-8111-111111111111"
  }
```

In the Portal, the [Directory page](../../portal.md) shows the same two subscriptions under **Subscriptions**. No Portal page shows locations.

## Read the locations of each subscription

Get a Resource Manager token as the application, then read the locations of each subscription. `grep` keeps the zone mappings of `eastus`, which differ between the two subscriptions:

```console
$ TOKEN=$(curl -s --cacert root.pem -X POST "$AUTHORITY/11111111-1111-4111-8111-111111111111/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=33333333-3333-4333-8333-333333333333 --data-urlencode "client_secret=$SECRET" -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')
$ curl -s --cacert root.pem -X GET "$ARM/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/locations?api-version=2022-12-01" -H "Authorization: Bearer $TOKEN" | grep -o '{"logicalZone":"[1-3]","physicalZone":"eastus-az[1-3]"}'
{"logicalZone":"1","physicalZone":"eastus-az2"}
{"logicalZone":"2","physicalZone":"eastus-az3"}
{"logicalZone":"3","physicalZone":"eastus-az1"}
$ curl -s --cacert root.pem -X GET "$ARM/subscriptions/aaaaaaaa-0000-4000-8000-000000000002/locations?api-version=2022-12-01" -H "Authorization: Bearer $TOKEN" | grep -o '{"logicalZone":"[1-3]","physicalZone":"eastus-az[1-3]"}'
{"logicalZone":"1","physicalZone":"eastus-az3"}
{"logicalZone":"2","physicalZone":"eastus-az1"}
{"logicalZone":"3","physicalZone":"eastus-az2"}
```

To test an application against two zone orders, use two subscription IDs that differ by one in the last digit, as here. [List locations](operations.md#list-locations) gives the rule. Look for `route:locations` in the [request log](../../management.md#request-log) to see both reads.

## Create and check a resource group

Create the group `demo` in the first subscription, then read it:

```bash
group="$ARM/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourcegroups/demo?api-version=2024-11-01"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -H 'Content-Type: application/json' -X PUT -d '{"location":"westus","tags":{"env":"test"}}' -w '\nHTTP %{http_code}\n' "$group"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -w '\nHTTP %{http_code}\n' "$group"
```

The create returns `201` and the group; the read returns `200` and the same group:

```console
{"id":"/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/demo","location":"westus","name":"demo","properties":{"provisioningState":"Succeeded"},"tags":{"env":"test"},"type":"Microsoft.Resources/resourceGroups"}
HTTP 201
```

A create of the same group in another location returns `409`, and the group keeps its location:

```bash
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -H 'Content-Type: application/json' -X PUT -d '{"location":"westindia"}' -w '\nHTTP %{http_code}\n' "$group"
```

```console
{"error":{"code":"InvalidResourceGroupLocation","message":"Invalid resource group location 'westindia'. The Resource group already exists in location 'westus'."}}
HTTP 409
```

Check whether the group exists, and whether a group that was never created does. `HEAD` answers carry no body, so the commands print only the status:

```bash
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -I -o /dev/null -w 'HTTP %{http_code}\n' "$group"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -I -o /dev/null -w 'HTTP %{http_code}\n' "${group/demo/missing}"
```

```console
HTTP 204
HTTP 404
```

List the groups with the tag `env` set to `test`:

```bash
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -w '\nHTTP %{http_code}\n' "$ARM/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourcegroups?api-version=2024-11-01&\$filter=tagname%20eq%20%27env%27%20and%20tagvalue%20eq%20%27test%27"
```

## Deploy a template

Write a template that declares one Key Vault vault. Its name comes from a parameter and the group's ID, and an output returns it:

```bash
cat > deployment.json <<'JSON'
{
  "properties": {
    "mode": "Incremental",
    "parameters": { "prefix": { "value": "orders" } },
    "template": {
      "$schema": "https://schema.management.azure.com/schemas/2019-04-01/deploymentTemplate.json#",
      "contentVersion": "1.0.0.0",
      "parameters": { "prefix": { "type": "string" } },
      "variables": { "vaultName": "[concat(parameters('prefix'), uniqueString(resourceGroup().id))]" },
      "resources": [
        {
          "type": "Microsoft.KeyVault/vaults",
          "apiVersion": "2026-05-15",
          "name": "[variables('vaultName')]",
          "location": "[resourceGroup().location]",
          "properties": {
            "tenantId": "[subscription().tenantId]",
            "sku": { "family": "A", "name": "standard" },
            "enableRbacAuthorization": true,
            "accessPolicies": []
          }
        }
      ],
      "outputs": { "vaultName": { "type": "string", "value": "[variables('vaultName')]" } }
    }
  }
}
JSON
```

Deploy it into the group `demo`, then read the deployment's state and its output:

```bash
deployment="$ARM/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourcegroups/demo/providers/Microsoft.Resources/deployments/vault?api-version=2025-04-01"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -H 'Content-Type: application/json' -X PUT -d @deployment.json -o /dev/null -w 'HTTP %{http_code}\n' "$deployment"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- "$deployment" | grep -o '"outputs":{[^}]*}}\|"provisioningState":"[A-Za-z]*"'
```

```console
HTTP 201
"outputs":{"vaultName":{"type":"String","value":"ordersv47vjgfnascgy"}}
"provisioningState":"Succeeded"
```

Read the vault, then delete it, so that the group holds no resource:

```bash
name=$(printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- "$deployment" | sed 's/.*"vaultName":{"type":"String","value":"\([^"]*\)".*/\1/')
vault="$ARM/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/demo/providers/Microsoft.KeyVault/vaults/$name?api-version=2026-05-15"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -o /dev/null -w 'HTTP %{http_code}\n' "$vault"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -X DELETE -o /dev/null -w 'HTTP %{http_code}\n' "$vault"
```

```console
HTTP 200
HTTP 200
```

[Template deployments](operations.md#template-deployments) lists the template features, and what answers `501`.

## Delete the resource group

Delete the group, keep the operation link from the `Location` header, and poll it. Then try to create the group again while the delete runs:

```bash
operation=$(printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -X DELETE -D - -o /dev/null "$group" | tr -d '\r' | sed -n 's/^[Ll]ocation: //p')
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -o /dev/null -w 'HTTP %{http_code}\n' "$operation"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -H 'Content-Type: application/json' -X PUT -d '{"location":"westus"}' -w '\nHTTP %{http_code}\n' "$group"
```

The poll answers `202` and the create `409`:

```console
HTTP 202
{"error":{"code":"ResourceGroupBeingDeleted","message":"The resource group 'demo' is in deprovisioning state and cannot perform this operation."}}
HTTP 409
```

The delete finishes 10 seconds after it starts on the [service clock](../../management.md#service-time). Move the clock past that delay, then poll and read the group again:

```bash
azure-double time set --instant "$(date -u -d '+11 seconds' +%Y-%m-%dT%H:%M:%SZ)"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -o /dev/null -w 'HTTP %{http_code}\n' "$operation"
printf 'Authorization: Bearer %s\n' "$TOKEN" | curl -sS --cacert root.pem -H @- -w '\nHTTP %{http_code}\n' "$group"
```

The poll answers `200`, and the group is gone:

```console
HTTP 200
{"error":{"code":"ResourceGroupNotFound","message":"Resource group 'demo' could not be found."}}
HTTP 404
```

A group that holds a resource, such as a Key Vault vault, isn't deleted. Delete its resources first, as [Delete resource groups](operations.md#delete-resource-groups) describes.

Stop Azure Double, which also discards the tenant and the groups:

```console
$ kill $!
```
