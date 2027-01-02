# Seed test data

[Azure Communication Services](README.md) / Seed test data

Import a fictional tenant, create a Communication Services resource, send a message with a Microsoft Entra token, and read it in the recipient's inbox.

These commands run against an instance started with the email listener at `https://localhost:7410` and the Microsoft Entra authority at `https://localhost:7402`. Start with an instance that has no resource named `contoso-email` and an empty inbox for `alex.lee@contoso.example`. Every name and ID is fictional.

Set these variables first. `ROOT` is a file that holds the installation root's certificate, which `azure-double certificate export` prints.

```text
azure-double certificate export > root.pem
export ENDPOINT=https://localhost:7410/contoso-email
export AUTHORITY=https://localhost:7402
export PORTAL=http://127.0.0.1:7400
export ROOT=root.pem
```

Import a fictional tenant with a client application, its secret, and a service principal for the Azure Communication Services resource `https://communication.azure.com`:

```console
$ curl -s -X POST "$PORTAL/api/management/tenants" -H 'Content-Type: application/json' -d '{"document":{"organization":{"id":"7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d","displayName":"Contoso Test Tenant"},"applications":[{"id":"4f6b8c0d-2e3a-4d5f-9b7c-9d0e1f2a3b4c","appId":"2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a","passwordCredentials":[{"keyId":"5a7c9d1e-3f4b-4e6a-8c8d-0e1f2a3b4c5d","secretText":"fictional-test-secret","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"3e5a7b9c-1d2f-4c4e-8a6b-8c9d0e1f2a3b","appId":"2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a"},{"id":"6b8d0e2f-4a5c-4f7b-8d9e-1f2a3b4c5d6e","appId":"8d0f2a4b-6c7e-4b9d-8f1a-3b4c5d6e7f80","servicePrincipalNames":["https://communication.azure.com/","https://communication.azure.com"]}]}}' -w '\n'
{"appRoleAssignments":0,"applications":1,"changes":{"applications[0].passwordCredentials[0].hint":"added"},"displayName":"Contoso Test Tenant","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":2,"subscriptions":0,"tenant":"7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d","users":0}
```

Create the resource with its sender address. The response holds the resource's keys, so this command prints only the status:

```console
$ curl -s -X POST "$PORTAL/api/management/communication-services/resources/contoso-email" -H 'Content-Type: application/json' -d '{"senders":"donotreply@contoso.example"}' -o /dev/null -w '%{http_code}\n'
200
```

Let the client application's service principal send from the resource:

```console
$ curl -s -X POST "$PORTAL/api/management/communication-services/resources/contoso-email/grants/3e5a7b9c-1d2f-4c4e-8a6b-8c9d0e1f2a3b" -H 'Content-Type: application/json' -d '{}' -w '%{http_code}\n'
204
```

Send a message with `POST /emails:send`. The command signs in as the imported application with the client credentials grant, and sends the token as `Authorization: Bearer`:

```console
$ curl -s --cacert "$ROOT" -X POST "$ENDPOINT/emails:send?api-version=2025-09-01" -H 'Content-Type: application/json' -H 'Operation-Id: 0f6a2d4e-8b1c-4e3f-9a5d-7c2b1e0f4a6d' -d '{"senderAddress":"donotreply@contoso.example","recipients":{"to":[{"address":"alex.lee@contoso.example"}]},"content":{"subject":"Order 1001 shipped","plainText":"Your order shipped.","html":"<p>Your order shipped.</p>"}}' -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a -d client_secret=fictional-test-secret -d scope=https://communication.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')"
{"id":"0f6a2d4e-8b1c-4e3f-9a5d-7c2b1e0f4a6d","status":"Running"}
```

Read the operation's status by its ID:

```console
$ curl -s --cacert "$ROOT" "$ENDPOINT/emails/operations/0f6a2d4e-8b1c-4e3f-9a5d-7c2b1e0f4a6d?api-version=2025-09-01" -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/7b2e4c60-1d3f-4a58-8c6b-9e0f1a2b3c4d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2d4f6a8b-0c1e-4b3d-9f5a-7b8c9d0e1f2a -d client_secret=fictional-test-secret -d scope=https://communication.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')"
{"id":"0f6a2d4e-8b1c-4e3f-9a5d-7c2b1e0f4a6d","status":"Succeeded"}
```

Read the message in the recipient's inbox. The received time comes from the [service time](../../management.md#service-time), so it differs on each run:

```console
$ azure-double mail show --address alex.lee@contoso.example --id 1 --output json
{"cc":[],"from":"donotreply@contoso.example","html":"<p>Your order shipped.</p>","id":1,"read":false,"receivedAt":"[..]","source":"communication-services","subject":"Order 1001 shipped","text":"Your order shipped.","to":["alex.lee@contoso.example"]}
```

Pass the resource's endpoint and a credential for the same application to a client, as the [.NET sample](connect.md#net) does. To sign in with a key instead, take `primaryConnectionString` from the answer that creates the resource.
