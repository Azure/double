# Seed test data

[Azure Virtual Network](README.md) / Seed test data

Import a fictional tenant, create a resource group and a virtual network through Azure Resource Manager, and read the network back.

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

Create the `workshop` group in `westus`.

```console
$ printf 'Authorization: Bearer %s\n' "$token" | curl -fsS --cacert <(echo "$root") -H @- -X PUT "$ARM/subscriptions/$SUB/resourcegroups/workshop?api-version=2024-11-01" -H 'Content-Type: application/json' -d '{"location":"westus"}' -o /dev/null -w 'Group: HTTP %{http_code}\n'
Group: HTTP 201
```

Create the `office` network with a `phase` tag and two subnets, `web` and `data`.

```console
$ printf 'Authorization: Bearer %s\n' "$token" | curl -fsS --cacert <(echo "$root") -H @- -X PUT "$ARM/subscriptions/$SUB/resourceGroups/workshop/providers/Microsoft.Network/virtualNetworks/office?api-version=2026-05-01" -H 'Content-Type: application/json' -d '{"location":"westus","tags":{"phase":"blue"},"properties":{"addressSpace":{"addressPrefixes":["10.0.0.0/16"]},"subnets":[{"name":"web","properties":{"addressPrefix":"10.0.0.0/24"}},{"name":"data","properties":{"addressPrefix":"10.0.1.0/24"}}]}}' -o /dev/null -w 'Network: HTTP %{http_code}\n'
Network: HTTP 201
```

Read back the name, tag value, provisioning state, and subnets. `Succeeded` describes the saved configuration, which carries no traffic.

```console
$ printf 'Authorization: Bearer %s\n' "$token" | curl -fsS --cacert <(echo "$root") -H @- -X GET "$ARM/subscriptions/$SUB/resourceGroups/workshop/providers/Microsoft.Network/virtualNetworks/office?api-version=2026-05-01" | python3 -c 'import sys,json; n=json.load(sys.stdin); p=n["properties"]; print(n["name"],n["tags"]["phase"],p["provisioningState"]); [print(s["name"],s["properties"]["addressPrefix"]) for s in p["subnets"]]'
office blue Succeeded
web 10.0.0.0/24
data 10.0.1.0/24
```

In the portal, open [Management](../../portal.md#management). Find `azure-double monitor activity-log list` and choose **Run** to inspect the writes to `workshop` and `office`. To inspect the read as well, run `azure-double request list` on the same page. Use the REST read above to check the actual tag and subnets.

Pass the same tenant and application to a client, as the [.NET sample](connect.md#net) does.
