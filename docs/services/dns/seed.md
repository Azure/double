# Seed test data

[Azure DNS](README.md) / Seed test data

Import a fictional tenant, create a resource group, a zone, and a record set, and read them back with a Microsoft Entra token.

These commands run in Bash with `curl` against an instance started with `azure-double start`. Every name and ID is fictional. Set these variables first: `CACERT` is a file that holds the installation root's certificate, which `azure-double certificate export` prints.

```text
azure-double certificate export > root.pem
export PORTAL=http://127.0.0.1:7400
export ARM=https://localhost:7401
export AUTHORITY=https://localhost:7402
export CACERT=root.pem
```

Generate a client secret, then import the tenant Fabrikam with an application, the Resource Manager service principal and a subscription:

```console
$ SECRET=$(head -c 24 /dev/urandom | base64 | tr '+/' '-_')
$ curl -s -X POST "$PORTAL/api/management/tenants" -H "Content-Type: application/json" -d '{"document":{"organization":{"id":"12121212-1212-4121-8121-121212121212","displayName":"Fabrikam","verifiedDomains":[{"name":"fabrikam.example"}]},"applications":[{"id":"34343434-3434-4343-8343-343434343434","appId":"34343434-3434-4343-8343-343434343434","displayName":"Zone editor","passwordCredentials":[{"keyId":"45454545-4545-4454-8454-454545454545","secretText":"'"$SECRET"'","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"56565656-5656-4565-8565-565656565656","appId":"34343434-3434-4343-8343-343434343434"},{"id":"67676767-6767-4676-8676-676767676767","appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013","servicePrincipalNames":["https://management.azure.com/","https://management.azure.com"]}],"subscriptions":[{"subscriptionId":"bbbbbbbb-0000-4000-8000-000000000001","displayName":"Fabrikam Web"}]}}' -w '\n'
{"appRoleAssignments":0,"applications":1,"changes":{"applications[0].passwordCredentials[0].hint":"added","subscriptions[0].id":"added","subscriptions[0].state":"added","subscriptions[0].tenantId":"added"},"displayName":"Fabrikam","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":2,"subscriptions":1,"tenant":"12121212-1212-4121-8121-121212121212","users":0}
```

Get a Resource Manager token and create the resource group `web`:

```console
$ TOKEN=$(curl -s --cacert "$CACERT" -X POST "$AUTHORITY/12121212-1212-4121-8121-121212121212/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=34343434-3434-4343-8343-343434343434 --data-urlencode "client_secret=$SECRET" -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')
$ curl -s --cacert "$CACERT" -X PUT "$ARM/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourcegroups/web?api-version=2024-11-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus"}' -w '\n'
{"id":"/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web","location":"westus","name":"web","properties":{"provisioningState":"Succeeded"},"type":"Microsoft.Resources/resourceGroups"}
```

Create the zone `fabrikam.example` and the A record set `www` in it. Each answer ends with its status, `201`, and each `etag` differs on every run:

```console
$ curl -s --cacert "$CACERT" -X PUT "$ARM/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web/providers/Microsoft.Network/dnsZones/fabrikam.example?api-version=2018-05-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"global","tags":{"team":"web"}}' -w '\n%{http_code}\n'
{"etag":"[..]","id":"/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web/providers/Microsoft.Network/dnszones/fabrikam.example","location":"global","name":"fabrikam.example","properties":{"maxNumberOfRecordSets":10000,"nameServers":["ns1-01.dns.azure-double.localhost.","ns2-01.dns.azure-double.localhost.","ns3-01.dns.azure-double.localhost.","ns4-01.dns.azure-double.localhost."],"numberOfRecordSets":2,"zoneType":"Public"},"tags":{"team":"web"},"type":"Microsoft.Network/dnszones"}
201
$ curl -s --cacert "$CACERT" -X PUT "$ARM/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web/providers/Microsoft.Network/dnsZones/fabrikam.example/A/www?api-version=2018-05-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"properties":{"TTL":3600,"ARecords":[{"ipv4Address":"192.0.2.10"},{"ipv4Address":"192.0.2.11"}]}}' -w '\n%{http_code}\n'
{"etag":"[..]","id":"/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web/providers/Microsoft.Network/dnszones/fabrikam.example/A/www","name":"www","properties":{"ARecords":[{"ipv4Address":"192.0.2.10"},{"ipv4Address":"192.0.2.11"}],"TTL":3600,"fqdn":"www.fabrikam.example.","provisioningState":"Succeeded"},"type":"Microsoft.Network/dnszones/A"}
201
```

Read the record set back, and the apex SOA record set the zone was created with:

```console
$ curl -s --cacert "$CACERT" -X GET "$ARM/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web/providers/Microsoft.Network/dnsZones/fabrikam.example/A/www?api-version=2018-05-01" -H "Authorization: Bearer $TOKEN" -w '\n'
{"etag":"[..]","id":"/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web/providers/Microsoft.Network/dnszones/fabrikam.example/A/www","name":"www","properties":{"ARecords":[{"ipv4Address":"192.0.2.10"},{"ipv4Address":"192.0.2.11"}],"TTL":3600,"fqdn":"www.fabrikam.example.","provisioningState":"Succeeded"},"type":"Microsoft.Network/dnszones/A"}
$ curl -s --cacert "$CACERT" -X GET "$ARM/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web/providers/Microsoft.Network/dnsZones/fabrikam.example/SOA/@?api-version=2018-05-01" -H "Authorization: Bearer $TOKEN" -w '\n'
{"etag":"[..]","id":"/subscriptions/bbbbbbbb-0000-4000-8000-000000000001/resourceGroups/web/providers/Microsoft.Network/dnszones/fabrikam.example/SOA/@","name":"@","properties":{"SOARecord":{"email":"azuredns-hostmaster.microsoft.com","expireTime":2419200,"host":"ns1-01.dns.azure-double.localhost.","minimumTTL":300,"refreshTime":3600,"retryTime":300,"serialNumber":1},"TTL":3600,"fqdn":"fabrikam.example.","provisioningState":"Succeeded"},"type":"Microsoft.Network/dnszones/SOA"}
```

The portal has no Azure DNS page. The [request log](../../management.md#request-log) records each request above, and the zones live until the instance stops.

Send more requests the same way, with the token and root certificate from above. [Connect a client](connect.md) describes the other ways to connect.
