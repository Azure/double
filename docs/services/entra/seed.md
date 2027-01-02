# Seed test data

[Microsoft Entra ID authority](README.md) / Seed test data

Import a fictional tenant that holds the users, applications, consent, and roles that a sign-in needs, then read it back and get a token.

The authority reads the tenant that [Tenants](../../management.md#tenants) imports through the management API, or that `azure-double start` imports from `--seed` or `AZURE_DOUBLE_SEED` [before any listener starts](../../start-azure-double.md#load-tenants-at-start). A tenant document holds Microsoft Graph-shaped organization, user, application, service principal, app role assignment, and delegated grant objects.

Use fictional IDs, and generate test passwords and secrets inside the test. Changes to the directory apply to the next request without a restart. To change or remove imported state, see [Manage Azure Double](../../management.md).

## Import a tenant and get a token

Start a fresh instance with `azure-double start` in one terminal and leave it running. Run the commands in this section in a second terminal, in one Bash session. `ROOT` names the file that holds the installation root's certificate.

```text
azure-double certificate export > root.pem
export AUTHORITY=https://localhost:7402
export ROOT=root.pem
export TENANT=8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d
export CLIENT=2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c
```

Save this document as `seed.json`. It holds the fictional Contoso tenant with one user, a client application with its secret, and the service principals of the client and of the API it calls:

```json
{
  "organization": {
    "id": "8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d",
    "displayName": "Contoso Test Tenant",
    "verifiedDomains": [
      { "name": "contoso.example", "isDefault": true, "isInitial": true, "type": "Managed" }
    ]
  },
  "users": [
    {
      "id": "6c59d957-25f0-4222-b959-c738fcc2598e",
      "accountEnabled": true,
      "displayName": "Avery Fox",
      "mailNickname": "avery",
      "userPrincipalName": "avery@contoso.example",
      "userType": "Member"
    }
  ],
  "applications": [
    {
      "id": "1b2c3d4e-5f60-4718-8a9b-0c1d2e3f4a5b",
      "appId": "2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c",
      "displayName": "Orders Client",
      "passwordCredentials": [
        {
          "keyId": "3d4e5f60-7182-4930-8c1d-2e3f4a5b6c7d",
          "secretText": "fictional-test-secret",
          "startDateTime": "2020-01-01T00:00:00Z",
          "endDateTime": "2099-01-01T00:00:00Z"
        }
      ]
    }
  ],
  "servicePrincipals": [
    {
      "id": "4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e",
      "appId": "2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c",
      "displayName": "Orders Client"
    },
    {
      "id": "5f607182-93a4-4b52-8e3f-4a5b6c7d8e9f",
      "appId": "60718293-a4b5-4c63-9f4a-5b6c7d8e9fa0",
      "displayName": "Orders API",
      "servicePrincipalNames": ["api://orders.contoso.example"]
    }
  ]
}
```

Import it. The command sends `POST /api/management/tenants`.

```console
$ azure-double tenant import --document seed.json
tenant                  8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d
displayName             Contoso Test Tenant
users                   1
groups                  0
applications            1
servicePrincipals       2
appRoleAssignments      0
oauth2PermissionGrants  0
subscriptions           0
roleAssignments         0
etag                    "1"

changes:
  {
    "applications[0].passwordCredentials[0].hint": "added"
  }
```

Read the users back with `GET /api/management/tenants/{tenant}/{collection}`:

```console
$ azure-double tenant resource list --tenant "$TENANT" --collection users
ID                                    DISPLAY-NAME  ETAG
6c59d957-25f0-4222-b959-c738fcc2598e  Avery Fox     "2"
```

Read the tenant's issuer and token endpoint from its v2.0 discovery document:

```console
$ curl -sS --cacert "$ROOT" -X GET "$AUTHORITY/$TENANT/v2.0/.well-known/openid-configuration" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["issuer"]); print(d["token_endpoint"])'
https://localhost:7402/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/v2.0
https://localhost:7402/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/oauth2/v2.0/token
```

Request an application token with the client credentials grant, and print claims from it. The command reads the claims without checking the token's signature, which an API must check.

```console
$ curl -sS --cacert "$ROOT" -X POST "$AUTHORITY/$TENANT/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id="$CLIENT" -d client_secret=fictional-test-secret -d scope=api://orders.contoso.example/.default | python3 -c 'import base64,json,sys; c=json.loads(base64.urlsafe_b64decode(json.load(sys.stdin)["access_token"].split(".")[1]+"==")); [print(k,c[k]) for k in ("aud","iss","oid","tid")]'
aud api://orders.contoso.example
iss https://sts.windows.net/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/
oid 4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e
tid 8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d
```

The token has the v1.0 issuer, not the one in the v2.0 discovery document, because the seed has no application object that asks for v2.0 tokens for the Orders API. [Tokens](operations.md#tokens) describes the choice.

Send a wrong secret. The `correlation_id`, `timestamp` and `trace_id` values differ on every run.

```console
$ curl -sS --cacert "$ROOT" -X POST "$AUTHORITY/$TENANT/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id="$CLIENT" -d client_secret=wrong -d scope=api://orders.contoso.example/.default -w '\nHTTP %{http_code}\n'
{"correlation_id":"[..]","error":"invalid_client","error_codes":[7000215],"error_description":"The client credential is invalid.","timestamp":"[..]","trace_id":"[..]"}
HTTP 401
```

In the portal, open [Directory](../../portal.md#directory). Choose **Contoso Test Tenant** under **Tenant** and **Applications** under **Collection** to see the client, or edit it with **Edit**. The next token request uses the change.

## Import an application for user sign-in

1. Add an enabled user with a `userPrincipalName` and, to test the password form, a `passwordProfile.password`.
2. Add the application with a callback under `web.redirectUris` for a confidential client, `spa.redirectUris`, or `publicClient.redirectUris` for a public client. A confidential client also needs a `passwordCredentials` secret or a certificate in `keyCredentials`.
3. Add a service principal for the application, and one for each API it calls, with the API's identifier in `servicePrincipalNames`.
4. Add an `oauth2PermissionGrants` entry from the client's service principal to the API's, with the scopes the sign-in asks for. A sign-in for `openid`, `profile`, `email`, or `offline_access` alone asks Microsoft Graph for them, so list them in the grant for the Microsoft Graph service principal.

The [`authorize_error` test tenant](../../../tests/acceptance/entra/authorize_error.py#L43) holds one member, one confidential client with a callback, and a grant for the `read` scope of a synthetic API.

## Import roles for application tokens

Import the resource application's `appRoles` and the matching `appRoleAssignments` to the client's service principal, directly or through a group. A resource that allows ACL-based access can get a token without roles.

## Import a guest

A guest is a `userType` `Guest` user whose `@azureDouble.homeTenantId` annotation names its home tenant.

1. Import the guest's home tenant with an enabled member whose principal name is in a domain that tenant verifies.
2. In the inviting tenant, add a user with `userType` `Guest`, `mail` set to the home member's principal name, and `@azureDouble.homeTenantId` set to the home tenant's ID.
3. To sign the guest in with a password of the inviting tenant instead, give the guest a `passwordProfile.password`. It then signs in with its principal name in the inviting tenant.

[Sign in a test user](sign-in.md#sign-in-a-guest) shows how the picker offers the guest, and [Guests and aliases](operations.md#guests-and-aliases) gives the tokens it gets.

## Import a multitenant application

The [multitenant guide](https://learn.microsoft.com/en-us/entra/identity-platform/howto-convert-app-to-be-multi-tenant) keeps the application object and its credentials in the registering tenant, and consent creates a service principal in each other tenant.

1. In the registering tenant, import the application with a `signInAudience` of `AzureADMultipleOrgs` or `AzureADandPersonalMicrosoftAccount`, its redirect URIs, and its credentials.
2. In each consenting tenant, import a service principal with the same `appId`, with its delegated grants and its app role assignments.

Other tenants find the application only when exactly one imported tenant registers its `appId`. A single-tenant application (`AzureADMyOrg`, the [Microsoft Graph default](https://learn.microsoft.com/en-us/graph/api/resources/application?view=graph-rest-1.0#properties)) is unknown to every other tenant, even one that holds its service principal.

## Import a certificate

Add the public certificate to the application's `keyCredentials`, with `type` `AsymmetricX509Cert`, `usage` `Verify`, and `key` set to the base64-encoded DER certificate. Keep the private key in the test process. [Sign in with a certificate](certificate-credentials.md) uses it.
