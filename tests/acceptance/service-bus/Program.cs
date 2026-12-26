using System.Diagnostics;
using System.Reflection;
using System.Net.Http.Json;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Messaging.ServiceBus;
using Azure.Messaging.ServiceBus.Administration;
using Azure.ResourceManager;
using Azure.ResourceManager.Resources;
using Azure.ResourceManager.ServiceBus;
using Azure.ResourceManager.ServiceBus.Models;
using Microsoft.Azure.Amqp;
using Microsoft.Azure.Amqp.Encoding;
using Microsoft.Azure.Amqp.Framing;
using Microsoft.Azure.Amqp.Sasl;
using Microsoft.Azure.Amqp.Transport;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return 0;
}

var tests = new Dictionary<string, Func<Task>>
{
    ["provision-resource-group"] = test_provision_resource_group,
    ["namespace-create-long-running"] = test_namespace_create_long_running,
    ["authorization-rule-list-keys"] = test_authorization_rule_list_keys,
    ["queue-create"] = test_queue_create,
    ["queue-read-list-delete"] = test_queue_read_list_delete,
    ["send-receive-peek-lock"] = test_send_receive_peek_lock,
    ["complete-message"] = test_complete_message,
    ["lock-exclusive"] = test_lock_exclusive,
    ["lock-expiry"] = test_lock_expiry,
    ["queue-recreate"] = test_queue_recreate,
    ["entity-recreate-old-links"] = test_entity_recreate_old_links,
    ["send-missing-queue"] = test_send_missing_queue,
    ["wrong-key-refused"] = test_wrong_key_refused,
};
// The cases an Azure run skips, each with its reason. Every other case must get the same answer from Azure.
const string callsResourceManager =
    "The case calls Resource Manager, and the Azure run gives the driver only the connection string of a temporary namespace.";
var skippedOnAzure = new Dictionary<string, string>
{
    ["provision-resource-group"] = callsResourceManager,
    ["namespace-create-long-running"] = callsResourceManager,
    ["authorization-rule-list-keys"] = callsResourceManager,
    ["queue-create"] = callsResourceManager,
    ["queue-read-list-delete"] = callsResourceManager,
    ["entity-recreate-old-links"] =
        "Azure's rule is unresolved: in one run, the old links of a queue served a queue that was created again at once.",
};
if (args is ["--results", var results])
{
    var started = Fixture.AzureConnection == null ? (DateTimeOffset?)null : await Fixture.WaitForNamespace();
    var cases = await RunCases(tests, skippedOnAzure, onAzure: started != null);
    object report = started == null
        ? new { cases }
        : new
        {
            started,
            versions = new[] { "Azure.Messaging.ServiceBus" }.ToDictionary(name => name, Version),
            cases,
        };
    File.WriteAllText(results, JsonSerializer.Serialize(report));
    return 0;
}
// An unhandled exception leaves the process running in the driver image, so a failing test reports
// its exception and exits with status 1.
try
{
    if (args is ["--check-skips"]) await CheckSkips(tests.Keys, skippedOnAzure);
    else await tests.Single(test => TestName(test.Key) == args.Single()).Value();
}
catch (Exception error)
{
    Console.Error.WriteLine(error);
    return 1;
}
return 0;

// Runs every case, or on Azure every case that isn't in the skips, and returns the results.
static async Task<List<object>> RunCases(
    Dictionary<string, Func<Task>> tests, Dictionary<string, string> skips, bool onAzure)
{
    var cases = new List<object>();
    foreach (var test in tests)
    {
        Calls.Seen.Clear();
        if (onAzure && skips.TryGetValue(test.Key, out var reason))
        {
            cases.Add(Result(test.Key, "skipped", reason));
            continue;
        }
        try
        {
            await test.Value();
            cases.Add(Result(test.Key, "passed", "The released clients matched the expected result."));
        }
        catch (RequestFailedException error)
        {
            cases.Add(Result(test.Key, "failed", $"Unexpected Resource Manager status {error.Status}, code {error.ErrorCode}."));
        }
        catch (ServiceBusException error)
        {
            cases.Add(Result(test.Key, "failed", $"Unexpected ServiceBusException with reason {error.Reason}."));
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
    return cases;
}

// Checks, without a network, which cases RunCases runs. A stand-in that notes its call replaces each case.
static async Task CheckSkips(IEnumerable<string> ids, Dictionary<string, string> skips)
{
    var ran = new List<string>();
    var standIns = ids.ToDictionary(id => id, id => (Func<Task>)(() =>
    {
        ran.Add(id);
        return Task.CompletedTask;
    }));

    await RunCases(standIns, skips, onAzure: false);
    Check(ran.SequenceEqual(standIns.Keys), $"A local run ran only {string.Join(", ", ran)}.");

    ran.Clear();
    var results = JsonSerializer.SerializeToNode(await RunCases(standIns, skips, onAzure: true))!.AsArray();
    Check(ran.SequenceEqual(standIns.Keys.Except(skips.Keys)), $"An Azure run ran {string.Join(", ", ran)}.");
    Check(ran.Contains("queue-recreate"), "An Azure run left out queue-recreate.");
    Check(!ran.Contains("entity-recreate-old-links"), "An Azure run ran entity-recreate-old-links.");
    foreach (var (id, reason) in skips)
    {
        var result = results.Single(result => (string?)result!["id"] == id)!;
        Check((string?)result["outcome"] == "skipped" && (string?)result["detail"] == reason && reason != "",
            $"An Azure run reported {result.ToJsonString()}.");
    }
}

static string TestName(string id) => "test_" + id.Replace('-', '_');
static object Result(string id, string outcome, string detail)
{
    var tests = new[] { $"tests/acceptance/service-bus/Program.cs::{TestName(id)}" };
    return Fixture.AzureConnection == null
        ? new { id, outcome, detail, tests }
        : new { id, outcome, detail, tests, responses = Calls.Seen.ToArray() };
}

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static void Check(bool condition, string failure)
{
    if (!condition) throw new ScenarioFailure(failure);
}

static async Task test_provision_resource_group()
{
    var name = Fixture.Unique("sb-provision-");
    var group = (await (await Fixture.Subscription()).GetResourceGroups()
        .CreateOrUpdateAsync(WaitUntil.Completed, name, new ResourceGroupData(Fixture.Location))).Value;
    Check(group.Data.Name == name, $"The resource group is named {group.Data.Name}.");
    Check(group.Data.Location == Fixture.Location, $"The resource group is in {group.Data.Location}.");
}

static async Task test_namespace_create_long_running()
{
    var group = await Fixture.Group();
    var name = Fixture.Unique("sbcreate");
    Recorder.Seen.Clear();
    var data = new ServiceBusNamespaceData(Fixture.Location) { Sku = new ServiceBusSku(ServiceBusSkuName.Standard) };
    var created = (await group.GetServiceBusNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, name, data)).Value;
    var put = Recorder.Seen.FirstOrDefault(seen => seen.Method == "PUT" && seen.Path.EndsWith($"/namespaces/{name}"));
    Check(put != null, "The client sent no namespace PUT.");
    Check(put!.Status == 201, $"The namespace PUT answered {put.Status}.");
    var subscription = (await Fixture.Tenant()).Subscription;
    foreach (var header in new[] { put.AsyncOperation, put.Location })
        Check(header != null && new Uri(header).AbsolutePath.StartsWith(
                $"/subscriptions/{subscription}/providers/Microsoft.ServiceBus/locations/") &&
            header.Contains("/namespaceOperationResults/"),
            $"The PUT's operation header is {header ?? "missing"}.");
    var polls = Recorder.Seen.Where(seen => seen.Method == "GET" && seen.Path.Contains("/namespaceOperationResults/")).ToList();
    Check(polls.Count > 0, "The client never polled the operation.");
    // The last poll holds the operation's name and status, and no field of the namespace.
    var last = JsonNode.Parse(polls[^1].Body)!.AsObject();
    Check(last["status"]?.GetValue<string>() == "Succeeded", $"The last poll answered {polls[^1].Body}.");
    var operation = new Uri(put.AsyncOperation!).AbsolutePath.Split('/')[^1];
    Check(last["name"]?.GetValue<string>() == operation && last.Count == 2, $"The last poll answered {polls[^1].Body}.");
    Check(created.Data.Name == name, $"The namespace is named {created.Data.Name}.");
    Check(created.Data.Location == Fixture.Location, $"The namespace is in {created.Data.Location}.");
    Check(created.Data.Sku?.Name == ServiceBusSkuName.Standard, $"The namespace SKU is {created.Data.Sku?.Name}.");
    Check(created.Data.ProvisioningState == "Succeeded", $"The provisioning state is {created.Data.ProvisioningState}.");
    var read = (await group.GetServiceBusNamespaceAsync(name)).Value;
    Check(read.Data.Name == name && read.Data.ProvisioningState == "Succeeded",
        $"Namespaces_Get read {read.Data.Name} in state {read.Data.ProvisioningState}.");
    var get = Recorder.Seen.LastOrDefault(seen => seen.Method == "GET" && seen.Path.EndsWith($"/namespaces/{name}"));
    Check(get?.Status == 200, $"Namespaces_Get answered {get?.Status}.");
    // The PUT and Namespaces_Get each carry the namespace's generated read-only properties.
    foreach (var seen in new[] { put!, get! })
        CheckGeneratedProperties(seen, subscription, name);
    foreach (var returned in new[] { created.Data, read.Data })
    {
        Check(returned.CreatedOn is { Offset.Ticks: 0 } && returned.UpdatedOn is { Offset.Ticks: 0 },
            $"The namespace times are {returned.CreatedOn} and {returned.UpdatedOn}.");
        Check(!string.IsNullOrEmpty(returned.ServiceBusEndpoint), "The namespace has no serviceBusEndpoint.");
        Check(returned.MetricId?.StartsWith($"{subscription}:", StringComparison.OrdinalIgnoreCase) == true,
            $"The namespace's metricId is {returned.MetricId}.");
    }
}

// Checks that a namespace body holds createdAt and updatedAt as ISO 8601 UTC date-times, a metricId
// that starts with the subscription's GUID, and a serviceBusEndpoint.
static void CheckGeneratedProperties(Seen seen, string subscription, string name)
{
    var properties = JsonNode.Parse(seen.Body)?["properties"];
    foreach (var field in new[] { "createdAt", "updatedAt" })
    {
        var text = properties?[field]?.GetValue<string>();
        Check(text != null && text.EndsWith('Z') && DateTimeOffset.TryParse(text, out _),
            $"The {seen.Method} {seen.Path} body's {field} is {text ?? "missing"}.");
    }
    var metric = properties?["metricId"]?.GetValue<string>();
    Check(metric != null && Guid.TryParse(metric.Split(':')[0], out var guid) && guid.ToString() == subscription.ToLowerInvariant(),
        $"The {seen.Method} {seen.Path} body's metricId is {metric ?? "missing"}.");
    var endpoint = properties?["serviceBusEndpoint"]?.GetValue<string>();
    Check(!string.IsNullOrEmpty(endpoint), $"The {seen.Method} {seen.Path} body has no serviceBusEndpoint for {name}.");
}

static async Task test_authorization_rule_list_keys()
{
    var space = await Fixture.Namespace();
    var rule = (await space.GetServiceBusNamespaceAuthorizationRuleAsync("RootManageSharedAccessKey")).Value;
    Check(rule.Data.Name == "RootManageSharedAccessKey", $"The rule is named {rule.Data.Name}.");
    foreach (var right in new[] { ServiceBusAccessRight.Listen, ServiceBusAccessRight.Send, ServiceBusAccessRight.Manage })
        Check(rule.Data.Rights.Contains(right), $"The rule's rights lack {right}.");
    var keys = (await rule.GetKeysAsync()).Value;
    Check(keys.KeyName == "RootManageSharedAccessKey", $"The key name is {keys.KeyName}.");
    Check(!string.IsNullOrEmpty(keys.PrimaryKey) && !string.IsNullOrEmpty(keys.SecondaryKey), "A key is empty.");
    var parsed = ServiceBusConnectionStringProperties.Parse(keys.PrimaryConnectionString);
    Check(parsed.FullyQualifiedNamespace.StartsWith(space.Data.Name + ".", StringComparison.OrdinalIgnoreCase),
        $"The connection string's endpoint is {parsed.Endpoint}.");
    Check(parsed.SharedAccessKeyName == "RootManageSharedAccessKey", $"The key name is {parsed.SharedAccessKeyName}.");
    Check(parsed.SharedAccessKey == keys.PrimaryKey, "The connection string's key isn't the primary key.");
    var group = await Fixture.Group();
    var other = (await group.GetServiceBusNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, Fixture.Unique("sbother"),
        new ServiceBusNamespaceData(Fixture.Location) { Sku = new ServiceBusSku(ServiceBusSkuName.Standard) })).Value;
    var otherKeys = (await (await other.GetServiceBusNamespaceAuthorizationRuleAsync("RootManageSharedAccessKey")).Value.GetKeysAsync()).Value;
    Check(otherKeys.PrimaryKey != keys.PrimaryKey, "Two namespaces have the same primary key.");
}

static async Task test_queue_create()
{
    var space = await Fixture.Namespace();
    var name = Fixture.Unique("created-");
    Recorder.Seen.Clear();
    var queue = (await space.GetServiceBusQueues().CreateOrUpdateAsync(WaitUntil.Completed, name,
        new ServiceBusQueueData { LockDuration = TimeSpan.FromSeconds(30), MaxDeliveryCount = 10 })).Value;
    var puts = Recorder.Seen.Where(seen => seen.Method == "PUT" && seen.Path.EndsWith($"/queues/{name}")).ToList();
    Check(puts.Count == 1, $"The client sent {puts.Count} queue PUTs.");
    Check(puts[0].Status == 200, $"The queue PUT answered {puts[0].Status}.");
    Check(puts[0].AsyncOperation == null && puts[0].Location == null, "The queue PUT answered as a long-running operation.");
    Check(!Recorder.Seen.Any(seen => seen.Method == "GET" && seen.Path.Contains("/queues/")),
        "The client polled the queue create.");
    Check(queue.Data.Name == name, $"The queue is named {queue.Data.Name}.");
    Check(queue.Data.LockDuration == TimeSpan.FromSeconds(30), $"The lock duration is {queue.Data.LockDuration}.");
    Check(queue.Data.MaxDeliveryCount == 10, $"The maximum delivery count is {queue.Data.MaxDeliveryCount}.");
}

static async Task test_queue_read_list_delete()
{
    var space = await Fixture.Namespace();
    var queues = space.GetServiceBusQueues();
    var name = Fixture.Unique("listed-");
    await queues.CreateOrUpdateAsync(WaitUntil.Completed, name,
        new ServiceBusQueueData { LockDuration = TimeSpan.FromSeconds(30), MaxDeliveryCount = 10 });
    var read = (await queues.GetAsync(name)).Value;
    Check(read.Data.Name == name, $"The queue read is named {read.Data.Name}.");
    Check(read.Data.LockDuration == TimeSpan.FromSeconds(30), $"The lock duration read is {read.Data.LockDuration}.");
    Check(read.Data.MaxDeliveryCount == 10, $"The maximum delivery count read is {read.Data.MaxDeliveryCount}.");
    var listed = new List<string>();
    await foreach (var queue in queues.GetAllAsync()) listed.Add(queue.Data.Name);
    Check(listed.Contains(name), "The list doesn't include the queue.");
    await read.DeleteAsync(WaitUntil.Completed);
    listed.Clear();
    await foreach (var queue in queues.GetAllAsync()) listed.Add(queue.Data.Name);
    Check(!listed.Contains(name), "The list after the delete includes the queue.");
}

static async Task test_send_receive_peek_lock()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var message = new ServiceBusMessage(BinaryData.FromString("hello")) { MessageId = "message-1" };
    message.ApplicationProperties["kind"] = "work";
    await Calls.Record("send", sender.SendMessageAsync(message));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var received = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(10)));
    Check(received != null, "The receive returned no message.");
    Check(received!.Body.ToString() == "hello", $"The body is {received.Body}.");
    Check(received.MessageId == "message-1", $"The message ID is {received.MessageId}.");
    Check(received.ApplicationProperties.TryGetValue("kind", out var kind) && (kind as string) == "work",
        "The message lacks the application property kind = work.");
    Check(received.SequenceNumber > 0, $"The sequence number is {received.SequenceNumber}.");
    Check(received.DeliveryCount == 1, $"The delivery count is {received.DeliveryCount}.");
    Check(Guid.TryParse(received.LockToken, out var token) && token != Guid.Empty, $"The lock token is {received.LockToken}.");
    Check(received.LockedUntil > received.EnqueuedTime, "LockedUntil isn't later than EnqueuedTime.");
}

static async Task test_complete_message()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    var client = await Fixture.Client();
    var sender = client.CreateSender(queue);
    await Calls.Record("send", sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("hello")) { MessageId = "message-1" }));
    var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var received = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(10)));
    Check(received != null, "The first receive returned no message.");
    await Calls.Record("complete", receiver.CompleteMessageAsync(received!));
    var later = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(2)));
    Check(later == null, $"A later receive returned the message {later?.MessageId}.");
    await receiver.DisposeAsync();
    await sender.DisposeAsync();
    await client.DisposeAsync();
}

static async Task test_lock_exclusive()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var first = await Fixture.Client();
    await using var sender = first.CreateSender(queue);
    await Calls.Record("send", sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("hello")) { MessageId = "message-1" }));
    await using var holder = first.CreateReceiver(queue, Fixture.PeekLock());
    var held = await Calls.Record("receive", holder.ReceiveMessageAsync(TimeSpan.FromSeconds(10)));
    Check(held != null, "The first receive returned no message.");
    await using var second = await Fixture.Client();
    await using var other = second.CreateReceiver(queue, Fixture.PeekLock());
    var taken = await Calls.Record("receive", other.ReceiveMessageAsync(TimeSpan.FromSeconds(2)));
    Check(taken == null, $"A second receiver got the locked message {taken?.MessageId}.");
}

static async Task test_lock_expiry()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(5));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await Calls.Record("send", sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("hello")) { MessageId = "message-2" }));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var first = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(10)));
    Check(first != null, "The first receive returned no message.");
    Check(first!.DeliveryCount == 1, $"The first delivery count is {first.DeliveryCount}.");
    var wait = first.LockedUntil - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1);
    if (wait > TimeSpan.Zero) await Task.Delay(wait);
    try
    {
        await Calls.Record("complete", receiver.CompleteMessageAsync(first));
        throw new ScenarioFailure("CompleteMessageAsync succeeded after the lock expired.");
    }
    catch (ServiceBusException error)
    {
        Check(error.Reason == ServiceBusFailureReason.MessageLockLost, $"The complete failed with reason {error.Reason}.");
    }
    var again = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(10)));
    Check(again != null, "The next receive returned no message.");
    Check(again!.MessageId == "message-2", $"The next message ID is {again.MessageId}.");
    Check(again.SequenceNumber == first.SequenceNumber, $"The next sequence number is {again.SequenceNumber}.");
    Check(again.DeliveryCount == 2, $"The next delivery count is {again.DeliveryCount}.");
    Check(again.LockToken != first.LockToken, "The next delivery has the same lock token.");
}

static async Task test_queue_recreate()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using (var client = await Fixture.Client())
    await using (var sender = client.CreateSender(queue))
    await using (var receiver = client.CreateReceiver(queue, Fixture.PeekLock()))
    {
        await Calls.Record("send", sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("old")) { MessageId = "message-1" }));
        var received = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(10)));
        Check(received?.MessageId == "message-1", $"The first receive returned the message {received?.MessageId}.");
        await Calls.Record("complete", receiver.CompleteMessageAsync(received!));
        await Fixture.DeleteQueue(queue);
        await Task.Delay(TimeSpan.FromSeconds(1));
        // The client attaches a new link for a call after its link ended, so both calls end before a
        // queue of the same name exists again.
        await QueueNotFound("receive after the delete", Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(5))));
        await QueueNotFound("send after the delete",
            Calls.Record("send", sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("lost")) { MessageId = "message-2" })));
    }
    await Fixture.CreateQueue(queue, TimeSpan.FromSeconds(30));
    await using var next = await Fixture.Client();
    await using var nextSender = next.CreateSender(queue);
    await Calls.Record("send", nextSender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("new")) { MessageId = "message-3" }));
    await using var nextReceiver = next.CreateReceiver(queue, Fixture.PeekLock());
    var only = await Calls.Record("receive", nextReceiver.ReceiveMessageAsync(TimeSpan.FromSeconds(10)));
    Check(only?.MessageId == "message-3", $"The new queue returned the message {only?.MessageId}.");
    await Calls.Record("complete", nextReceiver.CompleteMessageAsync(only!));
    var later = await Calls.Record("receive", nextReceiver.ReceiveMessageAsync(TimeSpan.FromSeconds(2)));
    Check(later == null, $"The new queue also returned the message {later?.MessageId}.");
}

// ServiceBusClient opens a new link when one ends, so this case uses its AMQP library, which keeps to the links it opened.
// It checks Azure Double's own choice, because Azure's rule is unresolved. The product can notice the delete before the
// queue exists again, so a pass doesn't prove that it tells the two queues apart. The Rust test
// links_to_a_deleted_queue_dont_serve_a_new_queue_of_the_same_name proves that.
static async Task test_entity_recreate_old_links()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    var connectionString = await Fixture.ConnectionString();
    var properties = ServiceBusConnectionStringProperties.Parse(connectionString);
    await using var connection = await SignedInConnection.Open(properties.FullyQualifiedNamespace);
    await connection.SignIn(properties);
    var toQueue = await connection.Sender(queue);
    var fromQueue = await connection.Receiver(queue);
    var sent = await SignedInConnection.Send(toQueue, "before");
    Check(sent == "accepted", $"The send before the delete got {sent}.");
    var got = await fromQueue.Next(TimeSpan.FromSeconds(10));
    Check(got == "before", $"The receive before the delete returned {got ?? "nothing"}.");

    await Fixture.DeleteQueue(queue);
    await Fixture.CreateQueue(queue, TimeSpan.FromSeconds(30));
    var steps = new List<string> { "old link to the queue: " + await SignedInConnection.Send(toQueue, "old") };

    await using var client = new ServiceBusClient(connectionString, Fixture.ClientOptions());
    await using (var sender = client.CreateSender(queue))
        await sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("work")) { MessageId = "new" });
    // The old receiver still has credit, so it would get a message that its link can reach.
    steps.Add("old link from the queue: " + (await fromQueue.Next(TimeSpan.FromSeconds(2)) ?? "nothing"));
    await using (var receiver = client.CreateReceiver(queue, Fixture.PeekLock()))
    {
        var held = new List<string>();
        while (await receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(2)) is { } message)
        {
            held.Add(message.MessageId);
            await receiver.CompleteMessageAsync(message);
        }
        steps.Add("the queue has: " + string.Join(",", held));
    }
    foreach (var link in new AmqpLink[] { toQueue, fromQueue.Link! })
        steps.Add("an old link ended with: " + await SignedInConnection.End(link));
    const string Ended = "an old link ended with: amqp:not-found";
    var expected = new[]
    {
        "old link to the queue: amqp:not-found", "old link from the queue: nothing", "the queue has: new", Ended, Ended,
    };
    Check(steps.SequenceEqual(expected), $"The steps were: {string.Join(" | ", steps)}");
}

static async Task QueueNotFound(string call, Task task)
{
    try
    {
        await task;
        throw new ScenarioFailure($"The {call} succeeded.");
    }
    catch (ServiceBusException error)
    {
        Check(error.Reason == ServiceBusFailureReason.MessagingEntityNotFound, $"The {call} failed with reason {error.Reason}.");
    }
}

static async Task test_send_missing_queue()
{
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender("missing-queue");
    try
    {
        await Calls.Record("send", sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("hello"))));
        throw new ScenarioFailure("SendMessageAsync to a missing queue succeeded.");
    }
    catch (ServiceBusException error)
    {
        Check(error.Reason == ServiceBusFailureReason.MessagingEntityNotFound, $"The send failed with reason {error.Reason}.");
    }
    Check(!(await Fixture.QueueNames()).Contains("missing-queue"), "A queue named missing-queue appeared.");
}

static async Task test_wrong_key_refused()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    var wrong = Convert.ToBase64String(RandomNumberGenerator.GetBytes(32));
    var parsed = ServiceBusConnectionStringProperties.Parse(await Fixture.ConnectionString());
    var connection = $"Endpoint={parsed.Endpoint};SharedAccessKeyName={parsed.SharedAccessKeyName};SharedAccessKey={wrong}";
    await using (var refused = new ServiceBusClient(connection, Fixture.ClientOptions()))
    await using (var sender = refused.CreateSender(queue))
    {
        try
        {
            await Calls.Record("send", sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("hello")) { MessageId = "message-3" }));
            throw new ScenarioFailure("SendMessageAsync with the wrong key succeeded.");
        }
        catch (UnauthorizedAccessException)
        {
        }
    }
    await using var client = await Fixture.Client();
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var received = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(2)));
    Check(received == null, $"The refused message {received?.MessageId} was stored.");
}

// The synthetic tenant the driver signs in to, which it creates through the management API after
// the product starts: its tenant, application, client secret, and subscription are generated here.
sealed record SyntheticTenant(string Id, string Application, string Secret, string Subscription);

// The test's tenant, resource group, namespace, and connection string, created once. In a run against
// Azure the namespace already exists, and the service's own administration client creates the queues,
// because the driver gets no Azure sign-in.
static class Fixture
{
    // The connection string of the temporary Azure namespace that an Azure run tests, or null in a run
    // against Azure Double.
    public static readonly string? AzureConnection = Environment.GetEnvironmentVariable("SERVICE_BUS_AZURE_CONNECTION");
    public static readonly AzureLocation Location = AzureLocation.WestUS;
    static readonly string Portal = Environment.GetEnvironmentVariable("SERVICE_BUS_PORTAL") ?? "http://127.0.0.1:7400/";
    static readonly string Arm = Environment.GetEnvironmentVariable("SERVICE_BUS_RESOURCE_MANAGER") ?? "https://localhost:7401/";
    static readonly string Authority = Environment.GetEnvironmentVariable("SERVICE_BUS_AUTHORITY") ?? "https://localhost:7402/";
    public static readonly string Listener = Environment.GetEnvironmentVariable("SERVICE_BUS_ENDPOINT") ?? "amqps://service-bus.azure-double.localhost:5671";
    // The application ID of Azure Resource Manager, whose service principal names are the audience
    // of the token the driver requests.
    const string ResourceManagerApplication = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
    public static string Unique(string prefix) => prefix + Convert.ToHexString(RandomNumberGenerator.GetBytes(4)).ToLowerInvariant();
    static Task<SyntheticTenant>? tenant;
    static Task<SubscriptionResource>? subscription;
    static Task<ResourceGroupResource>? group;
    static Task<ServiceBusNamespaceResource>? space;
    static Task<string>? connection;

    public static Task<SyntheticTenant> Tenant() => tenant ??= CreateTenant();

    static async Task<SyntheticTenant> CreateTenant()
    {
        var created = new SyntheticTenant(Guid.NewGuid().ToString(), Guid.NewGuid().ToString(),
            Convert.ToBase64String(RandomNumberGenerator.GetBytes(30)), Guid.NewGuid().ToString());
        var document = new JsonObject
        {
            ["organization"] = new JsonObject { ["id"] = created.Id, ["displayName"] = "Synthetic Tenant" },
            ["subscriptions"] = new JsonArray(new JsonObject
            {
                ["subscriptionId"] = created.Subscription,
                ["displayName"] = "Synthetic Subscription",
            }),
            ["applications"] = new JsonArray(new JsonObject
            {
                ["id"] = Guid.NewGuid().ToString(),
                ["appId"] = created.Application,
                ["passwordCredentials"] = new JsonArray(new JsonObject
                {
                    ["keyId"] = Guid.NewGuid().ToString(),
                    ["secretText"] = created.Secret,
                    ["startDateTime"] = "2020-01-01T00:00:00Z",
                    ["endDateTime"] = "2099-01-01T00:00:00Z",
                }),
            }),
            ["servicePrincipals"] = new JsonArray(
                new JsonObject { ["id"] = Guid.NewGuid().ToString(), ["appId"] = created.Application },
                new JsonObject
                {
                    ["id"] = Guid.NewGuid().ToString(),
                    ["appId"] = ResourceManagerApplication,
                    ["servicePrincipalNames"] = new JsonArray(ResourceManagerApplication,
                        "https://management.azure.com/", "https://management.azure.com"),
                }),
        };
        using var http = new HttpClient();
        using var response = await http.PostAsJsonAsync(Portal + "api/management/tenants", new { document });
        var body = await response.Content.ReadAsStringAsync();
        if (!response.IsSuccessStatusCode)
            throw new ScenarioFailure($"The tenant import answered {(int)response.StatusCode}: {body}");
        return created;
    }

    public static Task<SubscriptionResource> Subscription() => subscription ??= CreateSubscription();

    static async Task<SubscriptionResource> CreateSubscription()
    {
        var created = await Tenant();
        var credential = new ClientSecretCredential(created.Id, created.Application, created.Secret,
            new ClientSecretCredentialOptions { AuthorityHost = new Uri(Authority), DisableInstanceDiscovery = true });
        var options = new ArmClientOptions { Environment = new ArmEnvironment(new Uri(Arm), "https://management.azure.com/") };
        // The Resource Manager double serves resource groups at 2024-11-01.
        options.SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01");
        options.AddPolicy(new Recorder(), HttpPipelinePosition.PerRetry);
        var arm = new ArmClient(credential, created.Subscription, options);
        return arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(created.Subscription));
    }

    public static Task<ResourceGroupResource> Group() => group ??= CreateGroup();

    static async Task<ResourceGroupResource> CreateGroup() =>
        (await (await Subscription()).GetResourceGroups().CreateOrUpdateAsync(WaitUntil.Completed, "sb-acceptance",
            new ResourceGroupData(Location))).Value;

    public static Task<ServiceBusNamespaceResource> Namespace() => space ??= CreateNamespace();

    static async Task<ServiceBusNamespaceResource> CreateNamespace() =>
        (await (await Group()).GetServiceBusNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, Fixture.Unique("sbacceptance"),
            new ServiceBusNamespaceData(Location) { Sku = new ServiceBusSku(ServiceBusSkuName.Standard) })).Value;

    static ServiceBusAdministrationClient Administration() => new(AzureConnection);

    // A new namespace's host name and key take a while to work everywhere. Returns Azure's time of the first answer.
    public static async Task<DateTimeOffset> WaitForNamespace()
    {
        if (!ServiceBusConnectionStringProperties.Parse(AzureConnection).FullyQualifiedNamespace
                .EndsWith(".servicebus.windows.net", StringComparison.Ordinal))
            throw new ScenarioFailure("Use the connection string of an Azure Service Bus namespace.");
        var waited = Stopwatch.StartNew();
        while (true)
        {
            try
            {
                var answer = await Administration().GetNamespacePropertiesAsync();
                return answer.GetRawResponse().Headers.Date
                    ?? throw new ScenarioFailure("Azure's response has no Date header.");
            }
            catch (Exception error) when (error is ServiceBusException or RequestFailedException or UnauthorizedAccessException &&
                waited.Elapsed < TimeSpan.FromMinutes(5))
            {
                Console.Error.WriteLine($"Waiting for the new namespace: {error.GetType().Name}");
                await Task.Delay(TimeSpan.FromSeconds(5));
            }
        }
    }

    public static Task<string> ConnectionString() =>
        connection ??= AzureConnection is { } azure ? Task.FromResult(azure) : ReadConnectionString();

    static async Task<string> ReadConnectionString()
    {
        var rule = (await (await Namespace()).GetServiceBusNamespaceAuthorizationRuleAsync("RootManageSharedAccessKey")).Value;
        return (await rule.GetKeysAsync()).Value.PrimaryConnectionString;
    }

    // A new queue, so no message another case left behind reaches this one.
    public static async Task<string> Queue(TimeSpan lockDuration)
    {
        var name = Fixture.Unique("queue-");
        await CreateQueue(name, lockDuration);
        return name;
    }

    public static async Task CreateQueue(string name, TimeSpan lockDuration)
    {
        if (AzureConnection != null)
            await Administration().CreateQueueAsync(
                new CreateQueueOptions(name) { LockDuration = lockDuration, MaxDeliveryCount = 10 });
        else
            await (await Namespace()).GetServiceBusQueues().CreateOrUpdateAsync(WaitUntil.Completed, name,
                new ServiceBusQueueData { LockDuration = lockDuration, MaxDeliveryCount = 10 });
    }

    public static async Task DeleteQueue(string name)
    {
        if (AzureConnection != null)
            await Administration().DeleteQueueAsync(name);
        else
            await (await (await Namespace()).GetServiceBusQueueAsync(name)).Value.DeleteAsync(WaitUntil.Completed);
    }

    public static async Task<List<string>> QueueNames()
    {
        var names = new List<string>();
        if (AzureConnection != null)
            await foreach (var queue in Administration().GetQueuesAsync()) names.Add(queue.Name);
        else
            await foreach (var queue in (await Namespace()).GetServiceBusQueues().GetAllAsync()) names.Add(queue.Data.Name);
        return names;
    }

    public static ServiceBusClientOptions ClientOptions()
    {
        var options = new ServiceBusClientOptions
        {
            RetryOptions = new ServiceBusRetryOptions { MaxRetries = 0, TryTimeout = TimeSpan.FromSeconds(30) },
        };
        if (AzureConnection == null) options.CustomEndpointAddress = new Uri(Listener);
        return options;
    }

    public static async Task<ServiceBusClient> Client() => new(await ConnectionString(), ClientOptions());

    public static ServiceBusReceiverOptions PeekLock() => new() { ReceiveMode = ServiceBusReceiveMode.PeekLock, PrefetchCount = 0 };
}

// Records how each messaging call of the running case ended, and changes nothing.
static class Calls
{
    public static readonly List<string> Seen = new();

    public static async Task Record(string call, Task task)
    {
        try
        {
            await task;
        }
        catch (Exception error)
        {
            Refused(call, error);
            throw;
        }
        Seen.Add($"{call} succeeded");
    }

    public static async Task<ServiceBusReceivedMessage?> Record(string call, Task<ServiceBusReceivedMessage?> task)
    {
        ServiceBusReceivedMessage? message;
        try
        {
            message = await task;
        }
        catch (Exception error)
        {
            Refused(call, error);
            throw;
        }
        Seen.Add(message == null ? $"{call} returned no message" : $"{call} returned a message, delivery count {message.DeliveryCount}");
        return message;
    }

    static void Refused(string call, Exception error) =>
        Seen.Add($"{call} failed with {error.GetType().Name}" + (error is ServiceBusException { Reason: var reason } ? $" {reason}" : ""));
}

// Keeps each Resource Manager response, so a case can check the status and headers of the
// long-running namespace create that the client follows on its own.
sealed class Recorder : HttpPipelineSynchronousPolicy
{
    public static readonly List<Seen> Seen = new();

    public override void OnReceivedResponse(HttpMessage message)
    {
        var response = message.Response;
        response.Headers.TryGetValue("Azure-AsyncOperation", out var asyncOperation);
        response.Headers.TryGetValue("Location", out var location);
        Seen.Add(new Seen(message.Request.Method.ToString(), message.Request.Uri.Path, response.Status,
            asyncOperation, location, response.Content?.ToString() ?? ""));
    }
}

sealed record Seen(string Method, string Path, int Status, string? AsyncOperation, string? Location, string Body);

// An AMQP connection that puts a signature for the whole namespace on $cbs only when a case asks for it, and never opens a
// link again on its own.
sealed class SignedInConnection(string host, AmqpConnection connection) : ICbsTokenProvider, IAsyncDisposable
{
    static readonly TimeSpan Timeout = TimeSpan.FromSeconds(30);
    readonly AmqpCbsLink claims = new(connection);
    string keyName = "", key = "";

    // Connects to the listener, and names the namespace's own host in the open, as CustomEndpointAddress makes ServiceBusClient do.
    public static async Task<SignedInConnection> Open(string host)
    {
        var listener = new Uri(Fixture.Listener);
        var version = new AmqpVersion(1, 0, 0);
        var sasl = new SaslTransportProvider();
        sasl.Versions.Add(version);
        sasl.AddHandler(new SaslAnonymousHandler("MSSBCBS"));
        var amqp = new AmqpTransportProvider();
        amqp.Versions.Add(version);
        var settings = new AmqpSettings();
        settings.TransportProviders.Add(sasl);
        settings.TransportProviders.Add(amqp);
        var tls = new TlsTransportSettings(new TcpTransportSettings { Host = listener.Host, Port = listener.Port }) { TargetHost = listener.Host };
        var transport = await new AmqpTransportInitiator(settings, tls).ConnectTaskAsync(Timeout);
        var connection = new AmqpConnection(transport, settings,
            new AmqpConnectionSettings { ContainerId = Guid.NewGuid().ToString(), HostName = host });
        await connection.OpenAsync(Timeout);
        return new(host, connection);
    }

    public async Task SignIn(ServiceBusConnectionStringProperties properties)
    {
        (keyName, key) = (properties.SharedAccessKeyName, properties.SharedAccessKey);
        var audience = $"amqps://{host}/";
        await claims.SendTokenAsync(this, new Uri(audience), audience, audience, ["Send", "Listen"], Timeout);
    }

    public Task<CbsToken> GetTokenAsync(Uri namespaceAddress, string appliesTo, string[] requiredClaims)
    {
        var expires = DateTimeOffset.UtcNow.AddHours(1);
        var resource = Uri.EscapeDataString(appliesTo);
        var signature = HMACSHA256.HashData(System.Text.Encoding.UTF8.GetBytes(key),
            System.Text.Encoding.UTF8.GetBytes($"{resource}\n{expires.ToUnixTimeSeconds()}"));
        var token = $"SharedAccessSignature sr={resource}&sig={Uri.EscapeDataString(Convert.ToBase64String(signature))}" +
            $"&se={expires.ToUnixTimeSeconds()}&skn={Uri.EscapeDataString(keyName)}";
        return Task.FromResult(new CbsToken(token, "servicebus.windows.net:sastoken", expires.UtcDateTime));
    }

    public async Task<SendingAmqpLink> Sender(string address)
    {
        var link = new SendingAmqpLink(await Session(), new AmqpLinkSettings
        {
            LinkName = Guid.NewGuid().ToString(), Role = false, InitialDeliveryCount = 0,
            Source = new Source { Address = "acceptance" }, Target = new Target { Address = address },
        });
        await link.OpenAsync(Timeout);
        return link;
    }

    // Sends one message, and returns "accepted" or the condition of the error.
    public static async Task<string> Send(SendingAmqpLink link, string id)
    {
        try
        {
            using var message = AmqpMessage.Create(new Data { Value = new ArraySegment<byte>("work"u8.ToArray()) });
            message.Properties.MessageId = id;
            var outcome = await link.SendMessageAsync(message, new ArraySegment<byte>(Guid.NewGuid().ToByteArray()), default, Timeout);
            return outcome switch
            {
                Accepted => "accepted",
                Rejected { Error: { } error } => error.Condition.Value,
                _ => outcome.ToString()!,
            };
        }
        // A send on a link that has ended fails with a state error of the library. The link has the error that ended it.
        catch (Exception error) when ((Condition(link.TerminalException) ?? Condition(error)) is { } condition)
        {
            return condition;
        }
    }

    // Waits for the service to end the link, and returns the condition of its error, or "nothing" when the link stays open.
    public static async Task<string> End(AmqpLink link)
    {
        for (var tries = 0; tries < 50 && link.TerminalException == null; tries++)
            await Task.Delay(100);
        return Condition(link.TerminalException) ?? "nothing";
    }

    // A link whose messages the service locks as it sends them, with credit for ten.
    public async Task<LinkReceiver> Receiver(string address)
    {
        var settings = new AmqpLinkSettings
        {
            LinkName = Guid.NewGuid().ToString(), Role = true, TotalLinkCredit = 10, AutoSendFlow = true,
            Source = new Source { Address = address }, Target = new Target { Address = "acceptance" },
            SettleType = SettleMode.SettleOnDispose,
        };
        var receiver = new LinkReceiver();
        var link = new ReceivingAmqpLink(await Session(), settings);
        receiver.Link = link;
        link.RegisterMessageListener(receiver.Add);
        await link.OpenAsync(Timeout);
        return receiver;
    }

    async Task<AmqpSession> Session()
    {
        var session = connection.CreateSession(new AmqpSessionSettings());
        await session.OpenAsync(Timeout);
        return session;
    }

    static string? Condition(Exception? error) => (error as AmqpException)?.Error.Condition.Value;

    public async ValueTask DisposeAsync() => await connection.CloseAsync(Timeout);
}

// The IDs of the messages that one link got.
sealed class LinkReceiver
{
    readonly System.Threading.Channels.Channel<string> ids = System.Threading.Channels.Channel.CreateUnbounded<string>();

    public AmqpLink? Link { get; set; }

    public void Add(AmqpMessage message) => ids.Writer.TryWrite(message.Properties.MessageId.ToString()!);

    // The ID of the next message, or null when none comes in time.
    public async Task<string?> Next(TimeSpan wait)
    {
        using var timeout = new CancellationTokenSource(wait);
        try
        {
            return await ids.Reader.ReadAsync(timeout.Token);
        }
        catch (OperationCanceledException)
        {
            return null;
        }
    }
}

sealed class ScenarioFailure(string message) : Exception(message);
