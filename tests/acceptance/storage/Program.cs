using System.Net.Http.Json;
using System.Reflection;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.ResourceManager;
using Azure.ResourceManager.Resources;
using Azure.ResourceManager.Storage;
using Azure.ResourceManager.Storage.Models;
using Azure.Storage.Queues;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1))
    {
        var version = Assembly.Load(name).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!;
        Console.WriteLine(version.InformationalVersion.Split('+')[0]);
    }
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
    ["metadata-and-cleanup"] = test_metadata_and_cleanup,
    ["missing-queue"] = test_missing_queue,
    ["wrong-key"] = test_wrong_key,
};
if (args is ["--results", var results])
{
    var cases = tests.Select(test =>
    {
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
    File.WriteAllText(results, System.Text.Json.JsonSerializer.Serialize(new { cases }));
    return;
}
tests.Single(test => TestName(test.Key) == args.Single()).Value();

static string TestName(string id) => "test_" + id.Replace('-', '_');
static object Result(string id, string outcome, string detail) =>
    new { id, outcome, detail, tests = new[] { $"tests/acceptance/storage/Program.cs::{TestName(id)}" } };

static string Setting(string name) =>
    Environment.GetEnvironmentVariable(name) ?? throw new InvalidOperationException($"Set {name}.");

static QueueServiceClient Service(string endpointSetting = "QUEUE_ENDPOINT", string? key = null)
{
    var endpoint = new Uri(Setting(endpointSetting));
    Check(endpoint.Scheme == "http" && endpoint.Host == "127.0.0.1", "Use an IPv4 loopback endpoint.");
    var account = endpoint.AbsolutePath.Trim('/');
    Check(account.Length > 0 && !account.Contains('/'), "Use a path-style endpoint with the account path.");
    var options = new QueueClientOptions();
    options.Retry.MaxRetries = 0;
    key ??= endpointSetting == "AZURITE_QUEUE_ENDPOINT" ? AzuriteKey(account) : AccountKey(account);
    return new QueueServiceClient(
        $"DefaultEndpointsProtocol=http;AccountName={account};AccountKey={key};QueueEndpoint={endpoint}",
        options);
}

// Azurite serves only its documented development account and well-known key:
// https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azurite#well-known-storage-account-and-key
static string AzuriteKey(string account)
{
    Check(account == "devstoreaccount1", "Use Azurite's development account, devstoreaccount1.");
    return "Eby8vdM02xNOcqFlqUwJPLlmEtlCDXJ1OUzFT50uSRZ6IFsuFq2UVErCz4I6tq/K1SZFPTOtr/KBHBeksoGMGw==";
}

// Creates the account through Azure Resource Manager, as an application does in Azure, and returns its
// first key. The application and its secret are the synthetic ones tenant.json seeds.
static string AccountKey(string account)
{
    if (Keys.ByAccount.TryGetValue(account, out var cached)) return cached;
    var credential = new ClientSecretCredential("11111111-1111-4111-8111-111111111111",
        "22222222-2222-4222-8222-222222222222", "synthetic-client-secret",
        new ClientSecretCredentialOptions
        {
            AuthorityHost = Local("QUEUE_AUTHORITY", "https://localhost:7402/"),
            Transport = new HttpClientTransport(new HttpClient(new LoopbackOnly())),
        });
    var options = new ArmClientOptions
    {
        Environment = new ArmEnvironment(
            Local("QUEUE_RESOURCE_MANAGER", "https://localhost:7401/"), "https://management.azure.com/"),
    };
    options.Retry.MaxRetries = 0;
    options.SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01");
    const string subscription = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    var groups = new ArmClient(credential, subscription, options)
        .GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(subscription))
        .GetResourceGroups();
    var group = groups.CreateOrUpdate(WaitUntil.Completed, "queue-acceptance",
        new ResourceGroupData(AzureLocation.WestUS)).Value;
    var created = group.GetStorageAccounts().CreateOrUpdate(WaitUntil.Completed, account,
        new StorageAccountCreateOrUpdateContent(
            new StorageSku(StorageSkuName.StandardLrs), StorageKind.StorageV2, AzureLocation.WestUS)).Value;
    var key = created.GetKeys().FirstOrDefault(item => item.KeyName == "key1")?.Value;
    Check(!string.IsNullOrEmpty(key), "Read the storage account's key1.");
    return Keys.ByAccount[account] = key!;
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

static QueueClient Fresh(string name, string target = "QUEUE_ENDPOINT")
{
    var queue = Service(target).GetQueueClient(name);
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

static ServiceClock Clock() => new(new Uri(Portal(), "/api/management/time"));

static void test_create_and_list()
{
    foreach (var target in new[] { "QUEUE_ENDPOINT", "AZURITE_QUEUE_ENDPOINT" })
    {
        var service = Service(target);
        var queue = service.GetQueueClient("work-ready");
        var metadata = new Dictionary<string, string> { ["stage"] = "ready" };
        Check(queue.CreateIfNotExists(metadata).Status == 201, "First create.");
        Check(queue.CreateIfNotExists(metadata) == null, "Identical repeat.");
        var other = service.GetQueueClient("other-ready");
        Check(other.Create().Status == 201, "Create a queue outside the prefix.");
        Check(service.GetQueues(prefix: "work-").Select(item => item.Name).SequenceEqual(["work-ready"]),
            "Enumerate only matching queues.");
    }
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

// The stale receipt cases run against Azure Double and Azurite, so the two answers are compared.
static void EachTarget(Action<string, Action<DateTimeOffset>> scenario)
{
    using (var clock = Clock())
    {
        clock.Stop();
        scenario("QUEUE_ENDPOINT", clock.AdvancePast);
    }
    // Azurite has no service clock, so wait out its short visibility timeouts.
    scenario("AZURITE_QUEUE_ENDPOINT", deadline =>
    {
        var wait = deadline.AddSeconds(1) - DateTimeOffset.UtcNow;
        Check(wait < TimeSpan.FromSeconds(30), "The visibility deadline is near.");
        if (wait > TimeSpan.Zero) Thread.Sleep(wait);
    });
}

static void Mismatch(Action action) => Reject(action, 400, "PopReceiptMismatch");

static void test_stale_after_update() => EachTarget((target, _) =>
{
    var queue = Fresh("stale-after-update", target);
    queue.SendMessage("work-ready");
    var message = queue.ReceiveMessages(1, TimeSpan.FromSeconds(30)).Value.Single();
    var update = queue.UpdateMessage(message.MessageId, message.PopReceipt, "work-ready", TimeSpan.FromSeconds(30));
    Mismatch(() => queue.DeleteMessage(message.MessageId, message.PopReceipt));
    Check(queue.DeleteMessage(message.MessageId, update.Value.PopReceipt).Status == 204, "Delete with current receipt.");
});

static void test_stale_after_receive() => EachTarget((target, waitPast) =>
{
    var queue = Fresh("stale-after-receive", target);
    queue.SendMessage("work-ready");
    var first = queue.ReceiveMessages(1, TimeSpan.FromSeconds(5)).Value.Single();
    waitPast(first.NextVisibleOn!.Value);
    var second = queue.ReceiveMessages(1, TimeSpan.FromSeconds(30)).Value.Single();
    Mismatch(() => queue.DeleteMessage(first.MessageId, first.PopReceipt));
    Check(queue.DeleteMessage(second.MessageId, second.PopReceipt).Status == 204, "Delete with current receipt.");
});

static void test_update_with_stale_receipt() => EachTarget((target, waitPast) =>
{
    // The first fixture's receipt is replaced by an update.
    var updated = Fresh("stale-update-updated", target);
    updated.SendMessage("work-ready");
    var message = updated.ReceiveMessages(1, TimeSpan.FromSeconds(5)).Value.Single();
    var current = updated.UpdateMessage(message.MessageId, message.PopReceipt, "work-ready", TimeSpan.FromSeconds(5)).Value;
    Refused(updated, message.MessageId, message.PopReceipt, current.PopReceipt, current.NextVisibleOn, waitPast);

    // The second fixture's receipt is replaced by another receive.
    var received = Fresh("stale-update-received", target);
    received.SendMessage("work-ready");
    var first = received.ReceiveMessages(1, TimeSpan.FromSeconds(5)).Value.Single();
    waitPast(first.NextVisibleOn!.Value);
    var second = received.ReceiveMessages(1, TimeSpan.FromSeconds(5)).Value.Single();
    Refused(received, first.MessageId, first.PopReceipt, second.PopReceipt, second.NextVisibleOn!.Value, waitPast);
});

static void Refused(QueueClient queue, string id, string stale, string current, DateTimeOffset visible,
    Action<DateTimeOffset> waitPast)
{
    Mismatch(() => queue.UpdateMessage(id, stale, "work-done", TimeSpan.FromSeconds(60)));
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
    var correctKey = AccountKey(new Uri(Setting("QUEUE_ENDPOINT")).AbsolutePath.Trim('/'));
    string wrongKey;
    do
    {
        wrongKey = Convert.ToBase64String(System.Security.Cryptography.RandomNumberGenerator.GetBytes(32));
    } while (wrongKey == correctKey);
    Reject(() => Service(key: wrongKey).GetQueues().ToArray(), 403, "AuthenticationFailed");
}

sealed class ScenarioFailure(string message) : Exception(message);

// The identity library asks login.microsoftonline.com whether an unknown authority is genuine. This
// refuses that request on the machine. Authority validation stays enabled but can't complete, and
// sign-in continues, as it does with no network.
sealed class LoopbackOnly() : DelegatingHandler(new HttpClientHandler { AllowAutoRedirect = false })
{
    protected override HttpResponseMessage Send(HttpRequestMessage request, CancellationToken cancellation) =>
        base.Send(Local(request), cancellation);

    protected override Task<HttpResponseMessage> SendAsync(
        HttpRequestMessage request, CancellationToken cancellation) =>
        base.SendAsync(Local(request), cancellation);

    static HttpRequestMessage Local(HttpRequestMessage request) => request.RequestUri is { IsLoopback: true }
        ? request
        : throw new HttpRequestException($"The test sends nothing to {request.RequestUri?.Host}.");
}

static class Keys
{
    public static readonly Dictionary<string, string> ByAccount = [];
}

sealed class ServiceClock(Uri endpoint) : IDisposable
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
