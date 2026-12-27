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

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return 0;
}

var tests = new Dictionary<string, Func<Task>>
{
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
    ["queue-settings-round-trip"] = test_queue_settings_round_trip,
    ["abandon-redelivers"] = test_abandon_redelivers,
    ["max-delivery-count-dead-letters"] = test_max_delivery_count_dead_letters,
    ["max-delivery-count-by-lock-expiry"] = test_max_delivery_count_by_lock_expiry,
    ["max-delivery-count-lowered"] = test_max_delivery_count_lowered,
    ["queue-update-ends-locks"] = test_queue_update_ends_locks,
    ["queue-update-ends-links"] = test_queue_update_ends_links,
    ["dead-letter-explicit"] = test_dead_letter_explicit,
    ["dead-letter-complete-removes"] = test_dead_letter_complete_removes,
    ["dead-letter-a-dead-letter"] = test_dead_letter_a_dead_letter,
    ["dead-letter-abandon"] = test_dead_letter_abandon,
    ["settle-from-another-receiver"] = test_settle_from_another_receiver,
    ["detached-link-late-settlement"] = test_detached_link_late_settlement,
    ["management-replies-settled"] = test_management_replies_settled,
    ["management-link-queue-delete"] = test_management_link_queue_delete,
    ["expiry-without-dead-lettering"] = test_expiry_without_dead_lettering,
    ["expiry-with-dead-lettering"] = test_expiry_with_dead_lettering,
    ["expiry-while-locked"] = test_expiry_while_locked,
    ["duplicate-detection"] = test_duplicate_detection,
    ["duplicate-detection-ignores-case"] = test_duplicate_detection_ignores_case,
    ["peek"] = test_peek,
    ["receive-and-delete"] = test_receive_and_delete,
    ["send-batch"] = test_send_batch,
    ["message-too-large"] = test_message_too_large,
    ["redelivery-order"] = test_redelivery_order,
    ["session-receiver-on-plain-queue"] = test_session_receiver_on_plain_queue,
    ["missing-queue-operations"] = test_missing_queue_operations,
    ["schedule-due"] = test_schedule_due,
    ["schedule-by-property"] = test_schedule_by_property,
    ["schedule-order"] = test_schedule_order,
    ["schedule-numbers"] = test_schedule_numbers,
    ["schedule-time-to-live"] = test_schedule_time_to_live,
    ["cancel-later"] = test_cancel_later,
    ["cancel-scheduled"] = test_cancel_scheduled,
    ["cancel-after-due"] = test_cancel_after_due,
    ["renew-lock"] = test_renew_lock,
    ["settle-after-complete"] = test_settle_after_complete,
    ["defer"] = test_defer,
    ["receive-deferred-refused"] = test_receive_deferred_refused,
    ["receive-deferred-several"] = test_receive_deferred_several,
};
// The cases an Azure run skips, each with its reason. Every other case must get the same answer from Azure.
const string notRecorded = "No run against Azure recorded this answer, so the case checks only Azure Double.";
var skippedOnAzure = new Dictionary<string, string>
{
    ["queue-update-ends-links"] = notRecorded,
    ["detached-link-late-settlement"] = notRecorded,
    ["management-replies-settled"] = notRecorded,
    ["management-link-queue-delete"] = notRecorded,
    ["entity-recreate-old-links"] =
        "Azure's rule is unresolved: in one run, the old links of a queue served a queue that was created again at once.",
};
if (args is ["--results", var results])
{
    DateTimeOffset? started = null;
    // An exception from Azure can hold the IDs of the subscription and the tenant, so only its kind is printed.
    if (AzureTarget.Current != null && await Failure(async () => started = await Fixture.WaitForAzure()) is { } unready)
    {
        Console.Error.WriteLine($"Azure isn't ready for the cases: {unready}");
        return 1;
    }
    var cases = await RunCases(tests, skippedOnAzure, onAzure: AzureTarget.Current != null);
    object report = started == null
        ? new { cases }
        : new
        {
            started,
            versions = new[] { "Azure.Identity", "Azure.ResourceManager", "Azure.ResourceManager.ServiceBus", "Azure.Messaging.ServiceBus" }
                .ToDictionary(name => name, Version),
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
        var failure = await Failure(test.Value);
        cases.Add(Result(test.Key, failure == null ? "passed" : "failed", failure ?? "The released clients matched the expected result."));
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

// Runs the action, and returns what went wrong or null.
static async Task<string?> Failure(Func<Task> action)
{
    try
    {
        await action();
        return null;
    }
    catch (RequestFailedException error)
    {
        return $"Unexpected Resource Manager status {error.Status}, code {error.ErrorCode}.";
    }
    catch (ServiceBusException error)
    {
        return $"Unexpected ServiceBusException with reason {error.Reason}.";
    }
    catch (ScenarioFailure error)
    {
        return error.Message;
    }
    catch (Exception error)
    {
        return error.GetType().Name;
    }
}

static string TestName(string id) => "test_" + id.Replace('-', '_');
static object Result(string id, string outcome, string detail)
{
    var tests = new[] { $"tests/acceptance/service-bus/Program.cs::{TestName(id)}" };
    return AzureTarget.Current == null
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

static async Task test_namespace_create_long_running()
{
    var group = await Fixture.Group();
    var name = Fixture.NewNamespaceName("create");
    Recorder.Seen.Clear();
    var data = new ServiceBusNamespaceData(Fixture.Location) { Sku = new ServiceBusSku(ServiceBusSkuName.Standard) };
    var created = (await group.GetServiceBusNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, name, data)).Value;
    var put = Recorder.Seen.FirstOrDefault(seen => seen.Method == "PUT" && seen.Path.EndsWith($"/namespaces/{name}"));
    Check(put != null, "The client sent no namespace PUT.");
    Check(put!.Status == 201, $"The namespace PUT answered {put.Status}.");
    var subscription = await Fixture.SubscriptionId();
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
    var other = (await group.GetServiceBusNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, Fixture.NewNamespaceName("other"),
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
// a_link_does_not_reach_a_queue_that_was_created_again_with_the_same_name proves that.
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
    var wrong = Convert.ToBase64String(Generated.Bytes(32));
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

static async Task test_queue_settings_round_trip()
{
    var space = await Fixture.Namespace();
    var first = Fixture.Unique("settings-");
    var created = (await space.GetServiceBusQueues().CreateOrUpdateAsync(WaitUntil.Completed, first,
        new ServiceBusQueueData
        {
            MaxDeliveryCount = 2, DeadLetteringOnMessageExpiration = true, RequiresDuplicateDetection = true,
            DuplicateDetectionHistoryTimeWindow = TimeSpan.FromSeconds(20), LockDuration = TimeSpan.FromSeconds(10),
        })).Value;
    var read = (await space.GetServiceBusQueues().GetAsync(first)).Value;
    foreach (var data in new[] { created.Data, read.Data })
    {
        Check(data.MaxDeliveryCount == 2, $"The maximum delivery count is {data.MaxDeliveryCount}.");
        Check(data.DeadLetteringOnMessageExpiration == true, "Dead-lettering on expiration is off.");
        Check(data.RequiresDuplicateDetection == true, "Duplicate detection is off.");
        Check(data.DuplicateDetectionHistoryTimeWindow == TimeSpan.FromSeconds(20),
            $"The history window is {data.DuplicateDetectionHistoryTimeWindow}.");
        Check(data.LockDuration == TimeSpan.FromSeconds(10), $"The lock duration is {data.LockDuration}.");
    }
    var updated = (await space.GetServiceBusQueues().CreateOrUpdateAsync(WaitUntil.Completed, first,
        new ServiceBusQueueData
        {
            MaxDeliveryCount = 3, DeadLetteringOnMessageExpiration = true, RequiresDuplicateDetection = true,
            DuplicateDetectionHistoryTimeWindow = TimeSpan.FromSeconds(20), LockDuration = TimeSpan.FromSeconds(15),
        })).Value;
    read = (await space.GetServiceBusQueues().GetAsync(first)).Value;
    foreach (var data in new[] { updated.Data, read.Data })
    {
        Check(data.MaxDeliveryCount == 3, $"After the update, the maximum delivery count is {data.MaxDeliveryCount}.");
        Check(data.LockDuration == TimeSpan.FromSeconds(15), $"After the update, the lock duration is {data.LockDuration}.");
        Check(data.DeadLetteringOnMessageExpiration == true, "After the update, dead-lettering on expiration is off.");
        Check(data.RequiresDuplicateDetection == true, "After the update, duplicate detection is off.");
        Check(data.DuplicateDetectionHistoryTimeWindow == TimeSpan.FromSeconds(20),
            $"After the update, the history window is {data.DuplicateDetectionHistoryTimeWindow}.");
    }
    var second = Fixture.Unique("settings-");
    created = (await space.GetServiceBusQueues().CreateOrUpdateAsync(WaitUntil.Completed, second,
        new ServiceBusQueueData
        {
            MaxDeliveryCount = 1, LockDuration = TimeSpan.FromSeconds(5),
            DeadLetteringOnMessageExpiration = false, RequiresDuplicateDetection = false,
        })).Value;
    read = (await space.GetServiceBusQueues().GetAsync(second)).Value;
    foreach (var data in new[] { created.Data, read.Data })
    {
        Check(data.MaxDeliveryCount == 1, $"The maximum delivery count is {data.MaxDeliveryCount}.");
        Check(data.LockDuration == TimeSpan.FromSeconds(5), $"The lock duration is {data.LockDuration}.");
        Check(data.DeadLetteringOnMessageExpiration == false, "Dead-lettering on expiration is on.");
        Check(data.RequiresDuplicateDetection == false, "Duplicate detection is on.");
    }
}

static ServiceBusMessage Work(string id, string body = "work") => new(BinaryData.FromString(body)) { MessageId = id };

static ServiceBusReceiverOptions DeadLetters() => new() { ReceiveMode = ServiceBusReceiveMode.PeekLock, PrefetchCount = 0, SubQueue = SubQueue.DeadLetter };

static async Task<ServiceBusReceivedMessage> Receive(ServiceBusReceiver receiver, string what)
{
    var message = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(10)));
    Check(message != null, $"The receive of {what} returned no message.");
    return message!;
}

static async Task Nothing(ServiceBusReceiver receiver, string when)
{
    var message = await Calls.Record("receive", receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(2)));
    Check(message == null, $"{when}, a receive returned the message {message?.MessageId}.");
}

static async Task Refused<T>(string call, Func<Task> action, Func<T, bool>? accept = null) where T : Exception
{
    try
    {
        await action();
    }
    catch (T error) when (accept == null || accept(error))
    {
        Calls.Seen.Add($"{call} failed with {error.GetType().Name}");
        return;
    }
    throw new ScenarioFailure($"{call} didn't fail with {typeof(T).Name}.");
}

static Func<ServiceBusException, bool> Reason(ServiceBusFailureReason reason) => error => error.Reason == reason;

static async Task test_abandon_redelivers()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(10));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("m1"));
    await sender.SendMessageAsync(Work("m2"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var m1 = await Receive(receiver, "m1");
    var m2 = await Receive(receiver, "m2");
    await Calls.Record("abandon", receiver.AbandonMessageAsync(m1, new Dictionary<string, object> { ["note"] = "again" }));
    await receiver.AbandonMessageAsync(m2);
    var again = await Receive(receiver, "m1 again");
    Check(again.MessageId == "m1", $"The next message is {again.MessageId}.");
    Check(again.SequenceNumber == m1.SequenceNumber, $"The sequence number is {again.SequenceNumber}.");
    Check(again.DeliveryCount == 2, $"The delivery count is {again.DeliveryCount}.");
    Check(again.LockToken != m1.LockToken, "The lock token didn't change.");
    Check(again.ApplicationProperties.TryGetValue("note", out var note) && (string)note == "again", "The property note isn't again.");
    var next = await Receive(receiver, "m2 again");
    Check(next.MessageId == "m2", $"The message after it is {next.MessageId}.");
    await Refused("complete", () => receiver.CompleteMessageAsync(m1), Reason(ServiceBusFailureReason.MessageLockLost));
}

static async Task test_max_delivery_count_dead_letters()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30), 2);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("poison"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    ServiceBusReceivedMessage? first = null;
    for (var count = 1; count <= 2; count++)
    {
        var message = await Receive(receiver, $"delivery {count}");
        first ??= message;
        Check(message.DeliveryCount == count, $"Delivery {count} has the count {message.DeliveryCount}.");
        await receiver.AbandonMessageAsync(message);
    }
    await Nothing(receiver, "After two abandons");
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    var letter = await Receive(dead, "the dead letter");
    Check(letter.MessageId == "poison" && letter.SequenceNumber == first!.SequenceNumber, "The dead letter is another message.");
    Check(letter.DeadLetterReason == "MaxDeliveryCountExceeded", $"The reason is {letter.DeadLetterReason}.");
    Check(letter.DeadLetterErrorDescription == "Message could not be consumed after 2 delivery attempts.",
        $"The description is {letter.DeadLetterErrorDescription}.");
    Check(letter.DeliveryCount == 3, $"The dead letter's delivery count is {letter.DeliveryCount}.");
}

static async Task test_max_delivery_count_by_lock_expiry()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(5), 1);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("held"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the message");
    await Task.Delay(message.LockedUntil - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1));
    await Nothing(receiver, "After its lock expired");
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    var letter = await Receive(dead, "the dead letter");
    Check(letter.DeadLetterReason == "MaxDeliveryCountExceeded", $"The reason is {letter.DeadLetterReason}.");
    Check(letter.DeadLetterErrorDescription == "Message could not be consumed after 1 delivery attempts.",
        $"The description is {letter.DeadLetterErrorDescription}.");
    Check(letter.DeliveryCount == 2, $"The dead letter's delivery count is {letter.DeliveryCount}.");
}

static async Task test_max_delivery_count_lowered()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30), 10);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("poison"));
    await using (var before = client.CreateReceiver(queue, Fixture.PeekLock()))
    {
        for (var count = 1; count <= 3; count++)
        {
            var message = await Receive(before, $"delivery {count}");
            Check(message.DeliveryCount == count, $"Delivery {count} has the count {message.DeliveryCount}.");
            await before.AbandonMessageAsync(message);
        }
    }
    await Fixture.UpdateQueue(queue, TimeSpan.FromSeconds(30), 2);
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var last = await Receive(receiver, "the message after the update");
    Check(last.MessageId == "poison" && last.DeliveryCount == 4,
        $"After the update, {last.MessageId} has the delivery count {last.DeliveryCount}.");
    await Calls.Record("abandon", receiver.AbandonMessageAsync(last));
    await Nothing(receiver, "After the abandon");
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    var letter = await Receive(dead, "the dead letter");
    Check(letter.SequenceNumber == last.SequenceNumber, "The dead letter is another message.");
    Check(letter.DeadLetterReason == "MaxDeliveryCountExceeded", $"The reason is {letter.DeadLetterReason}.");
}

static async Task test_queue_update_ends_locks()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30), 10);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("held"));
    await using (var before = client.CreateReceiver(queue, Fixture.PeekLock()))
    {
        var held = await Receive(before, "the message");
        // An update with the same settings ends nothing.
        await Fixture.UpdateQueue(queue, TimeSpan.FromSeconds(30), 10);
        await Calls.Record("renew", before.RenewMessageLockAsync(held));
        await Fixture.UpdateQueue(queue, TimeSpan.FromSeconds(30), 9);
        await Refused("complete", () => before.CompleteMessageAsync(held), Reason(ServiceBusFailureReason.MessageLockLost));
    }
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var again = await Receive(receiver, "the message after the update");
    Check(again.MessageId == "held", $"The next message is {again.MessageId}.");
    Check(again.DeliveryCount == 1, $"The delivery count is {again.DeliveryCount}.");
    await Calls.Record("complete", receiver.CompleteMessageAsync(again));
}

static async Task test_dead_letter_explicit()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var sent = Work("bad", "not json");
    sent.ApplicationProperties["kind"] = "work";
    await sender.SendMessageAsync(sent);
    await sender.SendMessageAsync(Work("plain"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the message");
    await Calls.Record("dead-letter", receiver.DeadLetterMessageAsync(message,
        new Dictionary<string, object> { ["note"] = "bad" }, "Unreadable", "The body isn't JSON."));
    var plain = await Receive(receiver, "the second message");
    await receiver.DeadLetterMessageAsync(plain);
    await Nothing(receiver, "After the dead-lettering");
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    var letter = await Receive(dead, "the dead letter");
    Check(letter.Body.ToString() == "not json" && letter.MessageId == "bad", "The dead letter has another body or ID.");
    Check(letter.SequenceNumber == message.SequenceNumber, $"The sequence number is {letter.SequenceNumber}.");
    Check((string)letter.ApplicationProperties["kind"] == "work" && (string)letter.ApplicationProperties["note"] == "bad",
        "The dead letter lost a property.");
    Check(letter.DeadLetterReason == "Unreadable" && (string)letter.ApplicationProperties["DeadLetterReason"] == "Unreadable",
        $"The reason is {letter.DeadLetterReason}.");
    Check(letter.DeadLetterErrorDescription == "The body isn't JSON.", $"The description is {letter.DeadLetterErrorDescription}.");
    Check(letter.DeadLetterSource == null, $"The source is {letter.DeadLetterSource}.");
    Check(letter.State == ServiceBusMessageState.Active, $"The state is {letter.State}.");
    Check(letter.DeliveryCount == 1, $"The delivery count is {letter.DeliveryCount}.");
    var second = await Receive(dead, "the second dead letter");
    Check(second.DeadLetterReason == null && second.DeadLetterErrorDescription == null, "A dead letter without a reason has one.");
    await Calls.Record("complete", dead.CompleteMessageAsync(letter));
}

static async Task test_dead_letter_complete_removes()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("gone"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    await receiver.DeadLetterMessageAsync(await Receive(receiver, "the message"));
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    await Calls.Record("complete", dead.CompleteMessageAsync(await Receive(dead, "the dead letter")));
    await Nothing(dead, "After the dead letter was completed");
    var peeked = await dead.PeekMessageAsync();
    Check(peeked == null, $"A peek returned {peeked?.MessageId}.");
}

static async Task test_dead_letter_a_dead_letter()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("twice"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    await receiver.DeadLetterMessageAsync(await Receive(receiver, "the message"));
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    var letter = await Receive(dead, "the dead letter");
    await Refused<InvalidOperationException>("dead-letter", () => dead.DeadLetterMessageAsync(letter));
    await Calls.Record("complete", dead.CompleteMessageAsync(letter));
}

static async Task test_dead_letter_abandon()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30), 1);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("stays"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    await receiver.DeadLetterMessageAsync(await Receive(receiver, "the message"));
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    for (var round = 1; round <= 3; round++)
    {
        var letter = await Receive(dead, $"the dead letter, round {round}");
        Check(letter.DeliveryCount == 1, $"Round {round} has the delivery count {letter.DeliveryCount}.");
        await Calls.Record("abandon", dead.AbandonMessageAsync(letter));
    }
}

static async Task test_settle_from_another_receiver()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("one"));
    await sender.SendMessageAsync(Work("two"));
    await using var first = client.CreateReceiver(queue, Fixture.PeekLock());
    await using var second = client.CreateReceiver(queue, Fixture.PeekLock());
    var one = await Receive(first, "the first message");
    await Calls.Record("complete", second.CompleteMessageAsync(one));
    var closed = client.CreateReceiver(queue, Fixture.PeekLock());
    var two = await Receive(closed, "the second message");
    await closed.DisposeAsync();
    await using var later = client.CreateReceiver(queue, Fixture.PeekLock());
    await Calls.Record("complete", later.CompleteMessageAsync(two));
    var peeked = await later.PeekMessageAsync();
    Check(peeked == null, $"The queue still holds {peeked?.MessageId}.");
}

static async Task test_expiry_without_dead_lettering()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var expiring = Work("short");
    expiring.TimeToLive = TimeSpan.FromSeconds(3);
    await sender.SendMessageAsync(expiring);
    await sender.SendMessageAsync(Work("after"));
    await Task.Delay(TimeSpan.FromSeconds(6));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the message sent after it");
    Check(message.MessageId == "after", $"The receive returned {message.MessageId}.");
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    await Nothing(dead, "In the dead-letter queue");
}

static async Task test_expiry_with_dead_lettering()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30), deadLetterOnExpiry: true);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var expiring = Work("short");
    expiring.TimeToLive = TimeSpan.FromSeconds(3);
    await sender.SendMessageAsync(expiring);
    await Task.Delay(TimeSpan.FromSeconds(6));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    await Nothing(receiver, "After the message expired");
    await using var dead = client.CreateReceiver(queue, DeadLetters());
    var letter = await Receive(dead, "the dead letter");
    Check(letter.MessageId == "short", $"The dead letter is {letter.MessageId}.");
    Check(letter.SequenceNumber == 1, $"The sequence number is {letter.SequenceNumber}.");
    Check(letter.TimeToLive == TimeSpan.FromSeconds(3), $"The time to live is {letter.TimeToLive}.");
    Check(letter.DeadLetterReason == "TTLExpiredException", $"The reason is {letter.DeadLetterReason}.");
    Check(letter.DeadLetterErrorDescription == "The message expired and was dead lettered.",
        $"The description is {letter.DeadLetterErrorDescription}.");
    Check(letter.DeliveryCount == 1, $"The delivery count is {letter.DeliveryCount}.");
}

static async Task test_expiry_while_locked()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(15));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    foreach (var id in new[] { "a", "b" })
    {
        var message = Work(id);
        message.TimeToLive = TimeSpan.FromSeconds(5);
        await sender.SendMessageAsync(message);
    }
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var a = await Receive(receiver, "a");
    var b = await Receive(receiver, "b");
    await Task.Delay(TimeSpan.FromSeconds(7));
    await Calls.Record("complete", receiver.CompleteMessageAsync(a));
    await Calls.Record("abandon", receiver.AbandonMessageAsync(b));
    await Nothing(receiver, "After the settlements");
}

static async Task test_duplicate_detection()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30), duplicateWindow: TimeSpan.FromSeconds(20));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("same", "first"));
    await Calls.Record("send", sender.SendMessageAsync(Work("same", "second")));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the first message");
    Check(message.Body.ToString() == "first", $"The body is {message.Body}.");
    await Nothing(receiver, "After the first message");
    await receiver.CompleteMessageAsync(message);
    await Calls.Record("send", sender.SendMessageAsync(Work("same", "third")));
    await Nothing(receiver, "After a send inside the window");
    await Calls.Record("send", sender.SendMessageAsync(Work("SAME", "other case")));
    await Nothing(receiver, "After a send of SAME inside the window");
    await Task.Delay(TimeSpan.FromSeconds(45));
    await sender.SendMessageAsync(Work("same", "fourth"));
    var late = await Receive(receiver, "the message after the window");
    Check(late.Body.ToString() == "fourth", $"The body is {late.Body}.");
    Check(late.SequenceNumber == 5, $"The sequence number is {late.SequenceNumber}.");
}

static async Task test_duplicate_detection_ignores_case()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30), duplicateWindow: TimeSpan.FromSeconds(20));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("same"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    await receiver.CompleteMessageAsync(await Receive(receiver, "the first message"));
    await Calls.Record("send", sender.SendMessageAsync(Work("SAME")));
    await Nothing(receiver, "After a send of SAME");
}

static async Task test_peek()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var peeker = client.CreateReceiver(queue, Fixture.PeekLock());
    var empty = await peeker.PeekMessageAsync();
    Check(empty == null, $"A peek of the empty queue returned {empty?.MessageId}.");
    await using var sender = client.CreateSender(queue);
    foreach (var id in new[] { "m1", "m2", "m3" }) await sender.SendMessageAsync(Work(id));
    await using var holder = client.CreateReceiver(queue, Fixture.PeekLock());
    await Receive(holder, "m1");
    ServiceBusReceivedMessage? m2 = null;
    foreach (var id in new[] { "m1", "m2", "m3" })
    {
        var peeked = await peeker.PeekMessageAsync();
        Check(peeked?.MessageId == id, $"The peek returned {peeked?.MessageId} instead of {id}.");
        Check(peeked!.State == ServiceBusMessageState.Active && peeked.DeliveryCount == 0 && peeked.LockToken == Guid.Empty.ToString(),
            $"The peek of {id} has state {peeked.State}, delivery count {peeked.DeliveryCount}, lock token {peeked.LockToken}.");
        if (id == "m2") m2 = peeked;
    }
    var end = await peeker.PeekMessageAsync();
    Check(end == null, $"The last peek returned {end?.MessageId}.");
    var two = await peeker.PeekMessagesAsync(10, m2!.SequenceNumber);
    Check(two.Select(message => message.MessageId).SequenceEqual(new[] { "m2", "m3" }),
        $"PeekMessagesAsync returned {string.Join(", ", two.Select(message => message.MessageId))}.");
    await Refused<InvalidOperationException>("complete", () => peeker.CompleteMessageAsync(m2));
}

static async Task test_receive_and_delete()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("once"));
    await using var receiver = client.CreateReceiver(queue,
        new ServiceBusReceiverOptions { ReceiveMode = ServiceBusReceiveMode.ReceiveAndDelete, PrefetchCount = 0 });
    var message = await Receive(receiver, "the message");
    Check(message.DeliveryCount == 1, $"The delivery count is {message.DeliveryCount}.");
    Check(message.LockToken == Guid.Empty.ToString(), $"The lock token is {message.LockToken}.");
    await Refused<InvalidOperationException>("complete", () => receiver.CompleteMessageAsync(message));
    await using var locker = client.CreateReceiver(queue, Fixture.PeekLock());
    await Nothing(locker, "After a receive-and-delete");
}

static async Task test_send_batch()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await Calls.Record("send", sender.SendMessagesAsync(new[] { Work("b1"), Work("b2"), Work("b3") }));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    for (var index = 1; index <= 3; index++)
    {
        var message = await Receive(receiver, $"b{index}");
        Check(message.MessageId == $"b{index}" && message.SequenceNumber == index,
            $"Receive {index} returned {message.MessageId} with sequence number {message.SequenceNumber}.");
    }
    using var batch = await sender.CreateMessageBatchAsync();
    Check(batch.MaxSizeInBytes == 262144, $"The batch's size limit is {batch.MaxSizeInBytes}.");
}

static async Task test_message_too_large()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await Refused("send", () => sender.SendMessageAsync(new ServiceBusMessage(new byte[300 * 1024])),
        Reason(ServiceBusFailureReason.MessageSizeExceeded));
    await Calls.Record("send", sender.SendMessageAsync(new ServiceBusMessage(new byte[200 * 1024])));
}

static async Task test_redelivery_order()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(5));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    foreach (var id in new[] { "m1", "m2", "m3" }) await sender.SendMessageAsync(Work(id));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var m1 = await Receive(receiver, "m1");
    await Task.Delay(m1.LockedUntil - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1));
    var again = await Receive(receiver, "m1 again");
    Check(again.MessageId == "m1" && again.DeliveryCount == 2, $"The first receive returned {again.MessageId}, count {again.DeliveryCount}.");
    Check((await Receive(receiver, "m2")).MessageId == "m2", "The second receive isn't m2.");
    Check((await Receive(receiver, "m3")).MessageId == "m3", "The third receive isn't m3.");
}

static async Task test_session_receiver_on_plain_queue()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var sent = Work("grouped");
    sent.SessionId = "session-1";
    await Calls.Record("send", sender.SendMessageAsync(sent));
    static bool Sessionful(InvalidOperationException error) =>
        error.Message.Contains("does not require sessions", StringComparison.OrdinalIgnoreCase);
    await Refused<InvalidOperationException>("accept", () => client.AcceptSessionAsync(queue, "session-1"), Sessionful);
    await Refused<InvalidOperationException>("accept-next", () => client.AcceptNextSessionAsync(queue), Sessionful);
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the message");
    Check(message.SessionId == "session-1", $"The session ID is {message.SessionId}.");
}

static async Task test_missing_queue_operations()
{
    await using var client = await Fixture.Client();
    var notFound = Reason(ServiceBusFailureReason.MessagingEntityNotFound);
    await using var receiver = client.CreateReceiver("missing-queue", Fixture.PeekLock());
    await Refused("receive", () => receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(2)), notFound);
    await Refused("peek", () => receiver.PeekMessageAsync(), notFound);
    await using var sender = client.CreateSender("missing-queue");
    await Refused("send", () => sender.SendMessageAsync(Work("lost")), notFound);
    await Refused("schedule", () => sender.ScheduleMessageAsync(Work("later"), DateTimeOffset.UtcNow.AddMinutes(1)), notFound);
}

static async Task test_schedule_due()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var due = DateTimeOffset.UtcNow.AddSeconds(5);
    var number = await sender.ScheduleMessageAsync(Work("later"), due);
    Check(number == 1, $"ScheduleMessageAsync returned {number}.");
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    await Nothing(receiver, "Before the due time");
    await Task.Delay(due - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1));
    var message = await Receive(receiver, "the scheduled message");
    // The state isn't compared: Azure returns a scheduled message as Scheduled or as Active.
    Check(message.MessageId == "later", $"The receive returned {message.MessageId}.");
    Check(message.DeliveryCount == 1 && message.LockToken != Guid.Empty.ToString(), "The message isn't locked on its first delivery.");
    Check(message.SequenceNumber == 2, $"The sequence number is {message.SequenceNumber}.");
    Check(Math.Abs((message.ScheduledEnqueueTime - due).TotalMilliseconds) < 1, $"The scheduled time is {message.ScheduledEnqueueTime:O}.");
    Check(message.EnqueuedTime >= due.AddSeconds(-1), $"The enqueued time is {message.EnqueuedTime:O}.");
}

static async Task test_schedule_by_property()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var past = Work("past");
    past.ScheduledEnqueueTime = DateTimeOffset.UtcNow.AddMinutes(-1);
    await sender.SendMessageAsync(past);
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var now = await Receive(receiver, "the message due in the past");
    Check(now.MessageId == "past" && now.State == ServiceBusMessageState.Active, $"The receive returned {now.MessageId} in state {now.State}.");
    var future = Work("future");
    future.ScheduledEnqueueTime = DateTimeOffset.UtcNow.AddSeconds(4);
    await sender.SendMessageAsync(future);
    await Nothing(receiver, "Before the scheduled time");
    await Task.Delay(future.ScheduledEnqueueTime - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1));
    var later = await Receive(receiver, "the scheduled message");
    Check(later.MessageId == "future", $"The receive returned {later.MessageId}.");
}

static async Task test_schedule_order()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var start = DateTimeOffset.UtcNow;
    await sender.ScheduleMessageAsync(Work("second"), start.AddSeconds(8));
    await sender.ScheduleMessageAsync(Work("first"), start.AddSeconds(4));
    // No receiver is open while the messages come due.
    await Task.Delay(start.AddSeconds(12) - DateTimeOffset.UtcNow);
    await sender.SendMessageAsync(Work("third"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var last = 0L;
    foreach (var id in new[] { "first", "second", "third" })
    {
        var message = await Receive(receiver, id);
        Check(message.MessageId == id, $"The receive returned {message.MessageId} instead of {id}.");
        Check(message.SequenceNumber > last, $"The sequence number of {id} is {message.SequenceNumber}, after {last}.");
        last = message.SequenceNumber;
    }
}

static async Task test_schedule_numbers()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var future = Work("future");
    future.ScheduledEnqueueTime = DateTimeOffset.UtcNow.AddSeconds(6);
    await sender.SendMessageAsync(future);
    var past = Work("past");
    past.ScheduledEnqueueTime = DateTimeOffset.UtcNow.AddMinutes(-1);
    await sender.SendMessageAsync(past);
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var now = await Receive(receiver, "the message due in the past");
    Check(now.MessageId == "past" && now.SequenceNumber == 2 && now.State == ServiceBusMessageState.Active,
        $"The first receive returned {now.MessageId} as {now.SequenceNumber} in state {now.State}.");
    var wait = future.ScheduledEnqueueTime - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1);
    if (wait > TimeSpan.Zero) await Task.Delay(wait);
    var later = await Receive(receiver, "the scheduled message");
    Check(later.MessageId == "future" && later.SequenceNumber == 3,
        $"The second receive returned {later.MessageId} as {later.SequenceNumber}.");
}

static async Task test_schedule_time_to_live()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var due = DateTimeOffset.UtcNow.AddSeconds(10);
    var kept = Work("kept");
    kept.TimeToLive = TimeSpan.FromSeconds(8);
    await sender.ScheduleMessageAsync(kept, due);
    var expired = Work("expired");
    expired.TimeToLive = TimeSpan.FromSeconds(3);
    await sender.ScheduleMessageAsync(expired, due.AddMilliseconds(500));
    await Task.Delay(due - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the message whose time to live is shorter than its delay");
    Check(message.MessageId == "kept", $"The receive returned {message.MessageId}.");
    Check(message.TimeToLive == TimeSpan.FromSeconds(8), $"The time to live is {message.TimeToLive}.");
    await receiver.CompleteMessageAsync(message);
    await Task.Delay(due - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(7));
    await Nothing(receiver, "After the second message's time to live passed");
}

static async Task test_cancel_later()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var number = await sender.ScheduleMessageAsync(Work("canceled"), DateTimeOffset.UtcNow.AddHours(1));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var peeked = await receiver.PeekMessageAsync();
    Check(peeked != null && peeked.SequenceNumber == 1 && peeked.State == ServiceBusMessageState.Scheduled
        && peeked.DeliveryCount == 0 && peeked.LockToken == Guid.Empty.ToString(),
        $"The peek returned {peeked?.SequenceNumber} in state {peeked?.State}.");
    await Calls.Record("cancel", sender.CancelScheduledMessageAsync(number));
    var after = await receiver.PeekMessageAsync(1);
    Check(after == null, $"A peek after the cancel returned {after?.MessageId}.");
    // Azure can still deliver a canceled message after its due time, so the case doesn't wait for it.
}

static async Task test_cancel_scheduled()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await Calls.Record("send", sender.SendMessageAsync(Work("active")));
    var scheduled = await sender.ScheduleMessageAsync(Work("scheduled"), DateTimeOffset.UtcNow.AddHours(1));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var active = await receiver.PeekMessageAsync();
    Check(active?.MessageId == "active" && active.State == ServiceBusMessageState.Active,
        $"The peek returned {active?.MessageId} in state {active?.State}.");
    var notFound = Reason(ServiceBusFailureReason.MessageNotFound);
    var unknown = Math.Max(active!.SequenceNumber, scheduled) + 1000;
    await Refused("cancel of an unknown number", () => sender.CancelScheduledMessageAsync(unknown), notFound);
    await Refused("cancel of an active message", () => sender.CancelScheduledMessageAsync(active.SequenceNumber), notFound);
}

static async Task test_cancel_after_due()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    var due = DateTimeOffset.UtcNow.AddSeconds(3);
    var number = await sender.ScheduleMessageAsync(Work("due"), due);
    await Task.Delay(due - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(10));
    await Calls.Record("cancel", sender.CancelScheduledMessageAsync(number));
}

// These four cases use the AMQP library of ServiceBusClient, which hides the modes, handles, and errors of its links and
// opens a new link when one ends.
static async Task test_queue_update_ends_links()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var connection = await SignedInConnection.Open();
    var receivers = new[] { await connection.Receiver(queue), await connection.Receiver($"{queue}/$deadletterqueue") };
    var sender = await connection.Sender(queue);
    // An update with the same settings ends nothing.
    await Fixture.UpdateQueue(queue, TimeSpan.FromSeconds(30), 10);
    var ends = await Task.WhenAll(receivers.Select(receiver => SignedInConnection.End(receiver.Link!)));
    Check(ends.All(end => end == "nothing"), $"The update with the same settings ended the receivers with {string.Join(", ", ends)}.");
    await Fixture.UpdateQueue(queue, TimeSpan.FromSeconds(30), 9);
    ends = await Task.WhenAll(receivers.Select(receiver => SignedInConnection.End(receiver.Link!)));
    Check(ends.All(end => end == "amqp:link:detach-forced"), $"The update that changed a setting ended the receivers with {string.Join(", ", ends)}.");
    var sent = await SignedInConnection.Send(sender, "after");
    Check(sent == "accepted", $"The send on the open link got {sent} after the update.");
}

static async Task test_detached_link_late_settlement()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("held"));
    await using var connection = await SignedInConnection.Open();
    var session = await connection.Session();
    var first = await connection.Receiver(queue, session: session);
    var got = await first.Next(TimeSpan.FromSeconds(10));
    Check(got == "held", $"The first link got {got ?? "nothing"}.");
    var handle = first.Link!.LocalHandle;
    await first.Link.CloseAsync(TimeSpan.FromSeconds(30));
    var second = await connection.Receiver(queue, session: session);
    Check(second.Link!.LocalHandle == handle, $"The second link has the handle {second.Link.LocalHandle}, not {handle}.");
    session.SendCommand(new Disposition { Role = true, First = first.LastDelivery, Settled = true, State = new Accepted() });
    // The service reads the frames of a session in order, so it has read the settlement when it answers this attach.
    await connection.Receiver(queue, session: session);
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var peeked = await receiver.PeekMessageAsync();
    Check(peeked?.MessageId == "held", "The settlement of a delivery on a detached link removed the message.");
}

static async Task test_management_replies_settled()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var connection = await SignedInConnection.Open();
    var replies = await connection.Receiver($"{queue}/$management");
    // The library replaces the mode it asked for with the mode in the service's attach.
    var mode = replies.Link!.Settings.SettleType;
    Check(mode == SettleMode.SettleOnSend, $"The link for the replies has the mode {mode}.");
}

static async Task test_management_link_queue_delete()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var connection = await SignedInConnection.Open();
    var requests = await connection.Sender($"{queue}/$management");
    var replies = await connection.Receiver($"{queue}/$management");
    await Fixture.DeleteQueue(queue);
    foreach (var link in new AmqpLink[] { requests, replies.Link! })
    {
        var end = await SignedInConnection.End(link);
        Check(end == "amqp:not-found", $"The delete ended a management link with {end}.");
    }
}

static async Task test_renew_lock()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(10));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("renewed"));
    await sender.SendMessageAsync(Work("expired"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var renewed = await Receive(receiver, "the first message");
    var first = renewed.LockedUntil;
    await Task.Delay(TimeSpan.FromSeconds(5));
    var requested = DateTimeOffset.UtcNow;
    await Calls.Record("renew", receiver.RenewMessageLockAsync(renewed));
    var expected = requested + TimeSpan.FromSeconds(10);
    Check(renewed.LockedUntil > first, $"The renewed lock ends at {renewed.LockedUntil:O}, not after {first:O}.");
    Check((renewed.LockedUntil - expected).Duration() <= TimeSpan.FromSeconds(1),
        $"The renewed lock ends at {renewed.LockedUntil:O}, not 10 s after the request at {requested:O}.");
    var wait = first - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1);
    if (wait > TimeSpan.Zero) await Task.Delay(wait);
    await Calls.Record("complete", receiver.CompleteMessageAsync(renewed));
    var expired = await Receive(receiver, "the second message");
    wait = expired.LockedUntil - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(1);
    if (wait > TimeSpan.Zero) await Task.Delay(wait);
    await Refused("renew", () => receiver.RenewMessageLockAsync(expired), Reason(ServiceBusFailureReason.MessageLockLost));
}

static async Task test_settle_after_complete()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(10));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("settled"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the message");
    await Calls.Record("complete", receiver.CompleteMessageAsync(message));
    var lost = Reason(ServiceBusFailureReason.MessageLockLost);
    await Refused("complete", () => receiver.CompleteMessageAsync(message), lost);
    await Refused("dead-letter", () => receiver.DeadLetterMessageAsync(message), lost);
    await Refused("defer", () => receiver.DeferMessageAsync(message), lost);
    await Refused("renew", () => receiver.RenewMessageLockAsync(message), lost);
    await Calls.Record("abandon", receiver.AbandonMessageAsync(message));
    await Nothing(receiver, "After the abandon of a completed message");
}

static async Task test_defer()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(10));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("later"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the message");
    await Calls.Record("defer", receiver.DeferMessageAsync(message, new Dictionary<string, object> { ["note"] = "later" }));
    await Nothing(receiver, "After the defer");
    var peeked = await receiver.PeekMessageAsync();
    Check(peeked != null && peeked.MessageId == "later", $"The peek returned {peeked?.MessageId}.");
    Check(peeked!.State == ServiceBusMessageState.Deferred && peeked.DeliveryCount == 1,
        $"The peek shows state {peeked.State} and delivery count {peeked.DeliveryCount}.");
    Check(peeked.ApplicationProperties.TryGetValue("note", out var note) && (string)note == "later",
        "The peek doesn't show the property note=later.");
    var deferred = await receiver.ReceiveDeferredMessageAsync(message.SequenceNumber);
    Check(deferred.State == ServiceBusMessageState.Deferred && deferred.DeliveryCount == 2,
        $"The deferred message has state {deferred.State} and delivery count {deferred.DeliveryCount}.");
    Check(deferred.LockToken != Guid.Empty.ToString(), "The deferred message has no lock token.");
    await Calls.Record("abandon", receiver.AbandonMessageAsync(deferred));
    await Nothing(receiver, "After the abandon of the deferred message");
    var again = await receiver.ReceiveDeferredMessageAsync(message.SequenceNumber);
    Check(again.DeliveryCount == 3, $"The second receive of the deferred message has delivery count {again.DeliveryCount}.");
    await Calls.Record("complete", receiver.CompleteMessageAsync(again));
    await Refused("receive-deferred", () => receiver.ReceiveDeferredMessageAsync(message.SequenceNumber),
        Reason(ServiceBusFailureReason.MessageNotFound));
}

static async Task test_receive_deferred_refused()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await sender.SendMessageAsync(Work("deferred"));
    await sender.SendMessageAsync(Work("active"));
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var message = await Receive(receiver, "the message to defer");
    Check(message.MessageId == "deferred", $"The receive returned {message.MessageId}.");
    await Calls.Record("defer", receiver.DeferMessageAsync(message));
    var locked = await receiver.ReceiveDeferredMessageAsync(message.SequenceNumber);
    Check(locked.MessageId == "deferred", $"The receive of the deferred message returned {locked.MessageId}.");
    var active = await receiver.PeekMessageAsync(message.SequenceNumber + 1);
    Check(active?.MessageId == "active" && active.State == ServiceBusMessageState.Active,
        $"The peek of the active message returned {active?.MessageId} in state {active?.State}.");
    var notFound = Reason(ServiceBusFailureReason.MessageNotFound);
    await Refused("receive-deferred of an unknown number",
        () => receiver.ReceiveDeferredMessageAsync(active!.SequenceNumber + 1000), notFound);
    await Refused("receive-deferred of a locked deferred message",
        () => receiver.ReceiveDeferredMessageAsync(message.SequenceNumber), notFound);
    await Refused("receive-deferred of an active message",
        () => receiver.ReceiveDeferredMessageAsync(active!.SequenceNumber), notFound);
}

static async Task test_receive_deferred_several()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    var numbers = new List<long>();
    foreach (var id in new[] { "one", "two", "three", "four" })
    {
        await sender.SendMessageAsync(Work(id));
        var message = await Receive(receiver, id);
        await Calls.Record("defer", receiver.DeferMessageAsync(message));
        numbers.Add(message.SequenceNumber);
    }
    var withUnknown = numbers.Take(2).Append(numbers.Max() + 1000).ToArray();
    var notFound = Reason(ServiceBusFailureReason.MessageNotFound);
    await using var deleting = client.CreateReceiver(queue,
        new ServiceBusReceiverOptions { ReceiveMode = ServiceBusReceiveMode.ReceiveAndDelete, PrefetchCount = 0 });
    await Refused("receive-deferred in receive-and-delete mode", () => deleting.ReceiveDeferredMessagesAsync(withUnknown), notFound);
    await Refused("receive-deferred in peek-lock mode", () => receiver.ReceiveDeferredMessagesAsync(withUnknown), notFound);
    var both = await receiver.ReceiveDeferredMessagesAsync(numbers.Skip(2));
    Check(both.Select(message => message.MessageId).Order().SequenceEqual(new[] { "four", "three" }),
        $"The receive of both numbers returned {string.Join(", ", both.Select(message => message.MessageId))}.");
    Check(both.All(message => message.DeliveryCount == 2),
        $"The delivery counts are {string.Join(", ", both.Select(message => message.DeliveryCount))}.");
    foreach (var message in both) await Calls.Record("complete", receiver.CompleteMessageAsync(message));
}

// The synthetic tenant the driver signs in to, which it creates through the management API after
// the product starts: its tenant, application, client secret, and subscription are generated here.
sealed record SyntheticTenant(string Id, string Application, string Secret, string Subscription);

// The Azure resource group that an Azure run tests in, and an application that can use Service Bus in it.
sealed record AzureTarget(string Subscription, string Group, string Region, string Namespace, string Tenant, string Client, string Secret)
{
    // Null in a run against Azure Double.
    public static readonly AzureTarget? Current = Setting("SUBSCRIPTION") is not { } subscription ? null
        : new(subscription, Setting("GROUP")!, Setting("REGION")!, Setting("NAMESPACE")!, Setting("TENANT")!, Setting("CLIENT")!, Setting("SECRET")!);

    static string? Setting(string name) => Environment.GetEnvironmentVariable("ACCEPTANCE_AZURE_" + name);
}

// The values the driver generates. With SERVICE_BUS_SEED set to an integer, they come from that seed and
// the driver prints each name and identifier to standard error, so a run can be reproduced; otherwise they
// come from the operating system's random source.
static class Generated
{
    static readonly Random? seeded =
        int.TryParse(Environment.GetEnvironmentVariable("SERVICE_BUS_SEED"), out var seed) ? new Random(seed) : null;

    public static byte[] Bytes(int count)
    {
        if (seeded == null) return RandomNumberGenerator.GetBytes(count);
        var bytes = new byte[count];
        lock (seeded) seeded.NextBytes(bytes);
        return bytes;
    }

    public static System.Guid NewGuid() => Name(new System.Guid(Bytes(16)));

    public static T Name<T>(T value)
    {
        if (seeded != null) Console.Error.WriteLine($"generated {value}");
        return value;
    }
}

// The test's tenant, resource group, namespace, and connection string, created once.
static class Fixture
{
    public static readonly AzureLocation Location = AzureTarget.Current is { } azure ? new(azure.Region) : AzureLocation.WestUS;
    static readonly string Portal = Environment.GetEnvironmentVariable("SERVICE_BUS_PORTAL") ?? "http://127.0.0.1:7400/";
    static readonly string Arm = Environment.GetEnvironmentVariable("SERVICE_BUS_RESOURCE_MANAGER") ?? "https://localhost:7401/";
    static readonly string Authority = Environment.GetEnvironmentVariable("SERVICE_BUS_AUTHORITY") ?? "https://localhost:7402/";
    // The suite's name server knows the host name of this namespace.
    static readonly string NamespaceName = AzureTarget.Current?.Namespace ?? "sbacceptance";
    // The application ID of Azure Resource Manager, whose service principal names are the audience
    // of the token the driver requests.
    const string ResourceManagerApplication = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
    public static string Unique(string prefix) => Generated.Name(prefix + Convert.ToHexString(Generated.Bytes(4)).ToLowerInvariant());
    // A name for another namespace. In Azure it starts with the run's own name, which the report replaces.
    public static string NewNamespaceName(string suffix) =>
        AzureTarget.Current is { } azure ? azure.Namespace + suffix : Unique("sb" + suffix);
    static Task<SyntheticTenant>? tenant;
    static Task<SubscriptionResource>? subscription;
    static Task<ResourceGroupResource>? group;
    static Task<ServiceBusNamespaceResource>? space;
    static Task<string>? connection;

    public static async Task<string> SubscriptionId() => AzureTarget.Current?.Subscription ?? (await Tenant()).Subscription;

    static ResourceGroupResource AzureGroup(AzureTarget azure, string name)
    {
        var options = new ArmClientOptions();
        options.AddPolicy(new Recorder(), HttpPipelinePosition.PerRetry);
        var arm = new ArmClient(new ClientSecretCredential(azure.Tenant, azure.Client, azure.Secret), azure.Subscription, options);
        return arm.GetResourceGroupResource(ResourceGroupResource.CreateResourceIdentifier(azure.Subscription, name));
    }

    // Azure takes a while to apply the application's role. Checks that the role ends at the resource group, and returns
    // Azure's time of the first answer.
    public static async Task<DateTimeOffset> WaitForAzure()
    {
        var azure = AzureTarget.Current!;
        var waited = Stopwatch.StartNew();
        Response answer;
        while (true)
        {
            try
            {
                answer = (await AzureGroup(azure, azure.Group).GetServiceBusNamespaces().ExistsAsync(NamespaceName)).GetRawResponse();
                break;
            }
            catch (Exception error) when (error is RequestFailedException { Status: 401 or 403 } or AuthenticationFailedException &&
                waited.Elapsed < TimeSpan.FromMinutes(10))
            {
                Console.Error.WriteLine($"Waiting for the application's role: {error.GetType().Name}");
                await Task.Delay(TimeSpan.FromSeconds(10));
            }
        }
        try
        {
            await AzureGroup(azure, azure.Group + "-other").GetServiceBusNamespaces().ExistsAsync(NamespaceName);
            throw new ScenarioFailure("The application can read outside the run's resource group.");
        }
        catch (RequestFailedException error) when (error.Status == 403)
        {
        }
        return answer.Headers.Date ?? throw new ScenarioFailure("Azure's response has no Date header.");
    }

    static Task<SyntheticTenant> Tenant() => tenant ??= CreateTenant();

    static async Task<SyntheticTenant> CreateTenant()
    {
        var created = new SyntheticTenant(Generated.NewGuid().ToString(), Generated.NewGuid().ToString(),
            Convert.ToBase64String(Generated.Bytes(30)), Generated.NewGuid().ToString());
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
                ["id"] = Generated.NewGuid().ToString(),
                ["appId"] = created.Application,
                ["passwordCredentials"] = new JsonArray(new JsonObject
                {
                    ["keyId"] = Generated.NewGuid().ToString(),
                    ["secretText"] = created.Secret,
                    ["startDateTime"] = "2020-01-01T00:00:00Z",
                    ["endDateTime"] = "2099-01-01T00:00:00Z",
                }),
            }),
            ["servicePrincipals"] = new JsonArray(
                new JsonObject { ["id"] = Generated.NewGuid().ToString(), ["appId"] = created.Application },
                new JsonObject
                {
                    ["id"] = Generated.NewGuid().ToString(),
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

    static async Task<ResourceGroupResource> CreateGroup() => AzureTarget.Current is { } azure
        ? AzureGroup(azure, azure.Group)
        : (await (await Subscription()).GetResourceGroups().CreateOrUpdateAsync(WaitUntil.Completed, "sb-acceptance",
            new ResourceGroupData(Location))).Value;

    public static Task<ServiceBusNamespaceResource> Namespace() => space ??= CreateNamespace();

    static async Task<ServiceBusNamespaceResource> CreateNamespace() =>
        (await (await Group()).GetServiceBusNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, NamespaceName,
            new ServiceBusNamespaceData(Location) { Sku = new ServiceBusSku(ServiceBusSkuName.Standard) })).Value;

    public static Task<string> ConnectionString() => connection ??= ReadConnectionString();

    static async Task<string> ReadConnectionString()
    {
        var rule = (await (await Namespace()).GetServiceBusNamespaceAuthorizationRuleAsync("RootManageSharedAccessKey")).Value;
        var connection = (await rule.GetKeysAsync()).Value.PrimaryConnectionString;
        if (AzureTarget.Current != null) await WaitForNamespace(connection);
        return connection;
    }

    // A new namespace's host name and key take a while to work everywhere in Azure.
    static async Task WaitForNamespace(string connection)
    {
        var waited = Stopwatch.StartNew();
        while (true)
        {
            try
            {
                await new ServiceBusAdministrationClient(connection).GetNamespacePropertiesAsync();
                return;
            }
            catch (Exception error) when (error is ServiceBusException or RequestFailedException or UnauthorizedAccessException &&
                waited.Elapsed < TimeSpan.FromMinutes(5))
            {
                Console.Error.WriteLine($"Waiting for the new namespace: {error.GetType().Name}");
                await Task.Delay(TimeSpan.FromSeconds(5));
            }
        }
    }

    // A new queue, so no message another case left behind reaches this one.
    public static async Task<string> Queue(TimeSpan lockDuration, int maxDeliveryCount = 10,
        bool deadLetterOnExpiry = false, TimeSpan? duplicateWindow = null)
    {
        var name = Fixture.Unique("queue-");
        await CreateQueue(name, lockDuration, maxDeliveryCount, deadLetterOnExpiry, duplicateWindow);
        return name;
    }

    public static async Task CreateQueue(string name, TimeSpan lockDuration, int maxDeliveryCount = 10,
        bool deadLetterOnExpiry = false, TimeSpan? duplicateWindow = null)
    {
        var data = new ServiceBusQueueData
        {
            LockDuration = lockDuration, MaxDeliveryCount = maxDeliveryCount,
            DeadLetteringOnMessageExpiration = deadLetterOnExpiry, RequiresDuplicateDetection = duplicateWindow != null,
        };
        if (duplicateWindow is { } history) data.DuplicateDetectionHistoryTimeWindow = history;
        await (await Namespace()).GetServiceBusQueues().CreateOrUpdateAsync(WaitUntil.Completed, name, data);
    }

    // Changes the lock duration and the maximum delivery count of a queue whose other settings are the defaults.
    public static Task UpdateQueue(string name, TimeSpan lockDuration, int maxDeliveryCount) =>
        CreateQueue(name, lockDuration, maxDeliveryCount);

    public static async Task DeleteQueue(string name)
    {
        await (await (await Namespace()).GetServiceBusQueueAsync(name)).Value.DeleteAsync(WaitUntil.Completed);
    }

    public static async Task<List<string>> QueueNames()
    {
        var names = new List<string>();
        await foreach (var queue in (await Namespace()).GetServiceBusQueues().GetAllAsync()) names.Add(queue.Data.Name);
        return names;
    }

    public static ServiceBusClientOptions ClientOptions() => new()
    {
        RetryOptions = new ServiceBusRetryOptions { MaxRetries = 0, TryTimeout = TimeSpan.FromSeconds(30) },
    };

    public static async Task<ServiceBusClient> Client() => new(await ConnectionString(), ClientOptions());

    public static ServiceBusReceiverOptions PeekLock() => new() { ReceiveMode = ServiceBusReceiveMode.PeekLock, PrefetchCount = 0 };
}

// Records how each call of the running case ended, and changes nothing.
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
        // The report holds no resource name, so it gets only the kinds of the resources in the path.
        var kinds = message.Request.Uri.Path.Split('/', StringSplitOptions.RemoveEmptyEntries)
            .SkipWhile(part => part != "Microsoft.ServiceBus").Skip(1).Where((_, index) => index % 2 == 0);
        Calls.Seen.Add($"{message.Request.Method} {string.Join("/", kinds)} answered {response.Status}");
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

    public static async Task<SignedInConnection> Open(string host) =>
        new(host, await new AmqpConnectionFactory().OpenConnectionAsync(new Uri($"amqps://{host}:5671"), new SaslAnonymousHandler("MSSBCBS"), Timeout));

    // Opens a connection to the namespace of the cases, and signs in with its key.
    public static async Task<SignedInConnection> Open()
    {
        var properties = ServiceBusConnectionStringProperties.Parse(await Fixture.ConnectionString());
        var connection = await Open(properties.FullyQualifiedNamespace);
        await connection.SignIn(properties);
        return connection;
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
    public async Task<LinkReceiver> Receiver(string address, AmqpSession? session = null)
    {
        var settings = new AmqpLinkSettings
        {
            LinkName = Guid.NewGuid().ToString(), Role = true, TotalLinkCredit = 10, AutoSendFlow = true,
            Source = new Source { Address = address }, Target = new Target { Address = "acceptance" },
            SettleType = SettleMode.SettleOnDispose,
        };
        var receiver = new LinkReceiver();
        var link = new ReceivingAmqpLink(session ?? await Session(), settings);
        receiver.Link = link;
        link.RegisterMessageListener(receiver.Add);
        await link.OpenAsync(Timeout);
        return receiver;
    }

    public async Task<AmqpSession> Session()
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

    // The delivery ID of the last message.
    public uint LastDelivery { get; private set; }

    public void Add(AmqpMessage message)
    {
        LastDelivery = message.DeliveryId.Value;
        ids.Writer.TryWrite(message.Properties.MessageId.ToString()!);
    }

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
