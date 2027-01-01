# Seed test data

[Azure Service Bus](README.md) / Seed test data

This guide creates a fictional namespace and queue through Resource Manager, with the requests that `Azure.ResourceManager.ServiceBus` sends, and reads them back.

Service Bus adds no Portal page, so a test reads the namespace and its queues back through Resource Manager. Every name and ID below is fictional.

The demonstrations run in Bash with `curl` against `azure-double start --service-bus-origin 'amqps://*.service-bus.azure-double.localhost:5671'`, in the product image of the [acceptance suite](../../../tests/acceptance/service-bus/README.md). That image holds the installation root at `/acceptance/product-root.pem`.

Set the listener addresses first:

```text
export PORTAL=http://127.0.0.1:7400
export ARM=https://localhost:7401
export AUTHORITY=https://localhost:7402
```

Generate a client secret, create a fictional tenant with one application and one subscription through the management API, and keep a Resource Manager token for that application in `TOKEN`:

```console
$ SECRET=$(head -c 24 /dev/urandom | base64)
$ curl -s -X POST "$PORTAL/api/management/tenants" -H "Content-Type: application/json" -d '{"document":{"organization":{"id":"11111111-1111-4111-8111-111111111111","displayName":"Fictional Orders Tenant"},"subscriptions":[{"subscriptionId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","displayName":"Fictional Orders Subscription"}],"applications":[{"id":"33333333-3333-4333-8333-333333333333","appId":"22222222-2222-4222-8222-222222222222","passwordCredentials":[{"keyId":"44444444-4444-4444-8444-444444444444","secretText":"'"$SECRET"'","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"55555555-5555-4555-8555-555555555555","appId":"22222222-2222-4222-8222-222222222222"},{"id":"66666666-6666-4666-8666-666666666666","appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013","servicePrincipalNames":["797f4846-ba00-4fd7-ba43-dac1f8f63013","https://management.azure.com/","https://management.azure.com"]}]}}' -o /dev/null -w '%{http_code}\n'
200
$ TOKEN=$(curl -s --cacert /acceptance/product-root.pem -X POST "$AUTHORITY/11111111-1111-4111-8111-111111111111/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=22222222-2222-4222-8222-222222222222 --data-urlencode "client_secret=$SECRET" -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')
```

Create the resource group `orders`, the namespace `contoso-orders`, and the queue `new-orders` with a 30-second lock duration, a maximum delivery count of 3, dead-lettering on message expiration, and duplicate detection over 5 minutes. The namespace's `createdAt` and `updatedAt` are the time of the request, so they show as `[..]`:

```console
$ curl -s --cacert /acceptance/product-root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourcegroups/orders?api-version=2024-11-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus"}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders","location":"westus","name":"orders","properties":{"provisioningState":"Succeeded"},"type":"Microsoft.Resources/resourceGroups"}
$ curl -s --cacert /acceptance/product-root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders/providers/Microsoft.ServiceBus/namespaces/contoso-orders?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus","sku":{"name":"Standard"}}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders/providers/Microsoft.ServiceBus/namespaces/contoso-orders","location":"westus","name":"contoso-orders","properties":{"createdAt":"[..]","metricId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa:contoso-orders","provisioningState":"Succeeded","serviceBusEndpoint":"https://contoso-orders.service-bus.azure-double.localhost:443/","status":"Active","updatedAt":"[..]"},"sku":{"name":"Standard","tier":"Standard"},"type":"Microsoft.ServiceBus/Namespaces"}
$ curl -s --cacert /acceptance/product-root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders/providers/Microsoft.ServiceBus/namespaces/contoso-orders/queues/new-orders?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"properties":{"lockDuration":"PT30S","maxDeliveryCount":3,"deadLetteringOnMessageExpiration":true,"requiresDuplicateDetection":true,"duplicateDetectionHistoryTimeWindow":"PT5M"}}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders/providers/Microsoft.ServiceBus/namespaces/contoso-orders/queues/new-orders","name":"new-orders","properties":{"deadLetteringOnMessageExpiration":true,"duplicateDetectionHistoryTimeWindow":"PT5M","lockDuration":"PT30S","maxDeliveryCount":3,"requiresDuplicateDetection":true,"requiresSession":false,"status":"Active"},"type":"Microsoft.ServiceBus/Namespaces/Queues"}
```

Read the queue back with its settings, and list the namespace's queues:

```console
$ curl -s --cacert /acceptance/product-root.pem -X GET "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders/providers/Microsoft.ServiceBus/namespaces/contoso-orders/queues/new-orders?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders/providers/Microsoft.ServiceBus/namespaces/contoso-orders/queues/new-orders","name":"new-orders","properties":{"deadLetteringOnMessageExpiration":true,"duplicateDetectionHistoryTimeWindow":"PT5M","lockDuration":"PT30S","maxDeliveryCount":3,"requiresDuplicateDetection":true,"requiresSession":false,"status":"Active"},"type":"Microsoft.ServiceBus/Namespaces/Queues"}
$ curl -s --cacert /acceptance/product-root.pem -X GET "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders/providers/Microsoft.ServiceBus/namespaces/contoso-orders/queues?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -w '\n'
{"value":[{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/orders/providers/Microsoft.ServiceBus/namespaces/contoso-orders/queues/new-orders","name":"new-orders","properties":{"deadLetteringOnMessageExpiration":true,"duplicateDetectionHistoryTimeWindow":"PT5M","lockDuration":"PT30S","maxDeliveryCount":3,"requiresDuplicateDetection":true,"requiresSession":false,"status":"Active"},"type":"Microsoft.ServiceBus/Namespaces/Queues"}]}
```

The namespace's keys and connection strings come from `Namespaces_ListKeys`. A test passes the connection string to `ServiceBusClient` and keeps it out of logs and pages.
