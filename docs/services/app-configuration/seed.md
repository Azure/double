# Seed test data

[Azure App Configuration](README.md) / Seed test data

Import a fictional tenant, create a store that accepts its tokens, and write and read a key-value with a Microsoft Entra token.

## Create a store for Microsoft Entra sign-in

A store accepts Microsoft Entra tokens only when it's created with a tenant. `--tenant <tenant-id>`, or `tenant` in the request, names a tenant the instance has imported. `--grants <object-id>=<role>`, or an object in `grants`, gives a data role to a user, a group, or a service principal of that tenant:

```sh
azure-double app-configuration store create --name contoso-settings --tenant 8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d --grants "4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e=App Configuration Data Owner"
```

The role is `App Configuration Data Owner` or `App Configuration Data Reader`, or the role's ID, as [Data roles](operations.md#data-roles) lists. Repeat `--grants` for each caller. A store gives one object ID one role, and its tenant and grants don't change after it's created.

## Seed and read a key-value

These commands run against an instance started with the App Configuration listener at `https://localhost:7406` and the Microsoft Entra authority at `https://localhost:7402`. Every name and ID is fictional. Set these variables first: `ENDPOINT` is the endpoint of the store the second command creates, and `ROOT` is a file that holds the installation root's certificate, which `azure-double certificate export` prints.

```text
azure-double certificate export > root.pem
export ENDPOINT=https://localhost:7406/contoso-settings
export AUTHORITY=https://localhost:7402
export PORTAL=http://127.0.0.1:7400
export ROOT=root.pem
```

Import a fictional tenant with a client application, its secret, and a service principal for the App Configuration resource `https://appconfig.azure.com`:

```console
$ curl -s -X POST "$PORTAL/api/management/tenants" -H 'Content-Type: application/json' -d '{"document":{"organization":{"id":"8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d","displayName":"Contoso Test Tenant"},"applications":[{"id":"1b2c3d4e-5f60-4718-8a9b-0c1d2e3f4a5b","appId":"2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c","passwordCredentials":[{"keyId":"3d4e5f60-7182-4930-8c1d-2e3f4a5b6c7d","secretText":"fictional-test-secret","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e","appId":"2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c"},{"id":"5f607182-93a4-4b52-8e3f-4a5b6c7d8e9f","appId":"60718293-a4b5-4c63-9f4a-5b6c7d8e9fa0","servicePrincipalNames":["https://appconfig.azure.com"]}]}}' -w '\n'
{"appRoleAssignments":0,"applications":1,"changes":{"applications[0].passwordCredentials[0].hint":"added"},"displayName":"Contoso Test Tenant","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"roleAssignments":0,"servicePrincipals":2,"subscriptions":0,"tenant":"8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d","users":0}
```

Create a store that accepts that tenant's tokens and grants its client application's service principal the App Configuration Data Owner role. The response holds the store's connection string, so this command prints only the status:

```console
$ curl -s -X POST "$PORTAL/api/management/app-configuration/stores" -H 'Content-Type: application/json' -d '{"name":"contoso-settings","tenant":"8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d","grants":{"4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e":"App Configuration Data Owner"}}' -o /dev/null -w '%{http_code}\n'
200
```

Write a key-value with `PUT /kv/{key}`. The command signs in as the imported application with the client credentials grant, and sends the token as `Authorization: Bearer`. The `etag` and `last_modified` values change on every run, so they show as `[..]`:

```console
$ curl -s --cacert "$ROOT" -X PUT "$ENDPOINT/kv/checkout:theme?label=staging&api-version=2026-04-01" -H 'Content-Type: application/vnd.microsoft.appconfig.kv+json' -d '{"value":"dark","content_type":"text/plain","tags":{"team":"web"}}' -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c -d client_secret=fictional-test-secret -d scope=https://appconfig.azure.com/.default | sed -E 's/.*"access_token":"([^"]+)".*/\1/')"
{"content_type":"text/plain","description":null,"etag":"[..]","key":"checkout:theme","label":"staging","last_modified":"[..]","locked":false,"tags":{"team":"web"},"value":"dark"}
```

Read it back with `GET /kv/{key}`, naming the same label:

```console
$ curl -s --cacert "$ROOT" -X GET "$ENDPOINT/kv/checkout:theme?label=staging&api-version=2026-04-01" -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c -d client_secret=fictional-test-secret -d scope=https://appconfig.azure.com/.default | sed -E 's/.*"access_token":"([^"]+)".*/\1/')"
{"content_type":"text/plain","description":null,"etag":"[..]","key":"checkout:theme","label":"staging","last_modified":"[..]","locked":false,"tags":{"team":"web"},"value":"dark"}
```

Pass the store's endpoint and a credential for the same application to a client, as the [.NET sample](connect.md#net) does.
