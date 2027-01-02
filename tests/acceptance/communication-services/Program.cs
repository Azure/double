using System.Net.Http.Json;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;
using Azure;
using Azure.Communication.Email;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return;
}

var tests = new Dictionary<string, Func<Task>>
{
    ["email-send-and-poll-access-key"] = Cases.test_email_send_and_poll_access_key,
    ["email-get-send-result-by-id"] = Cases.test_email_get_send_result_by_id,
    ["email-inbox-delivery"] = Cases.test_email_inbox_delivery,
    ["email-multiple-recipients-bcc-hidden"] = Cases.test_email_multiple_recipients_bcc_hidden,
    ["email-reply-to-headers-attachment"] = Cases.test_email_reply_to_headers_attachment,
    ["email-send-entra-token-credential"] = Cases.test_email_send_entra_token_credential,
    ["email-wrong-access-key-refused"] = Cases.test_email_wrong_access_key_refused,
    ["email-no-recipient-refused-by-client"] = Cases.test_email_no_recipient_refused_by_client,
    ["email-same-operation-id-single-delivery"] = Cases.test_email_same_operation_id_single_delivery,
    ["email-offline-send"] = Cases.test_email_offline_send,
};
if (args is ["--results", var results])
{
    var cases = new List<object>();
    foreach (var test in tests)
    {
        try
        {
            await Mailbox.Empty();
            await test.Value();
            cases.Add(Result(test.Key, "passed", "The released Azure.Communication.Email client matched the expected result."));
        }
        catch (RequestFailedException error)
        {
            cases.Add(Result(test.Key, "failed", error.Status == 0
                ? "The SDK received no HTTP response."
                : $"Unexpected SDK status {error.Status}, code {error.ErrorCode}."));
        }
        catch (ScenarioFailure error)
        {
            cases.Add(Result(test.Key, "failed", error.Message));
        }
        catch (Exception error)
        {
            cases.Add(Result(test.Key, "failed", error.GetType().Name));
        }
    }
    File.WriteAllText(results, JsonSerializer.Serialize(new { cases }));
    return;
}
await Mailbox.Empty();
await tests.Single(test => TestName(test.Key) == args.Single()).Value();

static string TestName(string id) => "test_" + id.Replace('-', '_');

static object Result(string id, string outcome, string detail) => new
{
    id,
    outcome,
    detail,
    tests = new[] { $"tests/acceptance/communication-services/Program.cs::{TestName(id)}" },
};

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

sealed class ScenarioFailure(string message) : Exception(message);

/// The scenarios, each named for its case. Each one runs the released client against a resource it
/// creates through Azure Double's management API, and reads the inboxes through the mail operations.
static class Cases
{
    const string Sender = "donotreply@contoso.example";
    const string Alex = "alex.lee@contoso.example";

    static EmailMessage Simple(string to) => new(Sender,
        new EmailRecipients(new[] { new EmailAddress(to) }),
        new EmailContent("Order 1001 shipped")
        {
            PlainText = "Your order shipped.",
            Html = "<p>Your order shipped.</p>",
        });

    public static async Task test_email_send_and_poll_access_key()
    {
        var resource = await Resource.Create();
        var client = resource.Client();
        var operation = await client.SendAsync(WaitUntil.Completed, Simple(Alex));
        Check(operation.HasCompleted, "The long-running operation completes.");
        Check(!string.IsNullOrEmpty(operation.Id), "The operation ID is non-empty.");
        Check(operation.Value.Status == EmailSendStatus.Succeeded, $"The status is {operation.Value.Status}.");
        var send = resource.Send();
        Check(send.Status == 202 && send.OperationLocation, "Email_Send answers 202 with an Operation-Location header.");
        var accepted = send.Json("The 202 body");
        Check(Text(accepted, "id") == operation.Id, "The 202 body's id is the operation ID.");
        Check(Text(accepted, "status") is "NotStarted" or "Running", $"The 202 body's status is {Text(accepted, "status")}.");
        var reads = resource.Reads();
        Check(reads.Count > 0, "The client read the operation's status.");
        foreach (var read in reads)
        {
            Check(read.Status == 200 && read.Path.EndsWith($"/emails/operations/{operation.Id}", StringComparison.Ordinal),
                "Each status read answers 200 for the same operation ID.");
            Check(Text(read.Json("A status read's body"), "id") == operation.Id, "Each status read's id is the operation ID.");
        }
        var last = reads[^1].Json("The last status read's body");
        Check(Text(last, "status") == "Succeeded", $"The last status read's status is {Text(last, "status")}.");
        Check(!last.TryGetProperty("error", out var error) || error.ValueKind == JsonValueKind.Null,
            "The last status read has no error.");
    }

    public static async Task test_email_get_send_result_by_id()
    {
        var resource = await Resource.Create();
        var client = resource.Client();
        var operation = await client.SendAsync(WaitUntil.Started, Simple(Alex));
        var id = operation.Id;
        Check(!string.IsNullOrEmpty(id), "The started operation has an ID.");
        await operation.UpdateStatusAsync();
        var read = resource.Reads().LastOrDefault();
        Check(read != null && read.Status == 200
            && read.Path.EndsWith($"/emails/operations/{id}", StringComparison.Ordinal),
            "The status read answers 200 for the operation ID.");
        var result = read!.Json("The status read's body");
        Check(Text(result, "id") == id, "The status read's id is the operation ID.");
        Check(Text(result, "status") is "NotStarted" or "Running" or "Succeeded",
            $"The status read's status is {Text(result, "status")}.");
        await operation.WaitForCompletionAsync();
        Check(operation.Value.Status == EmailSendStatus.Succeeded, $"The status is {operation.Value.Status}.");
        Check(operation.Id == id, "The operation keeps its ID.");
    }

    public static async Task test_email_inbox_delivery()
    {
        var resource = await Resource.Create();
        var operation = await resource.Client().SendAsync(WaitUntil.Completed, Simple(Alex));
        Check(operation.Value.Status == EmailSendStatus.Succeeded, $"The status is {operation.Value.Status}.");
        var inbox = await Mailbox.Read(Alex);
        Check(inbox.Count == 1, $"The inbox holds {inbox.Count} messages.");
        var message = inbox[0];
        Check(message.GetProperty("from").GetString() == Sender, "The sender is the sender address.");
        Check(message.GetProperty("subject").GetString() == "Order 1001 shipped", "The subject is as sent.");
        Check(message.GetProperty("text").GetString() == "Your order shipped.", "The plain-text body is as sent.");
        Check(message.GetProperty("html").GetString() == "<p>Your order shipped.</p>", "The HTML body is as sent.");
    }

    public static async Task test_email_multiple_recipients_bcc_hidden()
    {
        const string Blair = "blair.ng@contoso.example";
        const string Casey = "casey.diaz@contoso.example";
        const string Drew = "drew.kim@contoso.example";
        var resource = await Resource.Create();
        var message = new EmailMessage(Sender,
            new EmailRecipients(
                new[] { new EmailAddress(Alex), new EmailAddress(Blair) },
                new[] { new EmailAddress(Casey) },
                new[] { new EmailAddress(Drew) }),
            new EmailContent("Team update") { PlainText = "The team update." });
        var operation = await resource.Client().SendAsync(WaitUntil.Completed, message);
        Check(operation.Value.Status == EmailSendStatus.Succeeded, $"The status is {operation.Value.Status}.");
        foreach (var address in new[] { Alex, Blair, Casey, Drew })
        {
            var inbox = await Mailbox.Read(address);
            Check(inbox.Count == 1, $"{address} holds {inbox.Count} messages.");
            var copy = inbox[0];
            Check(copy.GetProperty("subject").GetString() == "Team update", $"{address} has the sent subject.");
            Check(SameSet(Addresses(copy, "to"), new[] { Alex, Blair }), $"{address}'s copy lists both To recipients.");
            Check(SameSet(Addresses(copy, "cc"), new[] { Casey }), $"{address}'s copy lists the Cc recipient.");
            if (address == Drew)
            {
                Check(SameSet(Addresses(copy, "bcc"), new[] { Drew }), "The Bcc copy's bcc holds only its own address.");
            }
            else
            {
                Check(Addresses(copy, "bcc").Length == 0, $"{address}'s copy has no bcc.");
                Check(!copy.GetRawText().Contains(Drew, StringComparison.OrdinalIgnoreCase),
                    $"{address}'s copy doesn't show the Bcc address.");
            }
        }
    }

    public static async Task test_email_reply_to_headers_attachment()
    {
        var resource = await Resource.Create();
        var message = Simple(Alex);
        message.ReplyTo.Add(new EmailAddress("support@contoso.example"));
        message.Headers.Add("x-order-id", "1001");
        message.Attachments.Add(new EmailAttachment("invoice.txt", "text/plain", BinaryData.FromString("Invoice 1001")));
        var operation = await resource.Client().SendAsync(WaitUntil.Completed, message);
        Check(operation.Value.Status == EmailSendStatus.Succeeded, $"The status is {operation.Value.Status}.");
        var inbox = await Mailbox.Read(Alex);
        Check(inbox.Count == 1, $"The inbox holds {inbox.Count} messages.");
        var copy = inbox[0];
        Check(SameSet(Addresses(copy, "replyTo"), new[] { "support@contoso.example" }), "The reply-to address is kept.");
        Check(copy.TryGetProperty("headers", out var headers) && headers.EnumerateArray().Any(header =>
            string.Equals(header.GetProperty("name").GetString(), "x-order-id", StringComparison.OrdinalIgnoreCase)
            && header.GetProperty("value").GetString() == "1001"), "The custom header is kept.");
        Check(copy.TryGetProperty("attachments", out var attachments) && attachments.GetArrayLength() == 1,
            "The message has one attachment.");
        var attachment = attachments[0];
        Check(attachment.GetProperty("name").GetString() == "invoice.txt", "The attachment's name is kept.");
        Check(attachment.GetProperty("contentType").GetString() == "text/plain", "The attachment's type is kept.");
        Check(attachment.GetProperty("content").GetString() == "SW52b2ljZSAxMDAx", "The attachment's bytes are kept.");
        Check((await Mailbox.Read("support@contoso.example")).Count == 0, "The reply-to address gets no copy.");
    }

    public static async Task test_email_send_entra_token_credential()
    {
        var resource = await Resource.Create();
        Check(resource.Endpoint.Scheme == "https", "The bearer form needs the listener's HTTPS origin.");
        var application = await Application.Create();
        await resource.Grant(application.Principal);
        var client = new EmailClient(resource.Endpoint, application.Credential(), resource.Options());
        var operation = await client.SendAsync(WaitUntil.Completed, Simple(Alex));
        Check(!string.IsNullOrEmpty(operation.Id), "The operation ID is non-empty.");
        Check(operation.Value.Status == EmailSendStatus.Succeeded, $"The status is {operation.Value.Status}.");
        var send = resource.Send();
        Check(send.Status == 202 && send.Bearer, "Email_Send answers 202 to the bearer token.");
        var accepted = send.Json("The 202 body");
        Check(!string.IsNullOrEmpty(Text(accepted, "id")), "The 202 body's id is non-empty.");
        Check(Text(accepted, "status") is "NotStarted" or "Running", $"The 202 body's status is {Text(accepted, "status")}.");
        var reads = resource.Reads();
        Check(reads.Count > 0 && reads.All(read => read.Status == 200 && read.Bearer),
            "Each status read answers 200 to the bearer token.");
        Check(Text(reads[^1].Json("The last status read's body"), "status") == "Succeeded",
            "The last status read's status is Succeeded.");
        Check((await Mailbox.Read(Alex)).Count == 1, "The recipient's inbox holds the message.");

        // The grant is what lets the caller send: an application of another tenant, which the
        // resource granted nothing, is refused and delivers nothing.
        const string Blair = "blair.ng@contoso.example";
        var ungranted = await Application.Create();
        try
        {
            await new EmailClient(resource.Endpoint, ungranted.Credential()).SendAsync(WaitUntil.Completed, Simple(Blair));
            throw new ScenarioFailure("The send by an application without a grant succeeded.");
        }
        catch (RequestFailedException error)
        {
            Check(error.Status is < 200 or > 299, $"The ungranted send's status is {error.Status}.");
        }
        Check((await Mailbox.Read(Blair)).Count == 0, "The ungranted send delivered nothing.");
        Check((await Mailbox.Read(Alex)).Count == 1, "The recipient's inbox still holds one message.");
    }

    public static async Task test_email_wrong_access_key_refused()
    {
        var resource = await Resource.Create();
        var wrong = Convert.ToBase64String(RandomNumberGenerator.GetBytes(32));
        var client = new EmailClient($"endpoint={resource.Endpoint};accesskey={wrong}", resource.Options());
        try
        {
            await client.SendAsync(WaitUntil.Completed, Simple(Alex));
            throw new ScenarioFailure("The send with the wrong access key succeeded.");
        }
        catch (RequestFailedException error)
        {
            Check(error.Status is < 200 or > 299, $"The refusal's status is {error.Status}.");
        }
        var send = resource.Send();
        Check(send.Status is < 200 or > 299, $"Email_Send answers {send.Status}.");
        var refusal = send.Json("The refusal's body");
        Check(refusal.ValueKind == JsonValueKind.Object && refusal.TryGetProperty("error", out var detail)
            && detail.ValueKind == JsonValueKind.Object && Text(detail, "code") is { Length: > 0 },
            "The refusal's body is an ErrorResponse with an error code.");
        Check((await Mailbox.Read(Alex)).Count == 0, "The recipient's inbox is empty.");
        Check((await Mailbox.Addresses()).All(address => address.GetProperty("messages").GetInt32() == 0),
            "No inbox received a message.");
    }

    public static async Task test_email_no_recipient_refused_by_client()
    {
        var resource = await Resource.Create();
        var message = new EmailMessage(Sender,
            new EmailRecipients(new List<EmailAddress>(), new List<EmailAddress>(), new List<EmailAddress>()),
            new EmailContent("No one") { PlainText = "Nobody gets this." });
        try
        {
            await resource.Client().SendAsync(WaitUntil.Completed, message);
            throw new ScenarioFailure("The send with no recipient didn't throw.");
        }
        catch (ArgumentException error)
        {
            Check(error.GetType() == typeof(ArgumentException), $"The client throws {error.GetType()}.");
        }
        Check(resource.Exchanges.Count == 0, "The client sent no request to Azure Double.");
        Check(await resource.LoggedSends() == 0, "Azure Double logged no send.");
        Check((await Mailbox.Addresses()).All(address => address.GetProperty("messages").GetInt32() == 0),
            "No inbox received a message.");
    }

    public static async Task test_email_same_operation_id_single_delivery()
    {
        var resource = await Resource.Create();
        var client = resource.Client();
        var operationId = new Guid("6f9619ff-8b86-4011-b42d-00c04fc964ff");
        var first = await client.SendAsync(WaitUntil.Completed, Simple(Alex), operationId);
        Check(first.Value.Status == EmailSendStatus.Succeeded, $"The first send's status is {first.Value.Status}.");
        try
        {
            await client.SendAsync(WaitUntil.Completed, Simple(Alex), operationId);
        }
        catch (RequestFailedException)
        {
        }
        Check((await Mailbox.Read(Alex)).Count == 1, "The inbox holds exactly one copy.");
    }

    public static async Task test_email_offline_send()
    {
        var resource = await Resource.Create();
        Check(resource.Endpoint.IsLoopback, "The endpoint is on this machine.");
        var operation = await resource.Client().SendAsync(WaitUntil.Completed, Simple(Alex));
        Check(operation.Value.Status == EmailSendStatus.Succeeded, $"The status is {operation.Value.Status}.");
        Check(resource.Exchanges.Count > 0 && resource.Exchanges.All(exchange =>
            exchange.Authority == resource.Endpoint.Authority), "Every request went to the endpoint from the connection string.");
        Check(await resource.LoggedSends() == 1, "Azure Double logged the one send.");
        Check((await Mailbox.Read(Alex)).Count == 1, "The recipient's inbox holds the message.");
    }

    /// The string property name of the object value, or null when it has none.
    public static string? Text(JsonElement value, string name) =>
        value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var property)
            && property.ValueKind == JsonValueKind.String
            ? property.GetString()
            : null;

    static string[] Addresses(JsonElement message, string field) =>
        message.TryGetProperty(field, out var list)
            ? list.EnumerateArray().Select(item => item.GetString()!).ToArray()
            : Array.Empty<string>();

    static bool SameSet(IEnumerable<string> actual, IEnumerable<string> expected) =>
        actual.ToHashSet(StringComparer.OrdinalIgnoreCase).SetEquals(expected);

    public static void Check(bool condition, string message)
    {
        if (!condition) throw new ScenarioFailure(message);
    }
}

/// Where the test reaches Azure Double.
static class Settings
{
    public static Uri Portal => Loopback("EMAIL_PORTAL", "http://127.0.0.1:7400/");
    public static Uri Authority => Loopback("EMAIL_AUTHORITY", "https://localhost:7402/");

    static Uri Loopback(string setting, string fallback)
    {
        var uri = new Uri(Environment.GetEnvironmentVariable(setting) ?? fallback);
        Cases.Check(uri.IsLoopback, $"Use a loopback URL in {setting}.");
        return uri;
    }

    public static HttpClient Http() => new(new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false })
    {
        BaseAddress = Portal,
        Timeout = TimeSpan.FromSeconds(30),
    };
}

/// A Communication Services resource that the management API created, and the exchanges its clients made.
sealed class Resource
{
    static int created;

    public required string Name { get; init; }
    public required Uri Endpoint { get; init; }
    public required string ConnectionString { get; init; }
    public List<Exchange> Exchanges { get; } = new();

    /// Creates a resource with the sender address donotreply@contoso.example. Test setup, not a released client.
    public static async Task<Resource> Create()
    {
        using var http = Settings.Http();
        var name = $"acceptance-{Interlocked.Increment(ref created)}-{Environment.ProcessId}";
        using var response = await http.PostAsJsonAsync($"api/management/communication-services/resources/{name}",
            new { senders = "donotreply@contoso.example" });
        Cases.Check(response.IsSuccessStatusCode, $"Setup: creating the resource answered {(int)response.StatusCode}.");
        var body = await response.Content.ReadFromJsonAsync<JsonElement>();
        return new Resource
        {
            Name = name,
            Endpoint = new Uri(body.GetProperty("endpoint").GetString()!),
            ConnectionString = body.GetProperty("primaryConnectionString").GetString()!,
        };
    }

    /// Client options whose only change records each exchange's method, path, status and headers.
    public EmailClientOptions Options()
    {
        var options = new EmailClientOptions();
        options.AddPolicy(new Recorder(Exchanges), HttpPipelinePosition.PerRetry);
        return options;
    }

    public EmailClient Client() => new(ConnectionString, Options());

    /// How many sends to this resource Azure Double's request log holds.
    public async Task<int> LoggedSends()
    {
        using var http = Settings.Http();
        var entries = await http.GetFromJsonAsync<JsonElement>("api/management/requests?host=communicationEmail");
        return entries.EnumerateArray().Count(entry => entry.GetProperty("method").GetString() == "POST"
            && entry.GetProperty("path").GetString() == $"/{Name}/emails:send");
    }

    /// Grants the user or service principal with the object ID `principal` permission to send email
    /// on the resource. Test setup, not a released client.
    public async Task Grant(string principal)
    {
        using var http = Settings.Http();
        using var response = await http.PostAsJsonAsync(
            $"api/management/communication-services/resources/{Name}/grants/{principal}", new { });
        Cases.Check(response.IsSuccessStatusCode, $"Setup: granting the principal answered {(int)response.StatusCode}.");
    }

    /// The one Email_Send exchange.
    public Exchange Send()
    {
        var sends = Exchanges.Where(exchange => exchange.Method == "POST"
            && exchange.Path.EndsWith("/emails:send", StringComparison.Ordinal)).ToList();
        Cases.Check(sends.Count == 1, $"The client sent Email_Send {sends.Count} times.");
        return sends[0];
    }

    /// The Email_GetSendResult exchanges, in order.
    public List<Exchange> Reads() => Exchanges.Where(exchange => exchange.Method == "GET").ToList();
}

/// A Microsoft Entra application with a client secret, in a tenant of its own that the test imports
/// through Azure Double's management API, with the service principal of Azure Communication Services
/// that the token's audience names. Every identifier and the secret are new for each run. Test setup,
/// not a released client.
sealed class Application
{
    public required string Tenant { get; init; }
    public required string Client { get; init; }
    public required string Secret { get; init; }
    /// The object ID of the application's service principal, which its tokens carry as `oid`.
    public required string Principal { get; init; }

    /// The released credential that signs in as the application at the local authority.
    public ClientSecretCredential Credential() => new(Tenant, Client, Secret,
        new ClientSecretCredentialOptions
        {
            AuthorityHost = Settings.Authority,
#if AZURE_DOUBLE_TEST
            // WARNING: Don't keep this setting in production code. It turns off authority
            // validation, so the client doesn't confirm that its sign-in server is a genuine
            // Microsoft one. It's off here only because the client can't validate Azure
            // Double's authority:
            // https://github.com/Azure/double/blob/main/docs/services/entra/differences.md#client-validation
            // and https://github.com/Azure/double/issues/986
            DisableInstanceDiscovery = true,
#endif
        });

    public static async Task<Application> Create()
    {
        var tenant = Guid.NewGuid().ToString();
        var client = Guid.NewGuid().ToString();
        var secret = Convert.ToBase64String(RandomNumberGenerator.GetBytes(24));
        var principal = Guid.NewGuid().ToString();
        var document = new
        {
            organization = new { id = tenant, displayName = "Contoso" },
            applications = new[]
            {
                new
                {
                    id = Guid.NewGuid().ToString(),
                    appId = client,
                    passwordCredentials = new[]
                    {
                        new
                        {
                            keyId = Guid.NewGuid().ToString(),
                            secretText = secret,
                            startDateTime = "2020-01-01T00:00:00Z",
                            endDateTime = "2099-01-01T00:00:00Z",
                        },
                    },
                },
            },
            servicePrincipals = new object[]
            {
                new { id = principal, appId = client },
                new
                {
                    id = Guid.NewGuid().ToString(),
                    appId = Guid.NewGuid().ToString(),
                    servicePrincipalNames = new[] { "https://communication.azure.com/", "https://communication.azure.com" },
                },
            },
        };
        using var http = Settings.Http();
        using var response = await http.PostAsJsonAsync("api/management/tenants", new { document });
        Cases.Check(response.IsSuccessStatusCode, $"Setup: importing the tenant answered {(int)response.StatusCode}.");
        return new Application { Tenant = tenant, Client = client, Secret = secret, Principal = principal };
    }
}

sealed record Exchange(string Method, string Authority, string Path, int Status, bool OperationLocation, bool Bearer, string Body)
{
    /// The response body as JSON.
    public JsonElement Json(string what)
    {
        try
        {
            using var document = JsonDocument.Parse(Body);
            return document.RootElement.Clone();
        }
        catch (JsonException)
        {
            throw new ScenarioFailure($"{what} isn't JSON.");
        }
    }
}

/// Reads each request and response for the checks, and changes neither. The pipeline buffers each
/// response body before this per-retry policy sees it, so reading the body leaves it for the client.
sealed class Recorder(List<Exchange> exchanges) : HttpPipelineSynchronousPolicy
{
    public override void OnReceivedResponse(HttpMessage message)
    {
        var uri = message.Request.Uri.ToUri();
        message.Request.Headers.TryGetValue("Authorization", out var authorization);
        exchanges.Add(new Exchange(message.Request.Method.Method, uri.Authority, uri.AbsolutePath,
            message.Response.Status, message.Response.Headers.Contains("Operation-Location"),
            authorization?.StartsWith("Bearer ", StringComparison.Ordinal) == true,
            message.Response.Content.ToString()));
    }
}

/// Azure Double's mailbox, read through its documented mail operations.
static class Mailbox
{
    /// Replaces every inbox with an empty one, so each case starts from an empty mailbox.
    public static async Task Empty()
    {
        var inboxes = (await Addresses())
            .Select(address => new { address = address.GetProperty("address").GetString(), messages = Array.Empty<object>() })
            .ToArray();
        if (inboxes.Length == 0) return;
        using var http = Settings.Http();
        using var response = await http.PostAsJsonAsync("api/management/mail", new { document = new { inboxes } });
        Cases.Check(response.IsSuccessStatusCode, $"Setup: emptying the mailbox answered {(int)response.StatusCode}.");
    }

    public static async Task<List<JsonElement>> Addresses()
    {
        using var http = Settings.Http();
        return (await http.GetFromJsonAsync<JsonElement>("api/management/mail/addresses")).EnumerateArray().ToList();
    }

    /// Each message in the inbox of address, as mail show returns it.
    public static async Task<List<JsonElement>> Read(string address)
    {
        using var http = Settings.Http();
        var listed = await http.GetFromJsonAsync<JsonElement>($"api/management/mail/{address}/messages");
        var messages = new List<JsonElement>();
        foreach (var summary in listed.EnumerateArray())
        {
            messages.Add(await http.GetFromJsonAsync<JsonElement>(
                $"api/management/mail/{address}/messages/{summary.GetProperty("id").GetInt64()}"));
        }
        return messages;
    }
}
