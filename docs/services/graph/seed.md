# Seed test data

[Microsoft Graph](README.md) / Seed test data

Load users, groups, and memberships with one tenant document, read them back, and call Graph for them.

A test seeds the directory through the [management API](../../management.md#tenants), because Graph serves no write requests. The Portal has no Microsoft Graph page; its [Overview and About pages](../../portal.md) show runtime status only.

1. Save this tenant document as `seed.json`. It holds the fictional Contoso organization with one user and one security group that contains the user:

   ```json
   {
     "organization": {
       "id": "975b7a10-c962-476d-89ce-5bbafa8c8941",
       "displayName": "Contoso",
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
     "groups": [
       {
         "id": "902b6599-9375-4980-b410-a52ae1d34de9",
         "displayName": "Testers",
         "groupTypes": [],
         "mailEnabled": false,
         "mailNickname": "testers",
         "securityEnabled": true,
         "members@odata.bind": ["directoryObjects/6c59d957-25f0-4222-b959-c738fcc2598e"]
       }
     ]
   }
   ```

2. Import it into the running Azure Double. The command exits with status `0` and prints the counts:

   ```console
   $ azure-double tenant import --document seed.json
   tenant                  975b7a10-c962-476d-89ce-5bbafa8c8941
   displayName             Contoso
   users                   1
   groups                  1
   applications            0
   servicePrincipals       0
   appRoleAssignments      0
   oauth2PermissionGrants  0
   subscriptions           0
   roleAssignments         0
   etag                    "1"

   changes:
     {}
   ```

3. Read the stored resources back through the CLI:

   ```console
   $ azure-double tenant resource list --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941 --collection users
   ID                                    DISPLAY-NAME  ETAG
   6c59d957-25f0-4222-b959-c738fcc2598e  Avery Fox     "2"
   $ azure-double tenant resource list --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941 --collection groups
   ID                                    DISPLAY-NAME  ETAG
   902b6599-9375-4980-b410-a52ae1d34de9  Testers       "3"
   ```

4. With a valid Graph bearer token for the tenant, call `GET /v1.0/users/6c59d957-25f0-4222-b959-c738fcc2598e/transitiveMemberOf` on the Graph listener to list the Testers group. Without a valid token, Graph answers `401` with a Graph error and no user data:

   ```console
   $ curl -sS -i http://127.0.0.1:62321/v1.0/users
   HTTP/1.1 401 Unauthorized
   content-type: application/json
   request-id: 7eb10839fdb62e9e10e7f929147e3e9e
   content-length: 283
   date: Sat, 12 Dec 2026 15:28:01 GMT

   {"error":{"code":"InvalidAuthenticationToken","innerError":{"client-request-id":null,"date":"2026-12-12T15:28:01.7739276Z","request-id":"7eb10839fdb62e9e10e7f929147e3e9e"},"message":"The bearer token is missing or invalid. Supply a valid token from the configured local authority."}}
   ```

A change through the management API, such as `azure-double tenant resource set` or `delete`, appears in the next Graph request. To test throttling, add a fault rule as [Throttle Microsoft Graph](../../management.md#throttle-microsoft-graph) describes.

A service principal's `servicePrincipalNames` hold what the tenant document gives; Azure Double doesn't add the `appId`. Include the `appId` in `servicePrincipalNames` so the Azure CLI's lookup finds the service principal.
