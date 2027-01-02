# Connect a client

[Azure Communication Services](README.md) / Connect a client

Start Azure Double with the Communication Services email listener, create a resource, then connect the released client.

## Shared setup

The email listener is opt-in. Start it on a plain-HTTP port with `--communication-email-port`, or over HTTPS with `--communication-email-origin`, as [Default ports](../../start-azure-double.md#default-ports) lists. The released client sends a Microsoft Entra token only over HTTPS, and an access key over either.

```sh
azure-double start --communication-email-origin https://localhost:7410
```

[Serve a listener over HTTPS](../../start-azure-double.md#serve-a-listener-over-https) describes the option. Trust the [installation root](../../cli.md#manage-the-installation-root) in the client process.

Create a resource with the addresses it sends from:

```sh
azure-double communication resource create --name contoso-email --senders donotreply@contoso.example
```

The command returns the resource's `endpoint`, two access keys, and a connection string for each key. Save the connection string, because nothing returns the keys again. The [management reference](../../management-reference.md#azure-double-communication-resource-create) lists every field.

The endpoint is a path on the listener, such as `https://localhost:7410/contoso-email`, as [Differences from Azure](differences.md#resource-address) says. An instance can have several resources.

### Microsoft Entra sign-in

Import a [tenant](../../management.md#tenants) that holds the client application, its service principal, and a service principal whose `servicePrincipalNames` lists `https://communication.azure.com/` and `https://communication.azure.com`. Then let the application's service principal send, by its object ID:

```sh
azure-double communication resource grant --name contoso-email --principal cccccccc-0000-4000-8000-000000000001
```

The command prints nothing when it succeeds. Repeat it for each user or service principal.

## Connect a released client

### .NET

**Sample:** [`test_email_send_and_poll_access_key`](../../../tests/acceptance/communication-services/Program.cs#L93) sends a message with `Azure.Communication.Email` 1.1.0 and an access key. [`test_email_send_entra_token_credential`](../../../tests/acceptance/communication-services/Program.cs#L215) sends one with a Microsoft Entra token and `Azure.Identity` 1.21.0. [`cargo xtask acceptance-suite communication-services`](../../xtask.md#cargo-xtask-acceptance-suite) runs them on Linux with rootless Podman.

**Configure the client.** Create `new EmailClient(connectionString)` with the resource's `primaryConnectionString`. The [EmailClient reference](https://learn.microsoft.com/en-us/dotnet/api/azure.communication.email.emailclient) documents the constructors.

For a Microsoft Entra token, create `new EmailClient(new Uri(endpoint), credential)` with the resource's `endpoint`. The credential is `new ClientSecretCredential(tenantId, clientId, clientSecret, options)`, where the options set [`AuthorityHost`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to the address that `azure-double start` reports as `endpoints.authority`.

The credential can't validate the local authority, a client gap that [Differences from Azure](differences.md#authority-validation) describes. The sample sets `DisableInstanceDiscovery` in test code, and production code must not keep that setting.

**What the sample does:**

1. Creates a resource with `POST /api/management/communication-services/resources/{name}` and takes its first connection string.
2. Creates an `EmailClient` from the connection string.
3. Calls `SendAsync` with `WaitUntil.Completed`, a sender address of the resource, and one recipient. The send answers `202`, and the client then reads the operation until it finishes.
4. Checks that the operation's status is `Succeeded`, and that the send and each read gave the same operation ID.

Read the message with `azure-double mail list` and `azure-double mail show`, as [Read an inbox](../../mail.md#read-an-inbox) describes.
