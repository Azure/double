# Seed test data

[Azure Event Grid](README.md) / Seed test data

Import a fictional tenant, create a custom topic through Resource Manager, publish an event with a Microsoft Entra token, and read it back.

These commands run against an instance started with the Event Grid listener at `https://localhost:7411`, Resource Manager at `https://localhost:7401`, and the Microsoft Entra authority at `https://localhost:7402`. Start with an instance that doesn't have this tenant. Every name and ID is fictional.

Set these variables first. `ROOT` is a file that holds the installation root's certificate, which `azure-double certificate export` prints. `GROUP` is the ID of the resource group that the commands create.

```text
azure-double certificate export > root.pem
export ENDPOINT=https://localhost:7411
export RESOURCE_MANAGER=https://localhost:7401
export AUTHORITY=https://localhost:7402
export PORTAL=http://127.0.0.1:7400
export ROOT=root.pem
export GROUP=/subscriptions/1c3e5a7b-9d0f-4b2c-8e4d-6f7a8b9c0d1e/resourceGroups/contoso-events
```

Import a fictional tenant with a subscription, a client application, its secret, and service principals for Resource Manager and for Event Grid, whose resource is `https://eventgrid.azure.net`:

```console
$ curl -s -X POST "$PORTAL/api/management/tenants" -H 'Content-Type: application/json' -d '{"document":{"organization":{"id":"9a1c3e5f-7b2d-4c4e-8f6a-0b1d2c3e4f5a","displayName":"Contoso Test Tenant"},"subscriptions":[{"subscriptionId":"1c3e5a7b-9d0f-4b2c-8e4d-6f7a8b9c0d1e","displayName":"Contoso Test Subscription"}],"applications":[{"id":"2b4d6f8a-0c1e-4d3f-9a5b-7c8d9e0f1a2b","appId":"3c5e7a9b-1d2f-4e4a-8b6c-8d9e0f1a2b3c","passwordCredentials":[{"keyId":"4d6f8b0c-2e3a-4f5b-9c7d-9e0f1a2b3c4d","secretText":"fictional-test-secret","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"5e7a9c1d-3f4b-4a6c-8d8e-0f1a2b3c4d5e","appId":"3c5e7a9b-1d2f-4e4a-8b6c-8d9e0f1a2b3c"},{"id":"6f8b0d2e-4a5c-4b7d-9e9f-1a2b3c4d5e6f","appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013","servicePrincipalNames":["https://management.azure.com/","https://management.azure.com"]},{"id":"7a9c1e3f-5b6d-4c8e-8fa0-2b3c4d5e6f7a","appId":"8b0d2f4a-6c7e-4d9f-9ab1-3c4d5e6f7a8b","servicePrincipalNames":["https://eventgrid.azure.net/","https://eventgrid.azure.net"]}]}}' -w '\n'
{"appRoleAssignments":0,"applications":1,"changes":{"applications[0].passwordCredentials[0].hint":"added","subscriptions[0].id":"added","subscriptions[0].state":"added","subscriptions[0].tenantId":"added"},"displayName":"Contoso Test Tenant","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":3,"subscriptions":1,"tenant":"9a1c3e5f-7b2d-4c4e-8f6a-0b1d2c3e4f5a","users":0}
```

Create the resource group. This command and the ones after it sign in as the imported application with the client credentials grant, and send the token as `Authorization: Bearer`:

```console
$ curl -s --cacert "$ROOT" -X PUT "$RESOURCE_MANAGER$GROUP?api-version=2024-11-01" -H 'Content-Type: application/json' -d '{"location":"westus"}' -o /dev/null -w '%{http_code}\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/9a1c3e5f-7b2d-4c4e-8f6a-0b1d2c3e4f5a/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=3c5e7a9b-1d2f-4e4a-8b6c-8d9e0f1a2b3c -d client_secret=fictional-test-secret -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')"
201
```

Create a custom topic that takes CloudEvents. The answer's `endpoint` is the address to publish to:

```console
$ curl -s --cacert "$ROOT" -X PUT "$RESOURCE_MANAGER$GROUP/providers/Microsoft.EventGrid/topics/contoso-orders?api-version=2025-02-15" -H 'Content-Type: application/json' -d '{"location":"westus","properties":{"inputSchema":"CloudEventSchemaV1_0"}}' -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/9a1c3e5f-7b2d-4c4e-8f6a-0b1d2c3e4f5a/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=3c5e7a9b-1d2f-4e4a-8b6c-8d9e0f1a2b3c -d client_secret=fictional-test-secret -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')"
{"id":"/subscriptions/1c3e5a7b-9d0f-4b2c-8e4d-6f7a8b9c0d1e/resourceGroups/contoso-events/providers/Microsoft.EventGrid/topics/contoso-orders","location":"westus","name":"contoso-orders","properties":{"endpoint":"https://localhost:7411/api/events?topic=/subscriptions/1c3e5a7b-9d0f-4b2c-8e4d-6f7a8b9c0d1e/resourceGroups/contoso-events/providers/Microsoft.EventGrid/topics/contoso-orders","inputSchema":"CloudEventSchemaV1_0","provisioningState":"Succeeded","publicNetworkAccess":"Enabled"},"type":"Microsoft.EventGrid/topics"}
```

Publish one event. The answer has no body, so this command prints the status:

```console
$ curl -s --cacert "$ROOT" -X POST "$ENDPOINT/api/events?topic=$GROUP/providers/Microsoft.EventGrid/topics/contoso-orders&api-version=2018-01-01" -H 'Content-Type: application/cloudevents+json' -d '{"specversion":"1.0","id":"order-1001","source":"/contoso/orders","type":"Contoso.Orders.Created","data":{"order":1001}}' -w '%{http_code}\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/9a1c3e5f-7b2d-4c4e-8f6a-0b1d2c3e4f5a/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=3c5e7a9b-1d2f-4e4a-8b6c-8d9e0f1a2b3c -d client_secret=fictional-test-secret -d scope=https://eventgrid.azure.net/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')"
200
```

List the events that the topic accepted. The accepted time comes from the [service time](../../management.md#service-time), so it differs on each run:

```console
$ azure-double event-grid event list --subscription 1c3e5a7b-9d0f-4b2c-8e4d-6f7a8b9c0d1e --group contoso-events --topic contoso-orders --output json
[{"acceptedAt":"[..]","event":{"data":{"order":1001},"id":"order-1001","source":"/contoso/orders","specversion":"1.0","type":"Contoso.Orders.Created"},"id":"order-1001","type":"Contoso.Orders.Created"}]
```

Pass the topic's `endpoint` and a credential for the same application to a client, as the [.NET sample](connect.md#net) does. To publish with a key instead, read the topic's keys with `POST …/topics/contoso-orders/listKeys`. For events that a test receives from a queue, create a [namespace](operations.md#resource-manager).
