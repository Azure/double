# Seed test data

[Azure Event Hubs](README.md) / Seed test data

Create a fictional tenant, namespace, event hub, and consumer group, read them back through Azure Resource Manager, and get the namespace connection string.

A test seeds Event Hubs data through Resource Manager, with the requests `Azure.ResourceManager.EventHubs` sends. This service adds no Portal page, so a test reads the event hub and its consumer groups back through Resource Manager.

The demonstrations below run in Bash with `curl` against `azure-double start --event-hubs-origin 'amqps://*.event-hubs.azure-double.localhost:5671'`, in the product image of the [acceptance suite](../../../tests/acceptance/event-hubs/README.md), which holds the installation root at `/acceptance/product-root.pem`. Every name and ID is fictional. Set the listener addresses first:

```text
export PORTAL=http://127.0.0.1:7400
export ARM=https://localhost:7401
export AUTHORITY=https://localhost:7402
```

Generate a client secret, create a fictional tenant with one application and one subscription through the management API, and keep a Resource Manager token for that application in `TOKEN`:

```console
$ SECRET=$(head -c 24 /dev/urandom | base64)
$ curl -s -X POST "$PORTAL/api/management/tenants" -H "Content-Type: application/json" -d '{"document":{"organization":{"id":"11111111-1111-4111-8111-111111111111","displayName":"Fictional Telemetry Tenant"},"subscriptions":[{"subscriptionId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","displayName":"Fictional Telemetry Subscription"}],"applications":[{"id":"33333333-3333-4333-8333-333333333333","appId":"22222222-2222-4222-8222-222222222222","passwordCredentials":[{"keyId":"44444444-4444-4444-8444-444444444444","secretText":"'"$SECRET"'","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"55555555-5555-4555-8555-555555555555","appId":"22222222-2222-4222-8222-222222222222"},{"id":"66666666-6666-4666-8666-666666666666","appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013","servicePrincipalNames":["797f4846-ba00-4fd7-ba43-dac1f8f63013","https://management.azure.com/","https://management.azure.com"]}]}}' -o /dev/null -w '%{http_code}\n'
200
$ TOKEN=$(curl -s --cacert /acceptance/product-root.pem -X POST "$AUTHORITY/11111111-1111-4111-8111-111111111111/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=22222222-2222-4222-8222-222222222222 --data-urlencode "client_secret=$SECRET" -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')
```

Create the resource group `telemetry`, the namespace `contoso-telemetry`, the event hub `device-readings` with 2 partitions, and its consumer group `dashboard`. Each `createdAt` and `updatedAt` is the time of the request, so it shows as `[..]`:

```console
$ curl -s --cacert /acceptance/product-root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourcegroups/telemetry?api-version=2024-11-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus"}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry","location":"westus","name":"telemetry","properties":{"provisioningState":"Succeeded"},"type":"Microsoft.Resources/resourceGroups"}
$ curl -s --cacert /acceptance/product-root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus","sku":{"name":"Standard"}}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry","location":"westus","name":"contoso-telemetry","properties":{"createdAt":"[..]","metricId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa:contoso-telemetry","provisioningState":"Succeeded","serviceBusEndpoint":"https://contoso-telemetry.event-hubs.azure-double.localhost:443/","status":"Active","updatedAt":"[..]"},"sku":{"name":"Standard","tier":"Standard"},"type":"Microsoft.EventHub/Namespaces"}
$ curl -s --cacert /acceptance/product-root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"properties":{"partitionCount":2}}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings","name":"device-readings","properties":{"createdAt":"[..]","messageRetentionInDays":7,"partitionCount":2,"partitionIds":["0","1"],"retentionDescription":{"cleanupPolicy":"Delete","retentionTimeInHours":168},"status":"Active","updatedAt":"[..]"},"type":"Microsoft.EventHub/Namespaces/EventHubs"}
$ curl -s --cacert /acceptance/product-root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings/consumergroups/dashboard?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings/consumergroups/dashboard","name":"dashboard","properties":{"createdAt":"[..]","updatedAt":"[..]"},"type":"Microsoft.EventHub/Namespaces/EventHubs/ConsumerGroups"}
```

Read the event hub back, and list its consumer groups. The list holds `$Default`, which every event hub has, and `dashboard`:

```console
$ curl -s --cacert /acceptance/product-root.pem -X GET "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings","name":"device-readings","properties":{"createdAt":"[..]","messageRetentionInDays":7,"partitionCount":2,"partitionIds":["0","1"],"retentionDescription":{"cleanupPolicy":"Delete","retentionTimeInHours":168},"status":"Active","updatedAt":"[..]"},"type":"Microsoft.EventHub/Namespaces/EventHubs"}
$ curl -s --cacert /acceptance/product-root.pem -X GET "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings/consumergroups?api-version=2026-01-01" -H "Authorization: Bearer $TOKEN" -w '\n'
{"value":[{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings/consumergroups/$Default","name":"$Default","properties":{"createdAt":"[..]","updatedAt":"[..]"},"type":"Microsoft.EventHub/Namespaces/EventHubs/ConsumerGroups"},{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/telemetry/providers/Microsoft.EventHub/namespaces/contoso-telemetry/eventhubs/device-readings/consumergroups/dashboard","name":"dashboard","properties":{"createdAt":"[..]","updatedAt":"[..]"},"type":"Microsoft.EventHub/Namespaces/EventHubs/ConsumerGroups"}]}
```

The namespace's keys and connection strings come from `Namespaces_ListKeys`. A test passes the connection string to `EventHubProducerClient` and `EventHubConsumerClient` and keeps it out of logs and pages.
