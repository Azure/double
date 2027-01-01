# Fail a token request and read the log

[Managed Identities for Azure Resources](README.md) / Fail a token request and read the log

Make the listener's next token request fail with a [fault rule](../../management.md#fault-rules), then read what answered each request from the [request log](../../management.md#request-log).

The service has no identities or tokens to seed. Start a fresh instance with the command in [Connect a client](connect.md#shared-setup), then run these commands in one Bash session:

```text
export MI=http://127.0.0.1:7498
```

1. Make the next IMDS token request fail with `410`, which IMDS returns while it [goes through updates](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#retry-guidance). The body is made up. The command sends `PUT /api/management/faults/imds-updating`.

   ```console
   $ azure-double fault set --name imds-updating --host managedIdentity --method GET --path /metadata/identity/oauth2/token --status 410 --body '{"error":"gone"}' --count 1 --output json | python3 -c 'import json,sys; f=json.load(sys.stdin); print(f["name"],f["status"],f["remaining"])'
   imds-updating 410 1
   ```

2. Request a token as a client does. The rule answers once.

   ```console
   $ curl -sS -X GET "$MI/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https://vault.azure.net" -H 'Metadata: true' -w '\nHTTP %{http_code}\n'
   {"error":"gone"}
   HTTP 410
   ```

3. Send the request again. It passes the header check and reaches no provider.

   ```console
   $ curl -sS -X GET "$MI/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https://vault.azure.net" -H 'Metadata: true' -w '\nHTTP %{http_code}\n'
   {"error":{"code":"NotImplemented","message":"Azure Double doesn't emulate GET /metadata/identity/oauth2/token."}}
   HTTP 501
   ```

4. Send an App Service request with the wrong secret. The `403` has no body.

   ```console
   $ curl -sS -X GET "$MI/MSI/token?api-version=2019-08-01&resource=https://vault.azure.net" -H 'X-IDENTITY-HEADER: wrong' -w 'HTTP %{http_code}\n'
   HTTP 403
   ```

5. Read the requests back, with what answered each one.

   ```console
   $ azure-double request list --host managedIdentity --output json | python3 -c 'import json,sys; [print(r["path"],r["status"],r["answeredBy"]) for r in json.load(sys.stdin)]'
   /metadata/identity/oauth2/token 410 fault:imds-updating
   /metadata/identity/oauth2/token 501 unrouted
   /MSI/token 403 identity-header
   ```

In the portal, open [Management](../../portal.md#management). Find `azure-double request list`, enter `managedIdentity` in **host** and choose **Run** to see the same requests.
