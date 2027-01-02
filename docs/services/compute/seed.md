# Seed test data

[Azure Compute](README.md) / Seed test data

Import a fictional tenant, create a resource group and a scale set through Azure Resource Manager, read the scale set back, then update and list it.

Run these commands in one Bash session inside the offline test network. The [acceptance adapter](../../../tests/acceptance/arm/product.py) listens on port 18445 and starts a fresh instance. For an already running instance on the default ports, skip the first `curl` through `&&` and replace the `root=$(...)` assignment with `root=$(azure-double certificate export)`.

```text
export ADAPTER=http://127.0.0.1:18445
export PORTAL=http://127.0.0.1:7400
export ARM=https://localhost:7401
export AUTHORITY=https://localhost:7402
export TENANT=11111111-1111-4111-8111-111111111111
export APP=33333333-3333-4333-8333-333333333333
export SUB=aaaaaaaa-0000-4000-8000-000000000001
```

Import a fictional tenant with an application and the Workshop subscription. The command generates a temporary secret and prints only the import status.

```console
$ curl -fsS -X POST "$ADAPTER/start" -d '{"args":["start","--output","json"]}' -o /dev/null && secret=$(openssl rand -hex 32) && printf '%s' "{\"document\":{\"organization\":{\"id\":\"$TENANT\",\"displayName\":\"Contoso\",\"verifiedDomains\":[{\"name\":\"contoso.example\"}]},\"applications\":[{\"id\":\"$APP\",\"appId\":\"$APP\",\"passwordCredentials\":[{\"keyId\":\"$(python3 -c 'import uuid; print(uuid.uuid4())')\",\"secretText\":\"$secret\",\"startDateTime\":\"2020-01-01T00:00:00Z\",\"endDateTime\":\"2099-01-01T00:00:00Z\"}]}],\"servicePrincipals\":[{\"id\":\"$(python3 -c 'import uuid; print(uuid.uuid4())')\",\"appId\":\"$APP\"},{\"id\":\"$(python3 -c 'import uuid; print(uuid.uuid4())')\",\"appId\":\"797f4846-ba00-4fd7-ba43-dac1f8f63013\",\"servicePrincipalNames\":[\"https://management.azure.com/\",\"https://management.azure.com\"]}],\"subscriptions\":[{\"subscriptionId\":\"$SUB\",\"displayName\":\"Workshop\"}]}}" | curl -fsS -X POST "$PORTAL/api/management/tenants" -H 'Content-Type: application/json' -d @- -o /dev/null -w 'Tenant: HTTP %{http_code}\n'
Tenant: HTTP 200
```

Request a Resource Manager token from the local authority. Only the token type appears on screen.

```console
$ root=$(curl -fsS "$ADAPTER/" | python3 -c 'import json,sys; print(json.load(sys.stdin)["root"])') && reply=$(printf '%s' "client_id=$APP&client_secret=$secret&grant_type=client_credentials&scope=https://management.azure.com/.default" | curl -fsS --cacert <(echo "$root") -X POST "$AUTHORITY/$TENANT/oauth2/v2.0/token" -d @-) && read -r kind token < <(printf '%s' "$reply" | python3 -c 'import json,sys; t=json.load(sys.stdin); print(t["token_type"],t["access_token"])') && echo "$kind"
Bearer
```

Create the `workers` group in `westus`.

```console
$ printf 'Authorization: Bearer %s\n' "$token" | curl -fsS --cacert <(echo "$root") -H @- -X PUT "$ARM/subscriptions/$SUB/resourcegroups/workers?api-version=2024-11-01" -H 'Content-Type: application/json' -d '{"location":"westus"}' -o /dev/null -w 'Group: HTTP %{http_code}\n'
Group: HTTP 201
```

Create `agents` with a capacity of two and a `phase` tag. The profile uses a fictional public key placeholder and subnet reference for this local test.

```console
$ printf 'Authorization: Bearer %s\n' "$token" | curl -fsS --cacert <(echo "$root") -H @- -X PUT "$ARM/subscriptions/$SUB/resourceGroups/workers/providers/Microsoft.Compute/virtualMachineScaleSets/agents?api-version=2026-03-01" -H 'Content-Type: application/json' -d '{"location":"westus","sku":{"name":"Standard_DS1_v2","capacity":2},"tags":{"phase":"blue"},"properties":{"orchestrationMode":"Uniform","upgradePolicy":{"mode":"Manual"},"virtualMachineProfile":{"storageProfile":{"imageReference":{"publisher":"Canonical","offer":"0001-com-ubuntu-server-jammy","sku":"22_04-lts-gen2","version":"latest"}},"osProfile":{"adminUsername":"dev","linuxConfiguration":{"disablePasswordAuthentication":true,"ssh":{"publicKeys":[{"path":"/home/dev/.ssh/authorized_keys","keyData":"fictional-public-key"}]}}},"networkProfile":{"networkInterfaceConfigurations":[{"name":"primary","properties":{"primary":true,"ipConfigurations":[{"name":"internal","properties":{"subnet":{"id":"/subscriptions/'"$SUB"'/resourceGroups/workers/providers/Microsoft.Network/virtualNetworks/example/subnets/agents"}}}]}}]}}}}' -o /dev/null -w 'Scale set: HTTP %{http_code}\n'
Scale set: HTTP 201
```

Read back the name, capacity, tag value and provisioning state. `Succeeded` describes the saved model.

```console
$ printf 'Authorization: Bearer %s\n' "$token" | curl -fsS --cacert <(echo "$root") -H @- -X GET "$ARM/subscriptions/$SUB/resourceGroups/workers/providers/Microsoft.Compute/virtualMachineScaleSets/agents?api-version=2026-03-01" | python3 -c 'import sys,json; s=json.load(sys.stdin); print(s["name"],s["sku"]["capacity"],s["tags"]["phase"],s["properties"]["provisioningState"])'
agents 2 blue Succeeded
```

Change the capacity and the tags with a `PATCH`. The SKU name and the rest of the configuration stay.

```console
$ printf 'Authorization: Bearer %s\n' "$token" | curl -fsS --cacert <(echo "$root") -H @- -X PATCH "$ARM/subscriptions/$SUB/resourceGroups/workers/providers/Microsoft.Compute/virtualMachineScaleSets/agents?api-version=2026-03-01" -H 'Content-Type: application/json' -d '{"sku":{"capacity":5},"tags":{"phase":"green"}}' | python3 -c 'import sys,json; s=json.load(sys.stdin); print(s["name"],s["sku"]["name"],s["sku"]["capacity"],s["tags"],s["properties"]["provisioningState"])'
agents Standard_DS1_v2 5 {'phase': 'green'} Succeeded
```

List the scale sets of the whole subscription. The output shows each name on the page and whether another page follows.

```console
$ printf 'Authorization: Bearer %s\n' "$token" | curl -fsS --cacert <(echo "$root") -H @- -X GET "$ARM/subscriptions/$SUB/providers/Microsoft.Compute/virtualMachineScaleSets?api-version=2026-03-01" | python3 -c 'import sys,json; p=json.load(sys.stdin); print([s["name"] for s in p["value"]], "nextLink" in p)'
['agents'] False
```

In the portal, open [Management](../../portal.md#management). Find `azure-double monitor activity-log list` and choose **Run** to inspect the writes to `workers` and `agents`. To inspect the read as well, run `azure-double request list` on the same page. Use the REST requests above to check the actual tags and capacity.

Pass the same tenant and application to a client, as the [Python sample](connect.md#python) does.
