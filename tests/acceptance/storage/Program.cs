using System.Diagnostics;
using System.Net.Http.Json;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Storage;
using Azure.Storage.Queues;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return;
}

var tests = new Dictionary<string, Action>
{
    ["invalid-name"] = test_invalid_name,
    ["create-and-list"] = test_create_and_list,
    ["receive-visibility"] = test_receive_visibility,
    ["peek-and-batch"] = test_peek_and_batch,
    ["update-and-delete"] = test_update_and_delete,
    ["stale-after-update"] = test_stale_after_update,
    ["stale-after-receive"] = test_stale_after_receive,
    ["update-with-stale-receipt"] = test_update_with_stale_receipt,
    ["message-expiration"] = test_message_expiration,
    ["message-never-expires"] = test_message_never_expires,
    ["metadata-and-cleanup"] = test_metadata_and_cleanup,
    ["missing-queue"] = test_missing_queue,
    ["wrong-key"] = test_wrong_key,
};
// The cases an Azure run skips, each with its reason. Every other case must get the same answer from Azure.
var skippedOnAzure = new Dictionary<string, string>
{
    ["message-never-expires"] = "The case moves the service clock 30 days ahead, and Azure's clock can't be moved.",
};
if (args is [("--results" or "--lifecycle-results"), var results])
{
    var endpoint = new Uri(Setting("QUEUE_ENDPOINT"));
    Responses.Endpoint = endpoint;
    var started = AzureKey() == null ? (DateTimeOffset?)null : WaitForAccount();
    var selected = args[0] == "--lifecycle-results"
        ? new Dictionary<string, Action> { ["queue-recreate-isolation"] = test_queue_recreate_isolation }
        : tests;
    var cases = selected.Select(test =>
    {
        Responses.Clear();
        if (started != null && skippedOnAzure.TryGetValue(test.Key, out var reason))
            return Result(test.Key, "skipped", reason);
        try
        {
            test.Value();
            return Result(test.Key, "passed", "The released Queue client matched the expected result.");
        }
        catch (RequestFailedException error)
        {
            var detail = error.Status == 0
                ? "The SDK received no HTTP response."
                : $"Unexpected SDK status {error.Status}, code {error.ErrorCode}.";
            return Result(test.Key, "failed", detail);
        }
        catch (ScenarioFailure error)
        {
            return Result(test.Key, "failed", error.Message);
        }
        catch (Exception error)
        {
            return Result(test.Key, "failed", error.GetType().Name);
        }
    }).ToArray();
    // What the exchanges hold of this run, which the reader replaces with each name.
    var replacements = new Dictionary<string, string>
    {
        ["{endpoint}"] = endpoint.ToString().TrimEnd('/'),
        ["{account}"] = Account(endpoint),
    };
    object report = started == null
        ? new { replacements, cases }
        : new
        {
            started,
            replacements,
            versions = new[] { "Azure.Storage.Queues", "Azure.Storage.Common" }.ToDictionary(name => name, Version),
            cases,
        };
    File.WriteAllText(results, JsonSerializer.Serialize(report));
    return;
}
tests.Single(test => TestName(test.Key) == args.Single()).Value();

static string TestName(string id) => "test_" + id.Replace('-', '_');
static Case Result(string id, string outcome, string detail)
{
    var tests = new[] { $"tests/acceptance/storage/Program.cs::{TestName(id)}" };
    return AzureKey() == null
        ? new Case(id, outcome, detail, tests, exchanges: Responses.Exchanges.ToArray())
        : new Case(id, outcome, detail, tests, Responses.Seen.ToArray(), Responses.Exchanges.ToArray());
}

// The account's name. Azure Double's address is path-style, and Azure's has the name in the host.
static string Account(Uri endpoint) =>
    AzureKey() == null ? endpoint.AbsolutePath.Trim('/') : endpoint.Host.Split('.')[0];

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static string Setting(string name) =>
    Environment.GetEnvironmentVariable(name) ?? throw new InvalidOperationException($"Set {name}.");

// The key of the temporary Azure account that an Azure run tests, or null in a run against Azure Double.
static string? AzureKey() => Environment.GetEnvironmentVariable("QUEUE_AZURE_KEY");

static QueueServiceClient Service(string? key = null) =>
    AzureKey() is { } azureKey ? AzureService(key ?? azureKey, new Responses()) : LocalService(key);

// Only the account's address and key differ from LocalService. The policy reads each response's status and
// error code for the report and changes nothing.
static QueueServiceClient AzureService(string key, HttpPipelinePolicy? policy = null)
{
    var endpoint = new Uri(Setting("QUEUE_ENDPOINT"));
    const string suffix = ".queue.core.windows.net";
    Check(endpoint.Scheme == "https" && endpoint.IsDefaultPort && endpoint.AbsolutePath == "/" &&
        endpoint.Host.EndsWith(suffix, StringComparison.Ordinal), "Use an Azure Queue Storage endpoint.");
    var options = new QueueClientOptions();
    options.Retry.MaxRetries = 0;
    if (policy != null) options.AddPolicy(policy, HttpPipelinePosition.PerRetry);
    return new QueueServiceClient(
        $"DefaultEndpointsProtocol=https;AccountName={endpoint.Host[..^suffix.Length]};AccountKey={key};QueueEndpoint={endpoint}",
        options);
}

// A new account's host name and key take a while to work everywhere. Returns Azure's time of the first answer.
static DateTimeOffset WaitForAccount()
{
    var waited = Stopwatch.StartNew();
    while (true)
    {
        try
        {
            return AzureClock.Read(AzureService(AzureKey()!));
        }
        catch (RequestFailedException error) when (waited.Elapsed < TimeSpan.FromMinutes(5))
        {
            Console.Error.WriteLine($"Waiting for the new account: status {error.Status} {error.ErrorCode}");
            Thread.Sleep(TimeSpan.FromSeconds(5));
        }
    }
}

static QueueServiceClient LocalService(string? key)
{
    var endpoint = new Uri(Setting("QUEUE_ENDPOINT"));
    Check(endpoint.Scheme == "http" && endpoint.Host == "127.0.0.1", "Use an IPv4 loopback endpoint.");
    var account = endpoint.AbsolutePath.Trim('/');
    Check(account.Length > 0 && !account.Contains('/'), "Use a path-style endpoint with the account path.");
    var options = new QueueClientOptions();
    options.Retry.MaxRetries = 0;
    options.AddPolicy(new Responses(), HttpPipelinePosition.PerRetry);
    key ??= AccountKey(account);
    return new QueueServiceClient(
        $"DefaultEndpointsProtocol=http;AccountName={account};AccountKey={key};QueueEndpoint={endpoint}",
        options);
}

// Creates the account through Azure Resource Manager and returns its first key. These are test setup
// requests, not a released client: HttpClient asks the authority for a token and calls Resource Manager,
// verifying both against the installation root. The application and its secret are the synthetic ones
// tenant.json seeds.
static string AccountKey(string account)
{
    if (Keys.ByAccount.TryGetValue(account, out var cached)) return cached;
    using var http = ArmClient();
    var group = "subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourcegroups/queue-acceptance";
    var key = CreateAccount(http, group, account).Single(item => item.Name == "key1").Value;
    Check(!string.IsNullOrEmpty(key), "Read the storage account's key1.");
    return Keys.ByAccount[account] = key!;
}

static HttpClient ArmClient()
{
    var authority = Local("QUEUE_AUTHORITY", "https://localhost:7402/");
    var http = new HttpClient(new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false })
    {
        BaseAddress = Local("QUEUE_RESOURCE_MANAGER", "https://localhost:7401/"),
        Timeout = TimeSpan.FromSeconds(30),
    };
    var token = Setup(http, HttpMethod.Post,
        new Uri(authority, "11111111-1111-4111-8111-111111111111/oauth2/v2.0/token"),
        new FormUrlEncodedContent(new Dictionary<string, string>
        {
            ["grant_type"] = "client_credentials",
            ["client_id"] = "22222222-2222-4222-8222-222222222222",
            ["client_secret"] = "synthetic-client-secret",
            ["scope"] = "https://management.azure.com/.default",
        })).GetProperty("access_token").GetString();
    http.DefaultRequestHeaders.Authorization = new("Bearer", token);
    return http;
}

static (string Name, string Value)[] CreateAccount(HttpClient http, string group, string account)
{
    Setup(http, HttpMethod.Put, new Uri(http.BaseAddress!, $"{group}?api-version=2024-11-01"),
        JsonContent.Create(new { location = "westus" }));
    var resource = $"{group}/providers/Microsoft.Storage/storageAccounts/{account}";
    Setup(http, HttpMethod.Put, new Uri(http.BaseAddress!, $"{resource}?api-version=2026-09-01"),
        JsonContent.Create(new { sku = new { name = "Standard_LRS" }, kind = "StorageV2", location = "westus" }));
    return Setup(http, HttpMethod.Post, new Uri(http.BaseAddress!, $"{resource}/listKeys?api-version=2026-09-01"))
        .GetProperty("keys").EnumerateArray()
        .Select(item => (item.GetProperty("keyName").GetString()!, item.GetProperty("value").GetString()!))
        .ToArray();
}

static JsonElement Setup(HttpClient http, HttpMethod method, Uri uri, HttpContent? content = null)
{
    using var request = new HttpRequestMessage(method, uri) { Content = content };
    using var response = http.SendAsync(request).GetAwaiter().GetResult();
    Check(response.IsSuccessStatusCode,
        $"Setup: {method} {uri.AbsolutePath} answered {(int)response.StatusCode}.");
    return response.Content.ReadFromJsonAsync<JsonElement>().GetAwaiter().GetResult();
}

static Uri Local(string setting, string fallback)
{
    var endpoint = new Uri(Environment.GetEnvironmentVariable(setting) ?? fallback);
    Check(endpoint.Scheme == "https" && endpoint.IsLoopback, $"Use an HTTPS loopback URL in {setting}.");
    return endpoint;
}

static Uri Portal()
{
    var portal = new Uri(Environment.GetEnvironmentVariable("QUEUE_PORTAL") ?? "http://127.0.0.1:7400/");
    Check(portal.Scheme == "http" && portal.Host == "127.0.0.1", "Use an IPv4 loopback portal URL.");
    return portal;
}

static QueueClient Fresh(string name)
{
    var queue = Service().GetQueueClient(name);
    Check(queue.Create().Status == 201, "Create the fixture queue.");
    return queue;
}

static void Check(bool success, string detail)
{
    if (!success) throw new ScenarioFailure(detail);
}

static void Reject(Action action, int status, string? code = null)
{
    try { action(); }
    catch (RequestFailedException error) when (error.Status == status && (code == null || error.ErrorCode == code))
    {
        return;
    }
    throw new ScenarioFailure("The SDK did not reject the request.");
}

static IServiceClock Clock() => AzureKey() is { } key
    ? new AzureClock(AzureService(key))
    : new ServiceClock(new Uri(Portal(), "/api/management/time"));

static void test_create_and_list()
{
    var service = Service();
    var queue = service.GetQueueClient("work-ready");
    var metadata = new Dictionary<string, string> { ["stage"] = "ready" };
    Check(queue.CreateIfNotExists(metadata).Status == 201, "First create.");
    Check(queue.CreateIfNotExists(metadata) == null, "Identical repeat.");
    var other = service.GetQueueClient("other-ready");
    Check(other.Create().Status == 201, "Create a queue outside the prefix.");
    Check(service.GetQueues(prefix: "work-").Select(item => item.Name).SequenceEqual(["work-ready"]),
        "Enumerate only matching queues.");
}

static void test_queue_recreate_isolation()
{
    const string target = "lifecyclequeuetarget";
    const string control = "lifecyclequeuecontrol";
    const string group = "subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourcegroups/queue-lifecycle";
    using var arm = ArmClient();
    var oldKeys = CreateAccount(arm, group, target);
    Check(oldKeys.Length == 2, "Read both original account keys.");

    QueueClient Queue(string account, string key, bool create)
    {
        var options = new QueueClientOptions();
        options.Retry.MaxRetries = 0;
        var endpoint = new Uri(new Uri(Setting("QUEUE_ENDPOINT")), $"/{account}/lifecycle");
        var queue = new QueueClient(endpoint, new StorageSharedKeyCredential(account, key), options);
        if (create) Check(queue.Create().Status == 201, "Create the lifecycle queue.");
        return queue;
    }

    var original = Queue(target, oldKeys[0].Value, true);
    var unrelated = Queue(control, CreateAccount(arm, group, control)[0].Value, true);
    original.SendMessage("target");
    unrelated.SendMessage("control");
    Check(original.PeekMessages(1).Value.Single().MessageText == "target", "Read the original target message.");
    Check(unrelated.PeekMessages(1).Value.Single().MessageText == "control", "Read the original control message.");

    var updated = Setup(arm, HttpMethod.Put,
        new Uri(arm.BaseAddress!, $"{group}/providers/Microsoft.Storage/storageAccounts/{target}?api-version=2026-09-01"),
        JsonContent.Create(new { sku = new { name = "Standard_LRS" }, kind = "StorageV2", location = "westus",
            tags = new { marker = "updated" } }));
    Check(updated.GetProperty("tags").GetProperty("marker").GetString() == "updated",
        "Repeat PUT changed the target tags.");
    Check(original.PeekMessages(1).Value.Single().MessageText == "target",
        "The original client reads the target message after repeat PUT.");
    Check(unrelated.PeekMessages(1).Value.Single().MessageText == "control",
        "Repeat PUT preserved the unrelated message.");

    using var deleted = arm.DeleteAsync($"{group}/providers/Microsoft.Storage/storageAccounts/{target}?api-version=2026-09-01")
        .GetAwaiter().GetResult();
    Check((int)deleted.StatusCode == 200, "Delete the target account.");
    var replacement = Queue(target, CreateAccount(arm, group, target)[0].Value, true);
    foreach (var key in oldKeys)
        Reject(() => Queue(target, key.Value, false).PeekMessages(1), 403, "AuthenticationFailed");
    Check(replacement.PeekMessages(1).Value.Length == 0, "The new queue retained an old message.");
    Check(unrelated.PeekMessages(1).Value.Single().MessageText == "control", "The control message changed.");
}

static void test_receive_visibility()
{
    var queue = Fresh("receive-visibility");
    using var clock = Clock();
    var stoppedAt = clock.Stop();
    var sent = queue.SendMessage("work-ready");
    Check(sent.GetRawResponse().Status == 201 && sent.Value.MessageId.Length > 0, "Send receipt.");
    var received = queue.ReceiveMessages(1, TimeSpan.FromSeconds(30));
    var first = received.Value.Single();
    Check(received.GetRawResponse().Status == 200 && first.MessageId == sent.Value.MessageId &&
        first.MessageText == "work-ready" && first.DequeueCount == 1 &&
        !string.IsNullOrEmpty(first.PopReceipt) && first.NextVisibleOn > stoppedAt, "First receive.");
    var early = queue.ReceiveMessages(1);
    Check(early.GetRawResponse().Status == 200 && early.Value.Length == 0, "Hidden message.");
    clock.AdvancePast(first.NextVisibleOn!.Value);
    var late = queue.ReceiveMessages(1);
    var second = late.Value.Single();
    Check(late.GetRawResponse().Status == 200 && second.MessageId == first.MessageId &&
        second.MessageText == first.MessageText && second.DequeueCount == 2 &&
        !string.IsNullOrEmpty(second.PopReceipt) && second.PopReceipt != first.PopReceipt,
        "Visible again with a rotated receipt.");
}

static void test_peek_and_batch()
{
    var queue = Fresh("peek-and-batch");
    var texts = Enumerable.Range(1, 32).Select(number => $"work-{number:00}").ToArray();
    var sent = texts.Select(text => (queue.SendMessage(text).Value.MessageId, text)).ToHashSet();
    for (var pass = 0; pass < 2; pass++)
    {
        var peeked = queue.PeekMessages(32).Value;
        Check(peeked.Length == 32 && sent.SetEquals(peeked.Select(message => (message.MessageId, message.MessageText))) &&
            peeked.All(message => message.DequeueCount == 0), "Peek does not dequeue.");
    }
    var received = queue.ReceiveMessages(32, TimeSpan.FromSeconds(30)).Value;
    Check(received.Length == 32 && sent.SetEquals(received.Select(message => (message.MessageId, message.MessageText))) &&
        received.All(message => message.DequeueCount == 1), "Receive the full batch.");
}

static void test_update_and_delete()
{
    var queue = Fresh("update-and-delete");
    using var clock = Clock();
    var stoppedAt = clock.Stop();
    queue.SendMessage("work-ready");
    var message = queue.ReceiveMessages(1).Value.Single();
    var update = queue.UpdateMessage(message.MessageId, message.PopReceipt, "work-done", TimeSpan.FromSeconds(30));
    Check(update.GetRawResponse().Status == 204 && !string.IsNullOrEmpty(update.Value.PopReceipt) &&
        update.Value.PopReceipt != message.PopReceipt &&
        update.Value.NextVisibleOn > stoppedAt, "Update rotates the receipt and sets visibility.");
    Check(queue.PeekMessages(1).Value.Length == 0, "Updated message is hidden.");
    clock.AdvancePast(update.Value.NextVisibleOn);
    var peeked = queue.PeekMessages(1).Value.Single();
    Check(peeked.MessageId == message.MessageId && peeked.MessageText == "work-done", "Updated message reappears.");
    Check(queue.DeleteMessage(message.MessageId, update.Value.PopReceipt).Status == 204, "Delete with current receipt.");
    Check(queue.PeekMessages(1).Value.Length == 0, "Deleted message is absent.");
}

// A real Azure storage account answers a stale receipt with 404 MessageNotFound. Azurite 3.38.0 answers
// 400 PopReceiptMismatch: https://github.com/Azure/Azurite/issues/2955
static void Stale(Action action) => Reject(action, 404, "MessageNotFound");

static void test_stale_after_update()
{
    using var clock = Clock();
    clock.Stop();
    var queue = Fresh("stale-after-update");
    queue.SendMessage("work-ready");
    var message = queue.ReceiveMessages(1, TimeSpan.FromSeconds(30)).Value.Single();
    var update = queue.UpdateMessage(message.MessageId, message.PopReceipt, "work-ready", TimeSpan.FromSeconds(30));
    Stale(() => queue.DeleteMessage(message.MessageId, message.PopReceipt));
    Check(queue.DeleteMessage(message.MessageId, update.Value.PopReceipt).Status == 204, "Delete with current receipt.");
}

static void test_stale_after_receive()
{
    using var clock = Clock();
    clock.Stop();
    var queue = Fresh("stale-after-receive");
    queue.SendMessage("work-ready");
    var first = queue.ReceiveMessages(1, TimeSpan.FromSeconds(5)).Value.Single();
    clock.AdvancePast(first.NextVisibleOn!.Value);
    var second = queue.ReceiveMessages(1, TimeSpan.FromSeconds(30)).Value.Single();
    Stale(() => queue.DeleteMessage(first.MessageId, first.PopReceipt));
    Check(queue.DeleteMessage(second.MessageId, second.PopReceipt).Status == 204, "Delete with current receipt.");
}

static void test_update_with_stale_receipt()
{
    using var clock = Clock();
    clock.Stop();
    // The first fixture's receipt is replaced by an update.
    var updated = Fresh("stale-update-updated");
    updated.SendMessage("work-ready");
    var message = updated.ReceiveMessages(1, TimeSpan.FromSeconds(5)).Value.Single();
    var current = updated.UpdateMessage(message.MessageId, message.PopReceipt, "work-ready", TimeSpan.FromSeconds(5)).Value;
    Refused(updated, message.MessageId, message.PopReceipt, current.PopReceipt, current.NextVisibleOn, clock.AdvancePast);

    // The second fixture's receipt is replaced by another receive.
    var received = Fresh("stale-update-received");
    received.SendMessage("work-ready");
    var first = received.ReceiveMessages(1, TimeSpan.FromSeconds(5)).Value.Single();
    clock.AdvancePast(first.NextVisibleOn!.Value);
    var second = received.ReceiveMessages(1, TimeSpan.FromSeconds(5)).Value.Single();
    Refused(received, first.MessageId, first.PopReceipt, second.PopReceipt, second.NextVisibleOn!.Value, clock.AdvancePast);
}

static void Refused(QueueClient queue, string id, string stale, string current, DateTimeOffset visible,
    Action<DateTimeOffset> waitPast)
{
    Stale(() => queue.UpdateMessage(id, stale, "work-done", TimeSpan.FromSeconds(60)));
    waitPast(visible);
    var peeked = queue.PeekMessages(1).Value.Single();
    Check(peeked.MessageId == id && peeked.MessageText == "work-ready",
        "A refused update changes neither the text nor the visibility.");
    Check(queue.UpdateMessage(id, current, "work-done", TimeSpan.Zero).GetRawResponse().Status == 204,
        "Update with current receipt.");
}

static void test_message_expiration()
{
    var queue = Fresh("message-expiration");
    using var clock = Clock();
    var stoppedAt = clock.Stop();
    var sent = queue.SendMessage("short-lived", TimeSpan.Zero, TimeSpan.FromSeconds(30)).Value;
    var early = queue.PeekMessages(1).Value.Single();
    Check(sent.ExpirationTime > stoppedAt && early.MessageId == sent.MessageId &&
        early.MessageText == "short-lived", "Message exists before expiration.");
    clock.AdvancePast(sent.ExpirationTime);
    var peek = queue.PeekMessages(1);
    var receive = queue.ReceiveMessages(1);
    Check(peek.GetRawResponse().Status == 200 && peek.Value.Length == 0 &&
        receive.GetRawResponse().Status == 200 && receive.Value.Length == 0, "Expired work never returns.");
}

// A time-to-live of -1 seconds is sent as messagettl=-1. A real Azure storage account reports the
// expiration of such a message as the last second of the year 9999.
static void test_message_never_expires()
{
    var queue = Fresh("message-never-expires");
    using var clock = Clock();
    var stoppedAt = clock.Stop();
    var never = new DateTimeOffset(9999, 12, 31, 23, 59, 59, TimeSpan.Zero);
    var sent = queue.SendMessage("kept", timeToLive: TimeSpan.FromSeconds(-1));
    Check(sent.GetRawResponse().Status == 201 && sent.Value.ExpirationTime == never,
        "Send a message that never expires.");
    // Past the default time-to-live of seven days.
    clock.AdvancePast(stoppedAt.AddDays(30));
    var peek = queue.PeekMessages(1);
    var message = peek.Value.Single();
    Check(peek.GetRawResponse().Status == 200 && message.MessageId == sent.Value.MessageId &&
        message.MessageText == "kept" && message.ExpiresOn == never, "The message remains, with the same expiration.");
}

static void test_metadata_and_cleanup()
{
    var queue = Service().GetQueueClient("metadata-and-cleanup");
    Check(queue.Create(new Dictionary<string, string> { ["stage"] = "ready" }).Status == 201, "Create with metadata.");
    queue.SendMessage("work-ready");
    Check(queue.SetMetadata(new Dictionary<string, string> { ["owner"] = "worker" }).Status == 204, "Replace metadata.");
    var properties = queue.GetProperties();
    Check(properties.GetRawResponse().Status == 200 && properties.Value.Metadata.Count == 1 &&
        properties.Value.Metadata["owner"] == "worker" && properties.Value.ApproximateMessagesCount >= 1,
        "Read replacement metadata and message count.");
    Check(queue.ClearMessages().Status == 204 && queue.PeekMessages(1).Value.Length == 0, "Clear all messages.");
    properties = queue.GetProperties();
    Check(properties.GetRawResponse().Status == 200 && properties.Value.Metadata.Count == 1 &&
        properties.Value.Metadata["owner"] == "worker", "Clear preserves the queue and its metadata.");
    Check(queue.Delete().Status == 204, "Delete queue.");
    Reject(() => queue.GetProperties(), 404, "QueueNotFound");
}

static void test_missing_queue() =>
    Reject(() => Service().GetQueueClient("work-missing").GetProperties(), 404, "QueueNotFound");

static void test_invalid_name() => Reject(() => Service().GetQueueClient("ab").Create(), 400);

static void test_wrong_key()
{
    var correctKey = AzureKey() ?? AccountKey(new Uri(Setting("QUEUE_ENDPOINT")).AbsolutePath.Trim('/'));
    string wrongKey;
    do
    {
        wrongKey = Convert.ToBase64String(System.Security.Cryptography.RandomNumberGenerator.GetBytes(32));
    } while (wrongKey == correctKey);
    Reject(() => Service(key: wrongKey).GetQueues().ToArray(), 403, "AuthenticationFailed");
}

sealed class ScenarioFailure(string message) : Exception(message);

static class Keys
{
    public static readonly Dictionary<string, string> ByAccount = [];
}

// One case's result, with its exchanges. A run against Azure also reports the responses.
#pragma warning disable IDE1006
sealed record Case(
    string id, string outcome, string detail, string[] tests,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string[]? responses = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] JsonObject[]? exchanges = null);
#pragma warning restore IDE1006

interface IServiceClock : IDisposable
{
    // Stops the clock where the service allows it, and returns the service's time.
    DateTimeOffset Stop();

    // Returns once the service's time is past the deadline.
    void AdvancePast(DateTimeOffset deadline);
}

// Azure's clock runs on, so the cases wait for each deadline. Every deadline they use is 30 seconds away or less.
sealed class AzureClock(QueueServiceClient service) : IServiceClock
{
    static readonly TimeSpan Limit = TimeSpan.FromMinutes(2);

    public static DateTimeOffset Read(QueueServiceClient service) =>
        service.GetProperties().GetRawResponse().Headers.Date
            ?? throw new ScenarioFailure("Azure's response has no Date header.");

    public DateTimeOffset Stop() => Read(service);

    public void AdvancePast(DateTimeOffset deadline)
    {
        var waited = Stopwatch.StartNew();
        while (Read(service) <= deadline.AddSeconds(1))
        {
            if (waited.Elapsed > Limit)
                throw new ScenarioFailure($"Azure's clock didn't pass the deadline in {Limit.TotalMinutes} minutes.");
            Thread.Sleep(TimeSpan.FromSeconds(1));
        }
    }

    public void Dispose()
    {
    }
}

sealed class ServiceClock(Uri endpoint) : IServiceClock
{
    readonly HttpClient http = new(new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false })
        { Timeout = TimeSpan.FromSeconds(10) };
    bool stopped;

    public DateTimeOffset Stop()
    {
        using var response = Change(HttpMethod.Post, endpoint + "/stop", new { }, "stop");
        stopped = true;
        return ReadStopped(response);
    }

    public void AdvancePast(DateTimeOffset deadline)
    {
        var instant = deadline.AddSeconds(1).UtcDateTime;
        using var response = Change(HttpMethod.Put, endpoint.AbsoluteUri, new { instant }, "set");
        if (ReadStopped(response) != instant)
            throw new ScenarioFailure("The service clock did not reach the requested instant.");
    }

    public void Dispose()
    {
        try
        {
            if (stopped)
            {
                using var response = Change(HttpMethod.Post, endpoint + "/synchronize", new { }, "synchronize");
            }
        }
        finally
        {
            http.Dispose();
        }
    }

    static DateTimeOffset ReadStopped(HttpResponseMessage response)
    {
        var reading = response.Content.ReadFromJsonAsync<Reading>().GetAwaiter().GetResult();
        if (reading?.Mode != "overriddenStopped")
            throw new ScenarioFailure("The service clock is not stopped.");
        return reading.Instant;
    }

    HttpResponseMessage Change(HttpMethod method, string uri, object body, string action)
    {
        using var request = new HttpRequestMessage(method, uri) { Content = JsonContent.Create(body) };
        var response = http.SendAsync(request).GetAwaiter().GetResult();
        if (response.IsSuccessStatusCode)
            return response;
        var status = (int)response.StatusCode;
        response.Dispose();
        throw new ScenarioFailure($"The service clock could not {action}: HTTP {status}.");
    }

    sealed record Reading(DateTimeOffset Instant, string Mode);
}
