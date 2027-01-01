# Seed test data

[Azure AI Search](README.md) / Seed test data

Import a fictional tenant, create the search service, and create, fill, and search an index with a Microsoft Entra token.

These commands run against an instance started with the AI Search listener at `https://localhost:7409` and the Microsoft Entra authority at `https://localhost:7402`. Start with an instance that has no search service. Every name and ID is fictional. Set these variables first: `ROOT` is a file that holds the installation root's certificate, which `azure-double certificate export` prints.

```text
azure-double certificate export > root.pem
export ENDPOINT=https://localhost:7409
export AUTHORITY=https://localhost:7402
export PORTAL=http://127.0.0.1:7400
export ROOT=root.pem
```

Import a fictional tenant with a client application, its secret, and a service principal for the Azure AI Search resource `https://search.azure.com`:

```console
$ curl -s -X POST "$PORTAL/api/management/tenants" -H 'Content-Type: application/json' -d '{"document":{"organization":{"id":"7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d","displayName":"Contoso Test Tenant"},"applications":[{"id":"4f6b8c0d-2e3a-4d5f-9b7c-9d0e1f2a3b4c","appId":"2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a","passwordCredentials":[{"keyId":"5a7c9d1e-3f4b-4e6a-8c8d-0e1f2a3b4c5d","secretText":"fictional-test-secret","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"3e5a7b9c-1d2f-4c4e-8a6b-8c9d0e1f2a3b","appId":"2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a"},{"id":"6b8d0e2f-4a5c-4f7b-9d9e-1f2a3b4c5d6e","appId":"7c9e1f3a-5b6d-4a8c-8e0f-2a3b4c5d6e7f","servicePrincipalNames":["https://search.azure.com"]}]}}' -w '\n'
{"appRoleAssignments":0,"applications":1,"changes":{"applications[0].passwordCredentials[0].hint":"added"},"displayName":"Contoso Test Tenant","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":2,"subscriptions":0,"tenant":"7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d","users":0}
```

Create the search service so that it accepts that tenant's tokens, and grant the client application's service principal two roles. The response holds the service's keys, so this command prints only the status:

```console
$ curl -s -X POST "$PORTAL/api/management/ai-search/service" -H 'Content-Type: application/json' -d '{"tenant":"7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d","grants":{"3e5a7b9c-1d2f-4c4e-8a6b-8c9d0e1f2a3b":"Search Service Contributor, Search Index Data Contributor"}}' -o /dev/null -w '%{http_code}\n'
200
```

Create an index with `POST /indexes`. The command signs in as the imported application with the client credentials grant, and sends the token as `Authorization: Bearer`. It prints only the status, because the answer repeats the definition with the default of each field:

```console
$ curl -s --cacert "$ROOT" -X POST "$ENDPOINT/indexes?api-version=2026-10-01" -H 'Content-Type: application/json' -d '{"name":"hotels","fields":[{"name":"HotelId","type":"Edm.String","key":true},{"name":"Name","type":"Edm.String"},{"name":"Rating","type":"Edm.Double"}]}' -o /dev/null -w '%{http_code}\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a -d client_secret=fictional-test-secret -d scope=https://search.azure.com/.default | sed -E 's/.*"access_token":"([^"]+)".*/\1/')"
201
```

Upload three documents in one batch. The answer has a result for each:

```console
$ curl -s --cacert "$ROOT" -X POST "$ENDPOINT/indexes('hotels')/docs/search.index?api-version=2026-10-01" -H 'Content-Type: application/json' -d '{"value":[{"@search.action":"upload","HotelId":"1","Name":"Harbor View Hotel","Rating":4.5},{"@search.action":"upload","HotelId":"2","Name":"Mountain Lodge","Rating":3.9},{"@search.action":"upload","HotelId":"3","Name":"Harbor Inn","Rating":3.2}]}' -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a -d client_secret=fictional-test-secret -d scope=https://search.azure.com/.default | sed -E 's/.*"access_token":"([^"]+)".*/\1/')"
{"value":[{"errorMessage":null,"key":"1","status":true,"statusCode":201},{"errorMessage":null,"key":"2","status":true,"statusCode":201},{"errorMessage":null,"key":"3","status":true,"statusCode":201}]}
```

Search for a word, and keep the hotels with a rating of 3 or more, the highest first:

```console
$ curl -s --cacert "$ROOT" -X POST "$ENDPOINT/indexes('hotels')/docs/search.post.search?api-version=2026-10-01" -H 'Content-Type: application/json' -d '{"search":"harbor","filter":"Rating ge 3","orderby":"Rating desc","select":"HotelId,Name","count":true}' -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a -d client_secret=fictional-test-secret -d scope=https://search.azure.com/.default | sed -E 's/.*"access_token":"([^"]+)".*/\1/')"
{"@odata.count":2,"value":[{"@search.score":1.0,"HotelId":"1","Name":"Harbor View Hotel"},{"@search.score":1.0,"HotelId":"3","Name":"Harbor Inn"}]}
```

Pass the service's endpoint and a credential for the same application to a client, as the [.NET sample](connect.md#net) does. To sign in with a key instead, take `primaryKey` from `azure-double ai-search service show` and send it in the `api-key` header.
