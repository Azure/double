# Check a tenant document

A *tenant document* is the JSON file that `azure-double tenant import` reads: one Microsoft Entra tenant, written as the Microsoft Graph v1.0 resources it holds. [Tenants](management.md#tenants) lists its keys and the Graph resource page each one follows. `azure-double directory check <file>` checks a tenant document with the same document validation as `tenant import`. The command only reads the file: it doesn't change the file, start Azure Double, or contact Azure. Run `azure-double directory --help` to list the command and its syntax.

Check a document after you write or change it, and in a script before you import it. The exit status says whether the document is valid, and the report names the field to fix and the published page that describes it. Use fictional data only; never put a real password or secret in a tenant document.

1. Save this fictional tenant document as `tenant.json`:

   ```json
   {
     "organization": {
       "id": "784a16c7-f35a-4302-aea4-6f8c3619f42c",
       "displayName": "Home",
       "verifiedDomains": [{ "name": "home.test", "isDefault": true, "isInitial": true }]
     },
     "users": [
       {
         "id": "e89b2e30-8b27-434e-886e-ab6c6ded30cb",
         "displayName": "Member",
         "userPrincipalName": "member@home.test",
         "accountEnabled": true,
         "passwordProfile": { "password": "Not-a-real-password-1" }
       }
     ],
     "groups": [
       {
         "id": "3b200c10-c256-4a6e-ab17-77b4b5825602",
         "displayName": "Administrators",
         "mailNickname": "administrators",
         "mailEnabled": false,
         "securityEnabled": true,
         "members@odata.bind": [
           "https://graph.microsoft.com/v1.0/directoryObjects/e89b2e30-8b27-434e-886e-ab6c6ded30cb"
         ]
       }
     ]
   }
   ```

2. Run `azure-double directory check tenant.json` with the installed command. If you built a debug executable, run `./target/debug/azure-double directory check tenant.json` from the repository root with `tenant.json` in that directory, as in this capture. A valid document prints one line with the tenant ID and how many resources of each kind it holds, and exits with status `0`:

   ```console
   $ ./target/debug/azure-double directory check tenant.json
   {"appRoleAssignments":0,"applications":0,"groups":1,"oauth2PermissionGrants":0,"roleAssignments":0,"servicePrincipals":0,"subscriptions":0,"tenant":"784a16c7-f35a-4302-aea4-6f8c3619f42c","users":1,"valid":true}
   $ echo "exit $?"
   exit 0
   ```

On success, the command writes one JSON object to standard output with `valid: true`, the `tenant` ID, and a count for each key of the document other than `organization`, then exits with status `0`. If the file can't be read, isn't JSON, isn't a JSON object, is larger than 16 MiB, the default [body limit](providers.md#body-limit) of a management request, as `tenant import` sends it, or breaks a rule that `tenant import` enforces, the command writes a JSON object with `valid: false` and an `errors` array to standard error, then exits with status `1`. The check stops at the first problem, as the import does, so the array holds one error with three fields:

| Field | Holds |
|---|---|
| `path` | Where the problem is, such as `users[0].id`. `file` means the file couldn't be read, and `document` means a problem with the document as a whole: it isn't valid JSON, isn't a JSON object, or is too large for `tenant import` to send. |
| `message` | The message `tenant import` gives for the same document, with how to fix it. |
| `doc` | The page that describes the field. A path that names a property Azure Double has its own Microsoft Graph reference for, such as `passwordProfile`, links to that reference, even inside a subscription, as in `subscriptions[0].tags.passwordProfile`. Otherwise it links to the Microsoft Graph reference for the resource, Azure's Subscription specification for a subscription, or [Tenants](management.md#tenants) for the document as a whole. `registeredProviders`, which Azure Double adds, links to [Tenants](management.md#tenants). |

A message can name an ID or sign-in name from the document, as the import's does, but never a password or a client secret. For invalid JSON, it gives the line and column instead of the text. Unknown directory commands and missing or extra arguments exit with status `2` and show the command syntax.

In this run, `bad-id.json` is `tenant.json` with the user's `id` changed to `member`, which isn't a GUID:

```console
$ ./target/debug/azure-double directory check bad-id.json
{"errors":[{"doc":"https://learn.microsoft.com/en-us/graph/api/resources/user","message":"users[0].id is \"member\", which isn't a GUID. Write it as 32 hexadecimal digits in the form 00000000-0000-0000-0000-000000000000.","path":"users[0].id"}],"valid":false}
$ echo "exit $?"
exit 1
```

In this run, the file doesn't exist, so the report names the file as the problem:

```console
$ ./target/debug/azure-double directory check missing.json
{"errors":[{"doc":"https://github.com/Azure/double/blob/main/docs/management.md#tenants","message":"The file can't be read. Check that it exists and that you can read it.","path":"file"}],"valid":false}
$ echo "exit $?"
exit 1
```


When the check succeeds, [import the document](management.md#tenants) into a running instance.
