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
    ["abandon-with-a-lost-lock"] = test_abandon_with_a_lost_lock,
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
    ["cancel-again-after-due"] = test_cancel_again_after_due,
    ["cancel-several"] = test_cancel_several,
    ["renew-lock"] = test_renew_lock,
    ["settle-after-complete"] = test_settle_after_complete,
    ["defer"] = test_defer,
    ["receive-deferred-refused"] = test_receive_deferred_refused,
    ["receive-deferred-several"] = test_receive_deferred_several,
    ["namespace-lifecycle"] = test_namespace_lifecycle,
    ["namespace-connection-string"] = test_namespace_connection_string,
    ["queue-resource-regression"] = test_queue_resource_regression,
    ["queue-messaging-regression"] = test_queue_messaging_regression,
    ["topic-resource"] = test_topic_resource,
    ["topic-refused-settings"] = test_topic_refused_settings,
    ["subscription-resource"] = test_subscription_resource,
    ["subscription-refused-settings"] = test_subscription_refused_settings,
    ["subscription-update-in-use-refused"] = test_subscription_update_in_use_refused,
    ["rule-resource"] = test_rule_resource,
    ["default-rule"] = test_default_rule,
    ["names-and-recreate"] = test_names_and_recreate,
    ["namespace-recreate"] = test_namespace_recreate,
    ["namespace-recreate-old-signature"] = test_namespace_recreate_old_signature,
    ["basic-tier"] = test_basic_tier,
    ["fan-out"] = test_fan_out,
    ["subscription-messages"] = test_subscription_messages,
    ["expiry"] = test_expiry,
    ["subscription-receive-and-delete"] = test_subscription_receive_and_delete,
    ["subscription-deferred-complete"] = test_subscription_deferred_complete,
    ["batch-and-size"] = test_batch_and_size,
    ["schedule"] = test_schedule,
    ["topic-schedule-cancel"] = test_topic_schedule_cancel,
    ["topic-duplicate-detection"] = test_topic_duplicate_detection,
    ["correlation-filter"] = test_correlation_filter,
    ["sql-system-properties"] = test_sql_system_properties,
    ["sql-missing-and-null"] = test_sql_missing_and_null,
    ["sql-text"] = test_sql_text,
    ["sql-arithmetic"] = test_sql_arithmetic,
    ["sql-numbers-and-types"] = test_sql_numbers_and_types,
    ["sql-logic"] = test_sql_logic,
    ["sql-refused-filters"] = test_sql_refused_filters,
    ["sql-refused-actions"] = test_sql_refused_actions,
    ["rule-actions"] = test_rule_actions,
    ["rule-manager"] = test_rule_manager,
    ["rule-manager-operations"] = test_rule_manager_operations,
    ["rules-arm-to-client"] = test_rules_arm_to_client,
    ["missing-entities"] = test_missing_entities,
};
// The cases an Azure run skips, each with its reason. Every other case must get the same answer from Azure.
const string notRecorded = "No run against Azure recorded this answer, so the case checks only Azure Double.";
var skippedOnAzure = new Dictionary<string, string>
{
    ["namespace-recreate-old-signature"] =
        "Azure's rule is unresolved: in one run, Azure accepted a link that relied on a signature of the deleted namespace.",
    ["entity-recreate-old-links"] =
        "Azure's rule is unresolved: in one run, the old links of a queue served a queue that was created again at once.",
    ["queue-update-ends-links"] = notRecorded,
    ["subscription-update-in-use-refused"] = notRecorded,
    ["detached-link-late-settlement"] = notRecorded,
    ["management-replies-settled"] = notRecorded,
    ["management-link-queue-delete"] = notRecorded,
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
            versions = new[] { "Azure.Identity", "Azure.ResourceManager", "Azure.ResourceManager.ServiceBus", "Azure.Messaging.ServiceBus", "Microsoft.Azure.Amqp" }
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
// It checks Azure Double's own choice, because Azure's rule is unresolved. A pass doesn't prove that the product tells the
// old and the new entity apart. The Rust test a_link_does_not_reach_an_entity_that_was_created_again_with_the_same_name
// proves that.
static async Task test_entity_recreate_old_links()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    await Topics.Subscription(topic, "s");
    var connectionString = await Fixture.ConnectionString();
    var properties = ServiceBusConnectionStringProperties.Parse(connectionString);
    await using var connection = await SignedInConnection.Open(properties.FullyQualifiedNamespace);
    await connection.SignIn(properties);
    var toQueue = await connection.Sender(queue);
    var toTopic = await connection.Sender(topicName);
    var fromQueue = await connection.Receiver(queue);
    var fromSubscription = await connection.Receiver($"{topicName}/Subscriptions/s");
    foreach (var (sender, receiver) in new[] { (toQueue, fromQueue), (toTopic, fromSubscription) })
    {
        var sent = await SignedInConnection.Send(sender, "before");
        Check(sent == "accepted", $"The send before the delete got {sent}.");
        var got = await receiver.Next(TimeSpan.FromSeconds(10));
        Check(got == "before", $"The receive before the delete returned {got ?? "nothing"}.");
    }

    // The new queue and topic come right after the deletes, normally before the product's next look at the open links.
    await Fixture.DeleteQueue(queue);
    await Fixture.CreateQueue(queue, TimeSpan.FromSeconds(30));
    var steps = new List<string> { "old link to the queue: " + await SignedInConnection.Send(toQueue, "old") };
    await topic.DeleteAsync(WaitUntil.Completed);
    await Topics.Subscription(await Topics.Topic(topicName), "s");
    steps.Add("old link to the topic: " + await SignedInConnection.Send(toTopic, "old"));

    await using var client = new ServiceBusClient(connectionString, Fixture.ClientOptions());
    foreach (var name in new[] { queue, topicName })
    {
        await using var sender = client.CreateSender(name);
        await sender.SendMessageAsync(Work("new"));
    }
    // The old receivers still have credit, so they would get a message that their links can reach.
    steps.Add("old link from the queue: " + (await fromQueue.Next(TimeSpan.FromSeconds(2)) ?? "nothing"));
    steps.Add("old link from the subscription: " + (await fromSubscription.Next(TimeSpan.FromSeconds(2)) ?? "nothing"));
    await using (var receiver = client.CreateReceiver(queue, Fixture.PeekLock()))
        steps.Add("the queue has: " + string.Join(",", (await receiver.PeekMessagesAsync(10)).Select(message => message.MessageId)));
    steps.Add("the subscription has: " + string.Join(",", (await Topics.Peek(client, topicName, "s")).Select(message => message.MessageId)));
    foreach (var link in new AmqpLink[] { toQueue, toTopic, fromQueue.Link!, fromSubscription.Link! })
        steps.Add("an old link ended with: " + await SignedInConnection.End(link));
    const string Ended = "an old link ended with: amqp:not-found";
    var expected = new[]
    {
        "old link to the queue: amqp:not-found", "old link to the topic: amqp:not-found", "old link from the queue: nothing",
        "old link from the subscription: nothing", "the queue has: new", "the subscription has: new",
        Ended, Ended, Ended, Ended,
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

static async Task<ServiceBusReceivedMessage> Receive(ServiceBusReceiver receiver, string what, TimeSpan? wait = null)
{
    var message = await Calls.Record("receive", receiver.ReceiveMessageAsync(wait ?? TimeSpan.FromSeconds(10)));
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

// ServiceBusClient names one lock in a settlement, so this case uses its AMQP library, which can send a request with two.
static async Task test_abandon_with_a_lost_lock()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(10));
    var connectionString = await Fixture.ConnectionString();
    var properties = ServiceBusConnectionStringProperties.Parse(connectionString);
    await using var client = new ServiceBusClient(connectionString, Fixture.ClientOptions());
    await using var sender = client.CreateSender(queue);
    await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
    await sender.SendMessageAsync(Work("lost"));
    var lost = await Receive(receiver, "the message whose lock expires");
    // Sign in while the first lock runs out, so that the later locks cover only the calls that need them.
    await using var connection = await SignedInConnection.Open(properties.FullyQualifiedNamespace);
    await connection.SignIn(properties);
    // The message comes again when its lock has expired, with another lock. The first lock is lost then.
    var relocked = await Receive(receiver, "the message after its lock expired", TimeSpan.FromSeconds(30));
    Check(relocked.MessageId == "lost" && relocked.LockToken != lost.LockToken, "The first lock isn't lost.");
    await sender.SendMessageAsync(Work("held"));
    var held = await Receive(receiver, "the message whose lock is held");
    Check(held.MessageId == "held", $"The message is {held.MessageId}.");
    Check(held.DeliveryCount == 1, $"The first delivery count is {held.DeliveryCount}.");
    var status = await connection.Settle(queue, "abandoned", Guid.Parse(held.LockToken), Guid.Parse(lost.LockToken));
    Check(status == 200, $"The abandon got status {status}.");
    var again = await Receive(receiver, "the message after the abandon");
    Check(again.MessageId == "held", $"The next message is {again.MessageId}.");
    Check(again.LockToken != held.LockToken, "The message has the lock of its first delivery.");
    Check(again.DeliveryCount == 1, $"The delivery count is {again.DeliveryCount}.");
    await Calls.Record("complete", receiver.CompleteMessageAsync(again));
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
    await Refused<InvalidOperationException>("second cancel of the unknown number", () => sender.CancelScheduledMessageAsync(unknown));
    await Calls.Record("cancel", sender.CancelScheduledMessageAsync(scheduled));
    await Calls.Record("second cancel", sender.CancelScheduledMessageAsync(scheduled));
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

static async Task test_cancel_again_after_due()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(queue);
    // Azure can still deliver a message canceled shortly before its time, so the first cancel comes well before.
    var due = DateTimeOffset.UtcNow.AddSeconds(25);
    var number = await sender.ScheduleMessageAsync(Work("canceled"), due);
    await Calls.Record("cancel", sender.CancelScheduledMessageAsync(number));
    await Task.Delay(due - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(10));
    await Refused("second cancel", () => sender.CancelScheduledMessageAsync(number), Reason(ServiceBusFailureReason.MessageNotFound));
    await Refused<InvalidOperationException>("third cancel", () => sender.CancelScheduledMessageAsync(number));
}

static async Task test_cancel_several()
{
    var queue = await Fixture.Queue(TimeSpan.FromSeconds(30));
    var topicName = Fixture.Unique("topic-");
    await Topics.Subscription(await Topics.Topic(topicName), "a");
    await using var client = await Fixture.Client();
    var queueDue = await CancelSeveral(client, queue, "queue");
    var topicDue = await CancelSeveral(client, topicName, "topic");
    await using var queueReceiver = client.CreateReceiver(queue, Fixture.PeekLock());
    await using var topicReceiver = client.CreateReceiver(topicName, "a", Fixture.PeekLock());
    await OnlyKept(queueReceiver, queueDue, "The queue");
    await OnlyKept(topicReceiver, topicDue, "The subscription");
}

static async Task<DateTimeOffset> CancelSeveral(ServiceBusClient client, string entity, string kind)
{
    await using var sender = client.CreateSender(entity);
    // Azure can still deliver a message canceled shortly before its time, so the cancels come well before.
    var due = DateTimeOffset.UtcNow.AddSeconds(40);
    var numbers = await sender.ScheduleMessagesAsync(new[] { Work("kept-1"), Work("kept-2"), Work("gone") }, due);
    var (one, two, gone) = (numbers[0], numbers[1], numbers[2]);
    var unknown = numbers.Max() + 1000;
    var notFound = Reason(ServiceBusFailureReason.MessageNotFound);
    await Refused($"{kind}: cancel of kept-1 and an unknown number", () => sender.CancelScheduledMessagesAsync(new[] { one, unknown }), notFound);
    await Refused<InvalidOperationException>($"{kind}: cancel of kept-1", () => sender.CancelScheduledMessageAsync(one));
    await Refused($"{kind}: cancel that names kept-2 twice", () => sender.CancelScheduledMessagesAsync(new[] { two, two }), notFound);
    await Refused<InvalidOperationException>($"{kind}: cancel of kept-2", () => sender.CancelScheduledMessageAsync(two));
    await Refused<InvalidOperationException>($"{kind}: cancel of gone and the refused number", () => sender.CancelScheduledMessagesAsync(new[] { gone, unknown }));
    await Calls.Record($"{kind}: cancel of gone", sender.CancelScheduledMessageAsync(gone));
    Check(DateTimeOffset.UtcNow < due - TimeSpan.FromSeconds(17), $"{kind}: the cancels came too late to compare.");
    return due;
}

static async Task OnlyKept(ServiceBusReceiver receiver, DateTimeOffset due, string source)
{
    var wait = due - DateTimeOffset.UtcNow;
    if (wait > TimeSpan.Zero) await Task.Delay(wait);
    var ids = new List<string>();
    while (ids.Count < 3 && await receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(ids.Count < 2 ? 30 : 5)) is { } message)
    {
        ids.Add(message.MessageId);
        await receiver.CompleteMessageAsync(message);
    }
    ids.Sort(StringComparer.Ordinal);
    Check(ids.SequenceEqual(new[] { "kept-1", "kept-2" }), $"{source} delivered {string.Join(",", ids)}.");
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

// ---- Topics, subscriptions and rules ----

static async Task test_namespace_lifecycle()
{
    var group = await Fixture.Group();
    var namespaces = group.GetServiceBusNamespaces();
    var name = Fixture.NewNamespaceName("life");
    Recorder.Seen.Clear();
    var created = (await namespaces.CreateOrUpdateAsync(WaitUntil.Completed, name,
        new ServiceBusNamespaceData(Fixture.Location) { Sku = new ServiceBusSku(ServiceBusSkuName.Standard) })).Value;
    var put = Recorder.Seen.First(seen => seen.Method == "PUT");
    Check(put.Status == 201 && put.AsyncOperation != null && put.Location != null, $"The namespace PUT answered {put.Status}.");
    Check(created.Data.Name == name && created.Data.Sku.Name == ServiceBusSkuName.Standard, "The namespace has another name or SKU.");
    var read = (await namespaces.GetAsync(name)).Value;
    Check(read.Data.Name == name, $"The namespace read is named {read.Data.Name}.");
    var listed = new List<string>();
    await foreach (var space in namespaces.GetAllAsync()) listed.Add(space.Data.Name);
    Check(listed.Contains(name), "The list of the resource group's namespaces doesn't include the namespace.");
    Recorder.Seen.Clear();
    await read.DeleteAsync(WaitUntil.Completed);
    var delete = Recorder.Seen.First(seen => seen.Method == "DELETE");
    Check(delete.Status == 202 && delete.AsyncOperation != null && delete.Location != null, $"The namespace DELETE answered {delete.Status}.");
    await ArmRefused("get after delete", () => namespaces.GetAsync(name), 404, "NamespaceNotFound");
}

static Task test_namespace_connection_string() => test_authorization_rule_list_keys();

static async Task test_queue_resource_regression()
{
    await test_queue_create();
    await test_queue_read_list_delete();
    await test_queue_settings_round_trip();
}

static async Task test_queue_messaging_regression()
{
    await test_send_receive_peek_lock();
    await test_complete_message();
    await test_abandon_redelivers();
    await test_dead_letter_explicit();
    await test_peek();
    await test_receive_and_delete();
    await test_send_batch();
    await test_schedule_due();
    await test_cancel_scheduled();
    await test_defer();
    await test_renew_lock();
    await test_missing_queue_operations();
}

// Runs a Resource Manager call that Azure refuses, and checks its status and error code, and its
// message when `message` isn't null.
static async Task ArmRefused(string call, Func<Task> action, int status, string code, string? message = null)
{
    try
    {
        await action();
    }
    catch (RequestFailedException error)
    {
        Calls.Seen.Add($"{call} failed with {error.Status} {error.ErrorCode}");
        Check(error.Status == status && error.ErrorCode == code, $"{call} failed with {error.Status} {error.ErrorCode}, not {status} {code}.");
        if (message != null)
            Check(Topics.ArmMessage(error) == message, $"{call} failed with the message: {Topics.ArmMessage(error)}");
        return;
    }
    throw new ScenarioFailure($"{call} succeeded.");
}

// Runs a client call that Azure refuses with a ServiceBusException, and checks its reason, and its
// message after the client's additions when `message` isn't null.
static async Task BusRefused(string call, Func<Task> action, ServiceBusFailureReason reason, string? message = null)
{
    try
    {
        await action();
    }
    catch (ServiceBusException error)
    {
        Calls.Seen.Add($"{call} failed with {error.Reason}");
        Check(error.Reason == reason, $"{call} failed with {error.Reason}, not {reason}.");
        if (message != null)
            Check(Topics.Plain(error.Message) == message, $"{call} failed with the message: {Topics.Plain(error.Message)}");
        return;
    }
    throw new ScenarioFailure($"{call} succeeded.");
}

static async Task test_topic_resource()
{
    var space = await Fixture.Namespace();
    var topics = space.GetServiceBusTopics();
    var first = Fixture.Unique("topic-b");
    var second = Fixture.Unique("topic-a");
    foreach (var name in new[] { first, first, second })
    {
        Recorder.Seen.Clear();
        var made = (await topics.CreateOrUpdateAsync(WaitUntil.Completed, name, new ServiceBusTopicData())).Value;
        Check(Recorder.Seen.First(seen => seen.Method == "PUT").Status == 200, "A topic PUT didn't answer 200.");
        var data = made.Data;
        Check(data.MaxMessageSizeInKilobytes == 256, $"maxMessageSizeInKilobytes is {data.MaxMessageSizeInKilobytes}.");
        Check(data.DefaultMessageTimeToLive == TimeSpan.MaxValue, $"defaultMessageTimeToLive is {data.DefaultMessageTimeToLive}.");
        Check(data.MaxSizeInMegabytes == 1024, $"maxSizeInMegabytes is {data.MaxSizeInMegabytes}.");
        Check(data.RequiresDuplicateDetection == false, "requiresDuplicateDetection isn't false.");
        Check(data.DuplicateDetectionHistoryTimeWindow == TimeSpan.FromMinutes(10), $"The window is {data.DuplicateDetectionHistoryTimeWindow}.");
        Check(data.EnableBatchedOperations == true && data.SupportOrdering == true, "Batching or ordering isn't on.");
        Check(data.SizeInBytes == 0 && data.Status == ServiceBusMessagingEntityStatus.Active, "The size or the status differs.");
        Check(data.AutoDeleteOnIdle == TimeSpan.MaxValue, $"autoDeleteOnIdle is {data.AutoDeleteOnIdle}.");
        Check(data.EnablePartitioning == false && data.EnableExpress == false, "Partitioning or express is on.");
        Check(data.SubscriptionCount == 0, $"subscriptionCount is {data.SubscriptionCount}.");
        Check(data.AccessedOn == DateTimeOffset.MinValue, $"accessedAt is {data.AccessedOn:O}.");
        Check(data.CountDetails?.ActiveMessageCount == 0 && data.CountDetails?.DeadLetterMessageCount == 0
            && data.CountDetails?.ScheduledMessageCount == 0 && data.CountDetails?.TransferMessageCount == 0
            && data.CountDetails?.TransferDeadLetterMessageCount == 0, "A count isn't 0.");
        Check(data.CreatedOn != null && data.UpdatedOn >= data.CreatedOn, "createdAt or updatedAt is missing or out of order.");
        Check(data.Location == space.Data.Location, $"The location is {data.Location}.");
        Check(data.ResourceType.ToString().Equals("Microsoft.ServiceBus/namespaces/topics", StringComparison.Ordinal), $"The type is {data.ResourceType}.");
    }
    var updated = (await topics.CreateOrUpdateAsync(WaitUntil.Completed, first, new ServiceBusTopicData
    {
        DefaultMessageTimeToLive = TimeSpan.FromDays(1), MaxSizeInMegabytes = 2048, EnableBatchedOperations = false, SupportOrdering = false,
    })).Value;
    Check(updated.Data.DefaultMessageTimeToLive == TimeSpan.FromDays(1) && updated.Data.MaxSizeInMegabytes == 2048
        && updated.Data.EnableBatchedOperations == false && updated.Data.SupportOrdering == false, "The update didn't change the settings.");
    await Topics.Subscription(updated, "s1");
    await Topics.Subscription(updated, "s2");
    Check((await topics.GetAsync(first)).Value.Data.SubscriptionCount == 2, "subscriptionCount doesn't count the subscriptions.");
    var listed = new List<string>();
    await foreach (var topic in topics.GetAllAsync()) listed.Add(topic.Data.Name);
    var ours = listed.Where(name => name == first || name == second).ToList();
    Check(ours.SequenceEqual(new[] { first, second }.OrderBy(name => name, StringComparer.Ordinal)), $"The list is {string.Join(",", ours)}.");
    await ArmRefused("get missing topic", () => topics.GetAsync("missing-topic"), 404, "EntityNotFound", "Topic does not exist");
    Recorder.Seen.Clear();
    await updated.DeleteAsync(WaitUntil.Completed);
    Check(Recorder.Seen.First(seen => seen.Method == "DELETE").Status == 200, "The topic DELETE didn't answer 200.");
    Recorder.Seen.Clear();
    await updated.DeleteAsync(WaitUntil.Completed);
    Check(Recorder.Seen.First(seen => seen.Method == "DELETE").Status == 204, "The DELETE of a missing topic didn't answer 204.");
}

static async Task test_topic_refused_settings()
{
    var space = await Fixture.Namespace();
    var topics = space.GetServiceBusTopics();
    var name = Fixture.Unique("topic-");
    var topic = await Topics.Topic(name);
    const string Gateway = "MessagingGatewayBadRequest";
    await ArmRefused("update topic to duplicate detection", () => topics.CreateOrUpdateAsync(WaitUntil.Completed, name,
        new ServiceBusTopicData { RequiresDuplicateDetection = true }), 400, Gateway,
        "SubCode=40000. The value for the requires duplicate detection property of an existing Topic cannot be changed.");
    const string Idle = "The value supplied must be between 00:05:00 and 10675199.02:48:05.4775807. Parameter name: AutoDeleteOnIdle";
    await ArmRefused("auto delete 1 minute", () => topics.CreateOrUpdateAsync(WaitUntil.Completed, Fixture.Unique("topic-"),
        new ServiceBusTopicData { AutoDeleteOnIdle = TimeSpan.FromMinutes(1) }), 400, Gateway,
        $"SubCode=40000. {Idle} Actual value was 00:01:00. ExceptionDescription: {Idle} Actual value was 00:01:00.");
    await ArmRefused("max size 1500", () => topics.CreateOrUpdateAsync(WaitUntil.Completed, Fixture.Unique("topic-"),
        new ServiceBusTopicData { MaxSizeInMegabytes = 1500 }), 400, Gateway,
        "SubCode=40000. The specified value 1500 is invalid. The property MaxSizeInMegabytes, must be one of the following values: 1024;2048;3072;4096;5120.");
    await ArmRefused("max message size", () => topics.CreateOrUpdateAsync(WaitUntil.Completed, Fixture.Unique("topic-"),
        new ServiceBusTopicData { MaxMessageSizeInKilobytes = 1024 }), 400, Gateway, "SubCode=40000. Bad Request.");
    var disabled = Fixture.Unique("topic-");
    var receiveDisabled = $"Entity 'Status' cannot be set to 'ReceiveDisabled' for '{space.Data.Name}:Topic:{disabled}'.";
    await ArmRefused("status ReceiveDisabled", () => topics.CreateOrUpdateAsync(WaitUntil.Completed, disabled,
        new ServiceBusTopicData { Status = ServiceBusMessagingEntityStatus.ReceiveDisabled }), 400, Gateway,
        $"SubCode=40000. {receiveDisabled} ExceptionDescription: {receiveDisabled}");
    await ArmRefused("bad name", () => topics.CreateOrUpdateAsync(WaitUntil.Completed, "bad name!", new ServiceBusTopicData()),
        400, "InvalidEntityName", "EntityName 'bad name!' is Invalid.");
    await ArmRefused("get missing topic", () => topics.GetAsync("missing-topic"), 404, "EntityNotFound", "Topic does not exist");
    var deleted = await Topics.Topic(Fixture.Unique("topic-"));
    await deleted.DeleteAsync(WaitUntil.Completed);
    await ArmRefused("create subscription in a deleted topic", () => deleted.GetServiceBusSubscriptions()
        .CreateOrUpdateAsync(WaitUntil.Completed, "s", new ServiceBusSubscriptionData()), 404, "MessagingGatewayNotFoundStatusCode",
        "The incoming request is not recognized as a namespace policy put request.");
}

static async Task test_subscription_resource()
{
    var topic = await Topics.Topic(Fixture.Unique("topic-"));
    var subscriptions = topic.GetServiceBusSubscriptions();
    var made = await Topics.Subscription(topic, "Beta");
    await Topics.Subscription(topic, "alpha");
    await Topics.Subscription(topic, "Gamma");
    var data = made.Data;
    Check(data.IsClientAffine == false && data.RequiresSession == false, "isClientAffine or requiresSession isn't false.");
    Check(data.LockDuration == TimeSpan.FromMinutes(1) && data.MaxDeliveryCount == 10, $"The lock is {data.LockDuration}, the count {data.MaxDeliveryCount}.");
    Check(data.DefaultMessageTimeToLive == TimeSpan.MaxValue && data.AutoDeleteOnIdle == TimeSpan.MaxValue, "A time differs from no limit.");
    Check(data.DeadLetteringOnMessageExpiration == false && data.DeadLetteringOnFilterEvaluationExceptions == true, "A dead-lettering default differs.");
    Check(data.MessageCount == 0 && data.Status == ServiceBusMessagingEntityStatus.Active && data.EnableBatchedOperations == true, "The count, status or batching differs.");
    Check(data.CountDetails?.ActiveMessageCount == 0 && data.CreatedOn != null && data.UpdatedOn != null && data.AccessedOn != null, "A count or a time is missing.");
    await subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, "Beta", new ServiceBusSubscriptionData { MaxDeliveryCount = 3 });
    var replaced = (await subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, "Beta", new ServiceBusSubscriptionData { LockDuration = TimeSpan.FromSeconds(30) })).Value;
    Check(replaced.Data.MaxDeliveryCount == 10 && replaced.Data.LockDuration == TimeSpan.FromSeconds(30), "An update didn't replace every setting.");
    var other = (await subscriptions.GetAsync("BETA")).Value;
    Check(other.Data.Name == "BETA", $"A GET with another case answers the name {other.Data.Name}.");
    var listed = new List<string>();
    await foreach (var subscription in subscriptions.GetAllAsync()) listed.Add(subscription.Data.Name);
    Check(listed.SequenceEqual(new[] { "alpha", "Beta", "Gamma" }), $"The list is {string.Join(",", listed)}.");
    var rules = new List<string>();
    await foreach (var rule in made.GetServiceBusRules().GetAllAsync()) rules.Add(rule.Data.Name);
    Check(rules.SequenceEqual(new[] { "$Default" }), $"The new subscription's rules are {string.Join(",", rules)}.");
    await ArmRefused("get missing subscription", () => subscriptions.GetAsync("missing"), 404, "SubscriptionNotFound", "Subscription does not exist");
    Recorder.Seen.Clear();
    await made.DeleteAsync(WaitUntil.Completed);
    await made.DeleteAsync(WaitUntil.Completed);
    var deletes = Recorder.Seen.Where(seen => seen.Method == "DELETE").Select(seen => seen.Status).ToList();
    Check(deletes.SequenceEqual(new[] { 200, 204 }), $"The DELETEs answered {string.Join(",", deletes)}.");
    await Topics.Subscription(topic, new string('s', 50));
    var missing = (await (await Fixture.Namespace()).GetServiceBusTopics().CreateOrUpdateAsync(WaitUntil.Completed, Fixture.Unique("topic-"), new ServiceBusTopicData())).Value;
    await missing.DeleteAsync(WaitUntil.Completed);
    var none = new List<string>();
    await foreach (var subscription in missing.GetServiceBusSubscriptions().GetAllAsync()) none.Add(subscription.Data.Name);
    Check(none.Count == 0, "A missing topic lists subscriptions.");
}

static async Task test_subscription_refused_settings()
{
    var space = await Fixture.Namespace();
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    var subscriptions = topic.GetServiceBusSubscriptions();
    const string Gateway = "MessagingGatewayBadRequest";
    await Topics.Subscription(topic, "Plain");
    await ArmRefused("subscription change session", () => subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, "Plain",
        new ServiceBusSubscriptionData { RequiresSession = true }), 400, Gateway,
        "BR0012The value for the RequiresSession property of an existing Subscription cannot be changed.");
    await ArmRefused("lock 6 minutes", () => subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, "lock",
        new ServiceBusSubscriptionData { LockDuration = TimeSpan.FromMinutes(6) }), 400, Gateway,
        "The supplied lock time exceeds the allowed maximum of '5' minutes.");
    await ArmRefused("max delivery 0", () => subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, "count",
        new ServiceBusSubscriptionData { MaxDeliveryCount = 0 }), 400, "InvalidResourceDefinitionBadRequest");
    await ArmRefused("name of 51", () => subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, new string('s', 51),
        new ServiceBusSubscriptionData()), 400, Gateway, "Value cannot be null. Parameter name: entityInfo.");
    var host = Topics.Host(await Fixture.ConnectionString());
    await ArmRefused("bad name", () => subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, "bad name!",
        new ServiceBusSubscriptionData()), 400, Gateway,
        $"'sb://{host}/{topicName}/subscriptions/bad%20name!?api-version=2024-05' contains character(s) that is not allowed by Service Bus. Entity segments can contain only letters, numbers, periods (.), hyphens (-), and underscores (_).");
    await ArmRefused("client affine", () => subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, "affine",
        new ServiceBusSubscriptionData { IsClientAffine = true }), 400, Gateway,
        "Client-Affine subscriptions are not supported in the current tier. Parameter name: IsClientAffine.");
    await ArmRefused("get missing subscription", () => subscriptions.GetAsync("missing"), 404, "SubscriptionNotFound", "Subscription does not exist");
    var plain = (await subscriptions.GetAsync("Plain")).Value;
    await plain.DeleteAsync(WaitUntil.Completed);
    await ArmRefused("create rule in a deleted subscription", () => plain.GetServiceBusRules().CreateOrUpdateAsync(WaitUntil.Completed, "r",
        Topics.Sql("1=1")), 404, "MessagingGatewayNotFoundStatusCode",
        $"The messaging entity '{space.Data.Name}:Topic:{topicName}|Plain|r' could not be found.");
}

static async Task test_subscription_update_in_use_refused()
{
    const string Refusal = "Azure Double doesn't implement Subscriptions_CreateOrUpdate with a changed setting while a receiver is open or a message is locked.";
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    var subscriptions = topic.GetServiceBusSubscriptions();
    // The lock lasts longer than the case, so it never ends by itself.
    Task<ArmOperation<ServiceBusSubscriptionResource>> Update(int count) => subscriptions.CreateOrUpdateAsync(WaitUntil.Completed, "s",
        new ServiceBusSubscriptionData { LockDuration = TimeSpan.FromMinutes(5), MaxDeliveryCount = count });
    async Task Count(int expected, string when)
    {
        var count = (await subscriptions.GetAsync("s")).Value.Data.MaxDeliveryCount;
        Check(count == expected, $"The subscription has the maxDeliveryCount {count} {when}, not {expected}.");
    }
    await Update(10);
    await using var client = await Fixture.Client();

    // An open receiver that holds no lock. It isn't in an `await using`, because closing a receiver
    // that an update just ended can time out, and that error would hide the failed check.
    var idle = client.CreateReceiver(topicName, "s", Fixture.PeekLock());
    Check(await idle.ReceiveMessageAsync(TimeSpan.FromSeconds(1)) == null, "The new subscription has a message.");
    await ArmRefused("update with an open receiver", () => Update(9), 501, "NotImplemented", Refusal);
    await Count(10, "after the refused update with an open receiver");
    await Update(10);
    await idle.DisposeAsync();
    // Closing a receiver returns before the service handles it. The service handles a connection's
    // frames in order, so an accepted send on the same connection shows that the receiver is gone.
    await using var sender = client.CreateSender(topicName);
    await sender.SendMessageAsync(Work("held"));
    // Closing that receiver is enough, because it held no lock.
    await Update(9);
    await Count(9, "after the update with no receiver");

    // A lock that a closed receiver left.
    await using (var holder = client.CreateReceiver(topicName, "s", Fixture.PeekLock()))
    {
        var held = await holder.ReceiveMessageAsync(TimeSpan.FromSeconds(10));
        Check(held?.MessageId == "held", $"The receiver got {held?.MessageId ?? "nothing"}.");
    }
    await sender.SendMessageAsync(Work("after"));
    await ArmRefused("update with a held lock", () => Update(8), 501, "NotImplemented", Refusal);
    await Count(9, "after the refused update with a held lock");
    await Update(9);
}

static async Task test_rule_resource()
{
    var topic = await Topics.Topic(Fixture.Unique("topic-"));
    var subscription = await Topics.Subscription(topic, "s");
    var rules = subscription.GetServiceBusRules();
    Recorder.Seen.Clear();
    var defaultRule = (await rules.GetAsync("$Default")).Value;
    Check(Recorder.Seen.Last().Status == 200 && defaultRule.Data.SqlFilter?.SqlExpression == "1=1", "$Default isn't the SQL filter 1=1.");
    var sql = (await rules.CreateOrUpdateAsync(WaitUntil.Completed, "sql", Topics.Sql("color = 'red'", "SET a = 1"))).Value;
    Check(sql.Data.FilterType == ServiceBusFilterType.SqlFilter && sql.Data.SqlFilter.SqlExpression == "color = 'red'"
        && sql.Data.SqlFilter.CompatibilityLevel == 20 && sql.Data.Action?.SqlExpression == "SET a = 1"
        && sql.Data.Action?.CompatibilityLevel == 20, "The SQL rule's body differs.");
    Check(sql.Data.ResourceType.ToString() == "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules", $"The type is {sql.Data.ResourceType}.");
    await rules.CreateOrUpdateAsync(WaitUntil.Completed, "notype", new ServiceBusRuleData { SqlFilter = new ServiceBusSqlFilter { SqlExpression = "a = 1" } });
    var empty = (await rules.CreateOrUpdateAsync(WaitUntil.Completed, "empty", new ServiceBusRuleData())).Value;
    Check(empty.Data.SqlFilter?.SqlExpression == "1=1", "A rule without a filter isn't 1=1.");
    var correlation = new ServiceBusRuleData { FilterType = ServiceBusFilterType.CorrelationFilter, CorrelationFilter = new ServiceBusCorrelationFilter { Subject = "s", CorrelationId = "c" } };
    var made = (await rules.CreateOrUpdateAsync(WaitUntil.Completed, "correlation", correlation)).Value;
    Check(made.Data.CorrelationFilter?.Subject == "s" && made.Data.CorrelationFilter?.CorrelationId == "c", "The correlation rule's body differs.");
    await ArmRefused("empty correlation rule", () => rules.CreateOrUpdateAsync(WaitUntil.Completed, "nothing",
        new ServiceBusRuleData { FilterType = ServiceBusFilterType.CorrelationFilter, CorrelationFilter = new ServiceBusCorrelationFilter() }),
        400, "MessagingGatewayBadRequest", "At least one system or user property must be set for a correlation filter.");
    var both = (await rules.CreateOrUpdateAsync(WaitUntil.Completed, "both", new ServiceBusRuleData
    {
        SqlFilter = new ServiceBusSqlFilter { SqlExpression = "b = 2" }, CorrelationFilter = new ServiceBusCorrelationFilter { Subject = "x" },
    })).Value;
    Check(both.Data.FilterType == ServiceBusFilterType.SqlFilter && both.Data.SqlFilter?.SqlExpression == "b = 2", "A rule with both filters didn't keep the SQL one.");
    var replaced = (await rules.CreateOrUpdateAsync(WaitUntil.Completed, "sql", correlation)).Value;
    Check(replaced.Data.FilterType == ServiceBusFilterType.CorrelationFilter, "The SQL rule wasn't replaced.");
    await ArmRefused("rule name of 51", () => rules.CreateOrUpdateAsync(WaitUntil.Completed, new string('r', 51), Topics.Sql("1=1")),
        400, "MessagingGatewayBadRequest", "The entity name 'Rule' cannot exceed '50' characters. Parameter name: entityName.");
    var names = await Topics.RuleNames(subscription);
    Check(names == "both,correlation,empty,notype,sql", $"The rules are {names}.");
    Recorder.Seen.Clear();
    await rules.CreateOrUpdateAsync(WaitUntil.Completed, "$Default", Topics.Sql("1=1"));
    Check(Recorder.Seen.Last().Status == 200, "Creating $Default again didn't answer 200.");
}

static async Task test_default_rule()
{
    var topic = await Topics.Topic(Fixture.Unique("topic-"));
    async Task<string> Listed(ServiceBusSubscriptionResource subscription)
    {
        var listed = new List<string>();
        await foreach (var rule in subscription.GetServiceBusRules().GetAllAsync())
            listed.Add($"{rule.Data.Name}={rule.Data.SqlFilter?.SqlExpression}");
        return string.Join(",", listed);
    }
    var steps = new List<string>();
    var first = await Topics.Subscription(topic, "first");
    steps.Add("new: " + await Listed(first));
    await Topics.Only(first, "r1", Topics.Sql("a = 1"));
    steps.Add("after r1: " + await Listed(first));
    await Topics.Only(first, "$Default", Topics.Sql("1=1"));
    steps.Add("after $Default is created again: " + await Listed(first));
    await Topics.Only(first, "r2", Topics.Sql("a = 2"));
    steps.Add("after r2: " + await Listed(first));
    var second = await Topics.Subscription(topic, "second");
    await Topics.Only(second, "$Default", Topics.Sql("a = 3"));
    steps.Add("after $Default is replaced: " + await Listed(second));
    await Topics.Only(second, "r1", Topics.Sql("a = 1"));
    steps.Add("after r1 on a replaced $Default: " + await Listed(second));
    var third = await Topics.Subscription(topic, "third");
    await ArmRefused("refused rule", () => Topics.Only(third, "bad", Topics.Sql("a =")), 400, "MessagingGatewayBadRequest",
        "There was an error parsing the SQL expression. [Token line=2, column=0, Token in error= , Additional details= syntax error, unexpected EOF]");
    steps.Add("after a refused rule: " + await Listed(third));
    await (await third.GetServiceBusRules().GetAsync("$Default")).Value.DeleteAsync(WaitUntil.Completed);
    steps.Add("after the last rule is deleted: " + await Listed(third));
    await topic.GetServiceBusSubscriptions().CreateOrUpdateAsync(WaitUntil.Completed, "third", new ServiceBusSubscriptionData());
    steps.Add("after an update of the subscription without rules: " + await Listed(third));
    var expected = new[]
    {
        "new: $Default=1=1", "after r1: r1=a = 1", "after $Default is created again: r1=a = 1", "after r2: r1=a = 1,r2=a = 2",
        "after $Default is replaced: ", "after r1 on a replaced $Default: r1=a = 1", "after a refused rule: $Default=1=1",
        "after the last rule is deleted: ", "after an update of the subscription without rules: ",
    };
    Check(steps.SequenceEqual(expected), $"The rules were: {string.Join(" | ", steps)}");
}

static async Task test_names_and_recreate()
{
    var space = await Fixture.Namespace();
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    var queueName = await Fixture.Queue(TimeSpan.FromSeconds(30));
    await ArmRefused("queue with a topic's name", () => space.GetServiceBusQueues().CreateOrUpdateAsync(WaitUntil.Completed, topicName,
        new ServiceBusQueueData()), 400, "MessagingGatewayBadRequest", "SubCode=40000. Bad Request.");
    await ArmRefused("topic with a queue's name", () => space.GetServiceBusTopics().CreateOrUpdateAsync(WaitUntil.Completed, queueName,
        new ServiceBusTopicData()), 400, "MessagingGatewayBadRequest", "SubCode=40000. Bad Request.");
    var upper = (await space.GetServiceBusTopics().GetAsync(topicName.ToUpperInvariant())).Value;
    Check(upper.Data.Name == topicName.ToUpperInvariant(), $"The topic read in another case is named {upper.Data.Name}.");
    var subscription = await Topics.Subscription(topic, "s");
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    await sender.SendMessageAsync(Work("old"));
    await using var receiver = client.CreateReceiver(topicName, "s", Fixture.PeekLock());
    var before = await Receive(receiver, "old");
    Check(before.MessageId == "old", $"The receive before the delete returned {before.MessageId}.");
    await subscription.DeleteAsync(WaitUntil.Completed);
    await Task.Delay(TimeSpan.FromSeconds(1));
    await BusRefused("receive on open receiver after the subscription's delete", () => receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(5)),
        ServiceBusFailureReason.MessagingEntityNotFound, $"The messaging entity '{space.Data.Name}:Topic:{topicName}|s' could not be found.");
    await Topics.Subscription(topic, "s");
    await using (var again = client.CreateReceiver(topicName, "s", Fixture.PeekLock()))
        Check(await again.ReceiveMessageAsync(TimeSpan.FromSeconds(2)) == null, "The recreated subscription has a message.");
    await topic.DeleteAsync(WaitUntil.Completed);
    await Task.Delay(TimeSpan.FromSeconds(1));
    var host = Topics.Host(await Fixture.ConnectionString());
    await BusRefused("send on open sender after the topic's delete", () => sender.SendMessageAsync(Work("lost")),
        ServiceBusFailureReason.MessagingEntityNotFound,
        $"Put token failed. status-code: 404, status-description: The messaging entity 'sb://{host}/{topicName}' could not be found.");
    await using var queueSender = client.CreateSender(queueName);
    await queueSender.SendMessageAsync(Work("old"));
    await using var queueReceiver = client.CreateReceiver(queueName, Fixture.PeekLock());
    var queued = await Receive(queueReceiver, "old");
    Check(queued.MessageId == "old", $"The receive before the queue's delete returned {queued.MessageId}.");
    await (await space.GetServiceBusQueues().GetAsync(queueName)).Value.DeleteAsync(WaitUntil.Completed);
    await Task.Delay(TimeSpan.FromSeconds(1));
    var missingQueue = $"Put token failed. status-code: 404, status-description: The messaging entity 'sb://{host}/{queueName}' could not be found.";
    await BusRefused("receive on open receiver after the queue's delete", () => queueReceiver.ReceiveMessageAsync(TimeSpan.FromSeconds(5)),
        ServiceBusFailureReason.MessagingEntityNotFound, missingQueue);
    await BusRefused("send on open sender after the queue's delete", () => queueSender.SendMessageAsync(Work("lost")),
        ServiceBusFailureReason.MessagingEntityNotFound, missingQueue);
    var recreated = await Topics.Topic(topicName);
    var count = 0;
    await foreach (var _ in recreated.GetServiceBusSubscriptions().GetAllAsync()) count++;
    Check(count == 0, $"The recreated topic has {count} subscriptions.");
    await Topics.Subscription(recreated, "s");
    await using var after = client.CreateReceiver(topicName, "s", Fixture.PeekLock());
    Check(await after.ReceiveMessageAsync(TimeSpan.FromSeconds(2)) == null, "The recreated topic has a message.");
}

static async Task test_namespace_recreate()
{
    var first = await Fixture.RecreatedNamespace("kept", "other");
    var parts = ServiceBusConnectionStringProperties.Parse(first);
    var host = parts.FullyQualifiedNamespace;
    var credential = new AzureNamedKeyCredential(parts.SharedAccessKeyName, parts.SharedAccessKey);
    await using var client = new ServiceBusClient(host, credential, Fixture.ClientOptions());
    await using (var before = client.CreateSender("kept"))
        await Calls.Record("send with the first key", before.SendMessageAsync(Work("old")));

    await Fixture.DeleteRecreatedNamespace();
    var second = ServiceBusConnectionStringProperties.Parse(await Fixture.RecreatedNamespace("kept", "other"));
    Check(second.SharedAccessKey != parts.SharedAccessKey, "The recreated namespace has the key of the first one.");
    foreach (var queue in new[] { "kept", "other" })
    {
        await using var stale = client.CreateSender(queue);
        try
        {
            await Calls.Record($"send to {queue} with the first key", stale.SendMessageAsync(Work("refused")));
        }
        catch (UnauthorizedAccessException)
        {
            continue;
        }
        throw new ScenarioFailure($"A send to {queue} with the key of the deleted namespace succeeded.");
    }

    credential.Update(second.SharedAccessKeyName, second.SharedAccessKey);
    foreach (var queue in new[] { "kept", "other" })
    {
        await using var sender = client.CreateSender(queue);
        await Calls.Record($"send to {queue} with the second key", sender.SendMessageAsync(Work("new")));
        await using var receiver = client.CreateReceiver(queue, new ServiceBusReceiverOptions { ReceiveMode = ServiceBusReceiveMode.ReceiveAndDelete });
        var ids = new List<string>();
        while (await receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(2)) is { } message) ids.Add(message.MessageId);
        Check(ids.SequenceEqual(new[] { "new" }), $"{queue} has the messages {string.Join(", ", ids)}.");
    }
}

// ServiceBusClient puts a signature on $cbs for each link, so this case uses its AMQP library, which can open a link that
// relies on a signature the connection already has. It checks Azure Double's own choice, because Azure's rule is unresolved.
static async Task test_namespace_recreate_old_signature()
{
    var first = ServiceBusConnectionStringProperties.Parse(await Fixture.RecreatedNamespace("kept", "other"));
    await using var connection = await SignedInConnection.Open(first.FullyQualifiedNamespace);
    await connection.SignIn(first);
    var steps = new List<string> { "first signature: " + await connection.Send("kept", "old") };

    await Fixture.DeleteRecreatedNamespace();
    var connectionString = await Fixture.RecreatedNamespace("kept", "other");
    var second = ServiceBusConnectionStringProperties.Parse(connectionString);
    Check(second.SharedAccessKey != first.SharedAccessKey, "The recreated namespace has the key of the first one.");
    foreach (var queue in new[] { "kept", "other" })
        steps.Add($"new link to {queue}: " + await connection.Send(queue, "refused"));
    await connection.SignIn(second);
    foreach (var queue in new[] { "kept", "other" })
        steps.Add($"second signature, {queue}: " + await connection.Send(queue, "new"));

    await using var client = new ServiceBusClient(connectionString, Fixture.ClientOptions());
    foreach (var queue in new[] { "kept", "other" })
    {
        await using var receiver = client.CreateReceiver(queue, Fixture.PeekLock());
        steps.Add($"{queue} has: " + string.Join(",", (await receiver.PeekMessagesAsync(10)).Select(message => message.MessageId)));
    }
    var expected = new[]
    {
        "first signature: accepted", "new link to kept: amqp:unauthorized-access", "new link to other: amqp:unauthorized-access",
        "second signature, kept: accepted", "second signature, other: accepted", "kept has: new", "other has: new",
    };
    Check(steps.SequenceEqual(expected), $"The steps were: {string.Join(" | ", steps)}");
}

static async Task test_basic_tier()
{
    var group = await Fixture.Group();
    var name = Fixture.NewNamespaceName("basic");
    var basic = (await group.GetServiceBusNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, name,
        new ServiceBusNamespaceData(Fixture.Location) { Sku = new ServiceBusSku(ServiceBusSkuName.Basic) })).Value;
    var refusal = $"Cannot operate on type Topic because the namespace '{name}' is using 'Basic' tier.";
    await ArmRefused("topic in Basic", () => basic.GetServiceBusTopics().CreateOrUpdateAsync(WaitUntil.Completed, "t", new ServiceBusTopicData()),
        400, "MessagingGatewayBadRequest", $"SubCode=40000. {refusal} ExceptionDescription: {refusal}");
    var count = 0;
    await foreach (var _ in basic.GetServiceBusTopics().GetAllAsync()) count++;
    Check(count == 0, $"The Basic namespace lists {count} topics.");
    await ArmRefused("get topic in Basic", () => basic.GetServiceBusTopics().GetAsync("t"), 404, "EntityNotFound", "Topic does not exist");
}

static async Task test_missing_entities()
{
    var space = await Fixture.Namespace();
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    await Topics.Subscription(topic, "s");
    var queueName = await Fixture.Queue(TimeSpan.FromSeconds(30));
    var host = Topics.Host(await Fixture.ConnectionString());
    var ns = space.Data.Name;
    var notFound = ServiceBusFailureReason.MessagingEntityNotFound;
    await using var client = await Fixture.Client();
    await using (var sender = client.CreateSender("missing-topic"))
        await BusRefused("send to missing topic", () => sender.SendMessageAsync(Work("lost")), notFound,
            $"Put token failed. status-code: 404, status-description: The messaging entity 'sb://{host}/missing-topic' could not be found.");
    await Refused<InvalidOperationException>("send to a subscription", async () =>
    {
        await using var sender = client.CreateSender($"{topicName}/Subscriptions/s");
        await sender.SendMessageAsync(Work("lost"));
    }, error => error.Message.Contains("Cannot create a message sender for a subscription", StringComparison.Ordinal));
    await using (var receiver = client.CreateReceiver(topicName, Fixture.PeekLock()))
    {
        try
        {
            await receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(5));
            throw new ScenarioFailure("A receive from a topic succeeded.");
        }
        catch (ServiceBusException error)
        {
            var message = Topics.Plain(error.Message);
            Check(error.Reason == notFound && message.StartsWith($"The messaging entity '{ns}:Topic:{topicName}|", StringComparison.Ordinal)
                && message.EndsWith("' could not be found.", StringComparison.Ordinal), $"The receive from a topic failed with {error.Reason}: {message}");
        }
    }
    await using (var receiver = client.CreateReceiver(topicName, "missing", Fixture.PeekLock()))
    {
        await BusRefused("receive from missing subscription", () => receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(5)), notFound,
            $"The messaging entity '{ns}:Topic:{topicName}|missing' could not be found.");
        // Azure closes the link, and the client reports either the reason or only that the link closed.
        try
        {
            await receiver.PeekMessageAsync();
            throw new ScenarioFailure("A peek of a missing subscription succeeded.");
        }
        catch (ServiceBusException error)
        {
            Calls.Seen.Add($"peek missing subscription failed with {error.Reason}");
            Check((AzureTarget.Current != null && error.Reason == ServiceBusFailureReason.ServiceTimeout) || (error.Reason == notFound
                && Topics.Plain(error.Message) == $"The messaging entity '{ns}:Topic:{topicName}|missing' could not be found."),
                $"The peek of a missing subscription failed with {error.Reason}: {Topics.Plain(error.Message)}");
        }
    }
    await using (var receiver = client.CreateReceiver("missing-topic", "s", Fixture.PeekLock()))
    {
        await BusRefused("receive from missing topic", () => receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(5)), notFound,
            $"Put token failed. status-code: 404, status-description: The messaging entity 'sb://{host}/missing-topic/Subscriptions/s' could not be found.");
        await BusRefused("peek missing topic", () => receiver.PeekMessageAsync(), notFound,
            $"Put token failed. status-code: 404, status-description: The messaging entity 'sb://{host}/missing-topic/Subscriptions/s/$management' could not be found.");
    }
    await using (var receiver = client.CreateReceiver(queueName, "s", Fixture.PeekLock()))
        await BusRefused("receive from a subscription of a queue", () => receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(5)), notFound,
            $"The messaging entity '{ns}:Queue:{queueName}|s' could not be found.");
    await using (var receiver = client.CreateReceiver(topicName, Fixture.PeekLock()))
        Check(await receiver.PeekMessageAsync() == null, "A peek of a topic returned a message.");
    await Refused<InvalidOperationException>("session receiver on plain subscription", () => client.AcceptSessionAsync(topicName, "s", "session-1"),
        error => error.Message.Contains("does not require sessions", StringComparison.Ordinal));
}

static async Task test_fan_out()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    await Calls.Record("send before subscriptions", sender.SendMessageAsync(Work("zero")));
    foreach (var name in new[] { "a", "b", "c" }) await Topics.Subscription(topic, name);
    var one = Work("one");
    one.Subject = "s";
    one.ContentType = "t";
    one.ApplicationProperties["k"] = 1;
    await sender.SendMessageAsync(one);
    await sender.SendMessageAsync(Work("two"));
    await sender.SendMessageAsync(Work("three"));
    await using var a = client.CreateReceiver(topicName, "a", Fixture.PeekLock());
    await using var b = client.CreateReceiver(topicName, "b", Fixture.PeekLock());
    await using var c = client.CreateReceiver(topicName, "c", Fixture.PeekLock());
    var fromA = await Receive(a, "one from a");
    var fromB = await Receive(b, "one from b");
    var got = $"a got {Topics.Describe(fromA)} | b got {Topics.Describe(fromB)}";
    const string Expected = "[one seq=1 enq=2 n=1 subject=s type=t props=k:Int32=1]";
    Check(got == $"a got {Expected} | b got {Expected}", got);
    await a.CompleteMessageAsync(fromA);
    await b.AbandonMessageAsync(fromB);
    await BusRefused("complete with another subscription's receiver", () => c.CompleteMessageAsync(fromA), ServiceBusFailureReason.MessageLockLost);
    var left = new List<string>();
    foreach (var name in new[] { "a", "b", "c" })
        left.Add($"left in {name}: " + Topics.Describe(await Topics.Drain(client, topicName, name)));
    var expected = new[]
    {
        "left in a: [two seq=2 enq=3 n=1] [three seq=3 enq=4 n=1]",
        "left in b: [one seq=1 enq=2 n=2 subject=s type=t props=k:Int32=1] [two seq=2 enq=3 n=1] [three seq=3 enq=4 n=1]",
        "left in c: [one seq=1 enq=2 n=1 subject=s type=t props=k:Int32=1] [two seq=2 enq=3 n=1] [three seq=3 enq=4 n=1]",
    };
    Check(left.SequenceEqual(expected), string.Join(" | ", left));
}

static async Task test_subscription_messages()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    await Topics.Subscription(topic, "work", new ServiceBusSubscriptionData { MaxDeliveryCount = 2 });
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    foreach (var id in new[] { "m1", "m2", "m3", "m4" }) await sender.SendMessageAsync(Work(id));
    await using var receiver = client.CreateReceiver(topicName, "work", Fixture.PeekLock());
    var steps = new List<string>();
    var m1 = await Receive(receiver, "m1");
    await receiver.DeadLetterMessageAsync(m1, "why", "because");
    steps.Add("dead-letter => " + Topics.Describe(m1));
    var m2 = await Receive(receiver, "m2");
    await receiver.DeferMessageAsync(m2);
    var deferred = await receiver.ReceiveDeferredMessageAsync(m2.SequenceNumber);
    steps.Add("defer => " + Topics.Describe(deferred));
    var m3 = await Receive(receiver, "m3");
    var until = m3.LockedUntil;
    // The lock's end is in whole milliseconds, so a renewal at once can end at the same time.
    await Task.Delay(TimeSpan.FromMilliseconds(100));
    await receiver.RenewMessageLockAsync(m3);
    Check(m3.LockedUntil > until, "The renewed lock doesn't end later.");
    steps.Add("renew => " + Topics.Describe(m3));
    var first = await Receive(receiver, "m4");
    await receiver.AbandonMessageAsync(first);
    var second = await Receive(receiver, "m4 again");
    await receiver.AbandonMessageAsync(second, new Dictionary<string, object> { ["extra"] = 1 });
    steps.Add("max delivery => " + Topics.Describe(new[] { first, second }));
    await receiver.CompleteMessageAsync(m3);
    await receiver.CompleteMessageAsync(deferred);
    steps.Add("dead letters of work => " + Topics.Describe(await Topics.Drain(client, topicName, "work", dead: true)));
    var expected = new[]
    {
        "dead-letter => [m1 seq=1 enq=1 n=1]",
        "defer => [m2 seq=2 enq=2 n=2 state=Deferred]",
        "renew => [m3 seq=3 enq=3 n=1]",
        "max delivery => [m4 seq=4 enq=4 n=1] [m4 seq=4 enq=4 n=2]",
        "dead letters of work => [m1 seq=1 enq=1 n=1 dlq=why/because/ props=DeadLetterReason:String=why,DeadLetterErrorDescription:String=because] [m4 seq=4 enq=4 n=3 dlq=MaxDeliveryCountExceeded/Message could not be consumed after 2 delivery attempts./ props=extra:Int32=1,DeadLetterReason:String=MaxDeliveryCountExceeded,DeadLetterErrorDescription:String=Message could not be consumed after 2 delivery attempts.]",
    };
    Check(steps.SequenceEqual(expected), string.Join(" | ", steps));
}

static async Task test_expiry()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    var twelveSeconds = TimeSpan.FromSeconds(12);
    await Topics.Subscription(topic, "expire", new ServiceBusSubscriptionData { DefaultMessageTimeToLive = twelveSeconds, DeadLetteringOnMessageExpiration = true });
    await Topics.Subscription(topic, "expire-drop", new ServiceBusSubscriptionData { DefaultMessageTimeToLive = twelveSeconds });
    await Topics.Subscription(topic, "own", new ServiceBusSubscriptionData { DeadLetteringOnMessageExpiration = true });
    var failing = await Topics.Subscription(topic, "failing", new ServiceBusSubscriptionData { DeadLetteringOnFilterEvaluationExceptions = false });
    await Topics.Only(failing, "fails", Topics.Sql("1 / 0 = 1"));
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    await sender.SendMessageAsync(Work("plain"));
    var shortLived = Work("short");
    shortLived.TimeToLive = TimeSpan.FromSeconds(8);
    await sender.SendMessageAsync(shortLived);
    var steps = new List<string>();
    // Azure gives a subscription its copies some time after the send. The double does it in the send.
    if (AzureTarget.Current != null) await Topics.Arrived(client, topicName, "own", 2);
    await using (var peeker = client.CreateReceiver(topicName, "own", Fixture.PeekLock()))
        steps.Add("peek before expiry: " + Topics.Describe(await peeker.PeekMessagesAsync(10)));
    await Task.Delay(TimeSpan.FromSeconds(15));
    var names = new[] { "expire", "expire-drop", "own", "failing" };
    foreach (var name in names) steps.Add($"active of {name} => " + Topics.Describe(await Topics.Drain(client, topicName, name)));
    foreach (var name in names) steps.Add($"dead letters of {name} => " + Topics.Describe(await Topics.Drain(client, topicName, name, dead: true)));
    const string Ttl = "dlq=TTLExpiredException/The message expired and was dead lettered./ props=DeadLetterReason:String=TTLExpiredException,DeadLetterErrorDescription:String=The message expired and was dead lettered.";
    var expected = new[]
    {
        "peek before expiry: [plain seq=1 enq=1 n=0] [short seq=2 enq=2 n=0 ttl=00:00:08]",
        "active of expire => ", "active of expire-drop => ", "active of own => [plain seq=1 enq=1 n=1]", "active of failing => ",
        $"dead letters of expire => [plain seq=1 enq=1 n=1 ttl=00:00:12 {Ttl}] [short seq=2 enq=2 n=1 ttl=00:00:08 {Ttl}]",
        "dead letters of expire-drop => ",
        $"dead letters of own => [short seq=2 enq=2 n=1 ttl=00:00:08 {Ttl}]",
        "dead letters of failing => ",
    };
    Check(steps.SequenceEqual(expected), string.Join(" | ", steps));
}

static async Task test_subscription_receive_and_delete()
{
    var topicName = Fixture.Unique("topic-");
    await Topics.Subscription(await Topics.Topic(topicName), "s");
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    await sender.SendMessageAsync(Work("rad-1"));
    await using (var deleting = client.CreateReceiver(topicName, "s", new ServiceBusReceiverOptions { ReceiveMode = ServiceBusReceiveMode.ReceiveAndDelete, PrefetchCount = 0 }))
        Check((await Receive(deleting, "rad-1")).MessageId == "rad-1", "The receive-and-delete receiver returned another message.");
    await using var receiver = client.CreateReceiver(topicName, "s", Fixture.PeekLock());
    await Nothing(receiver, "After a receive-and-delete");
    Check(await receiver.PeekMessageAsync() == null, "A peek after a receive-and-delete returned a message.");
}

static async Task test_subscription_deferred_complete()
{
    var topicName = Fixture.Unique("topic-");
    await Topics.Subscription(await Topics.Topic(topicName), "s");
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    await sender.SendMessageAsync(Work("d-1"));
    await using var receiver = client.CreateReceiver(topicName, "s", Fixture.PeekLock());
    var message = await Receive(receiver, "d-1");
    await Calls.Record("defer", receiver.DeferMessageAsync(message));
    var deferred = await receiver.ReceiveDeferredMessageAsync(message.SequenceNumber);
    Check(deferred.MessageId == "d-1" && deferred.State == ServiceBusMessageState.Deferred, $"The deferred receive returned {deferred.MessageId} in state {deferred.State}.");
    await Calls.Record("complete", receiver.CompleteMessageAsync(deferred));
    Check(await receiver.PeekMessageAsync() == null, "A peek after the complete returned a message.");
}

static async Task test_batch_and_size()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    foreach (var name in new[] { "a", "b" }) await Topics.Subscription(topic, name);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    using var batch = await sender.CreateMessageBatchAsync();
    Check(batch.MaxSizeInBytes == 262144, $"The batch's size limit is {batch.MaxSizeInBytes}.");
    foreach (var id in new[] { "b1", "b2", "b3" }) Check(batch.TryAddMessage(Work(id)), $"The batch didn't take {id}.");
    await Calls.Record("send batch", sender.SendMessagesAsync(batch));
    foreach (var name in new[] { "a", "b" })
    {
        var ids = string.Join(",", (await Topics.Drain(client, topicName, name)).Select(message => message.MessageId));
        Check(ids == "b1,b2,b3", $"{name} received {ids}.");
    }
    await BusRefused("send too large", () => sender.SendMessageAsync(new ServiceBusMessage(new byte[307208])), ServiceBusFailureReason.MessageSizeExceeded);
}

static async Task test_schedule()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    foreach (var name in new[] { "a", "b" }) await Topics.Subscription(topic, name);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    await sender.SendMessageAsync(Work("first"));
    foreach (var name in new[] { "a", "b" }) await Topics.Drain(client, topicName, name);
    var at = DateTimeOffset.UtcNow.AddSeconds(8);
    var later = await sender.ScheduleMessageAsync(Work("later"), at);
    Check(later == 2, $"The scheduled message has the topic's sequence number {later}.");
    var cancelled = await sender.ScheduleMessagesAsync(new[] { Work("cancelled-1"), Work("cancelled-2") }, at);
    await Calls.Record("cancel", sender.CancelScheduledMessagesAsync(cancelled));
    await BusRefused("cancel unknown", () => sender.CancelScheduledMessageAsync(999), ServiceBusFailureReason.MessageNotFound);
    foreach (var name in new[] { "a", "b" })
        await using (var peeker = client.CreateReceiver(topicName, name, Fixture.PeekLock()))
            Check(await peeker.PeekMessageAsync() == null, $"A peek of {name} before the time shows a message.");
    await Topics.Subscription(topic, "late");
    await Task.Delay(at - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(3));
    var got = new List<string>();
    foreach (var name in new[] { "a", "b", "late" })
        got.Add($"scheduled in {name} => " + Topics.Describe(await Topics.Drain(client, topicName, name)));
    // Azure returns a message that came due as Scheduled or as Active. The double always says Scheduled.
    if (AzureTarget.Current != null)
        got = got.Select(line => line.EndsWith(" state=Scheduled]") ? line : line.Replace(" n=1]", " n=1 state=Scheduled]")).ToList();
    var expected = new[]
    {
        "scheduled in a => [later seq=2 enq=5 n=1 state=Scheduled]",
        "scheduled in b => [later seq=2 enq=5 n=1 state=Scheduled]",
        "scheduled in late => [later seq=1 enq=5 n=1 state=Scheduled]",
    };
    Check(got.SequenceEqual(expected), string.Join(" | ", got));
}

static async Task test_topic_schedule_cancel()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    foreach (var name in new[] { "a", "b" }) await Topics.Subscription(topic, name);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    var at = DateTimeOffset.UtcNow.AddSeconds(5);
    var one = await sender.ScheduleMessageAsync(Work("sched-1"), at);
    var two = await sender.ScheduleMessageAsync(Work("sched-2"), at);
    Check(one != two, "The two scheduled messages have the same sequence number.");
    await Calls.Record("cancel", sender.CancelScheduledMessageAsync(two));
    await Refused("second cancel", () => sender.CancelScheduledMessageAsync(two), Reason(ServiceBusFailureReason.MessageNotFound));
    await Refused<InvalidOperationException>("third cancel", () => sender.CancelScheduledMessageAsync(two));
    await Task.Delay(TimeSpan.FromSeconds(10));
    foreach (var name in new[] { "a", "b" })
    {
        var ids = string.Join(",", (await Topics.Drain(client, topicName, name, wait: TimeSpan.FromSeconds(5))).Select(message => message.MessageId));
        Check(ids == "sched-1", $"{name} received {ids}.");
    }
}

static async Task test_topic_duplicate_detection()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName, duplicates: true);
    foreach (var name in new[] { "a", "b" }) await Topics.Subscription(topic, name);
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    await Calls.Record("send", sender.SendMessageAsync(Work("same", "first")));
    await Calls.Record("send", sender.SendMessageAsync(Work("same", "second")));
    foreach (var name in new[] { "a", "b" })
    {
        var got = await Topics.Drain(client, topicName, name);
        Check(got.Count == 1 && got[0].SequenceNumber == 1 && got[0].Body.ToString() == "first",
            $"{name} received {Topics.Describe(got)}.");
    }
}

static async Task test_correlation_filter()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    var date = new DateTime(2026, 1, 2, 3, 4, 5, DateTimeKind.Utc);
    var filters = new (string Name, ServiceBusCorrelationFilter Filter, bool Selects)[]
    {
        ("correlation", new() { CorrelationId = "c1" }, true), ("message", new() { MessageId = "full" }, true),
        ("to", new() { SendTo = "to1" }, true), ("reply", new() { ReplyTo = "reply1" }, true),
        ("subject", new() { Subject = "red" }, true), ("session", new() { SessionId = "session1" }, true),
        ("reply-session", new() { ReplyToSessionId = "rs1" }, true), ("content", new() { ContentType = "text/plain" }, true),
        ("both", new() { Subject = "red", CorrelationId = "c1" }, true),
        ("upper-correlation", new() { CorrelationId = "C1" }, false), ("upper-subject", new() { Subject = "RED" }, false),
        ("one-differs", new() { Subject = "red", CorrelationId = "c2" }, false),
        ("empty-subject", new() { Subject = "" }, false),
    };
    foreach (var (name, filter, _) in filters)
        await Topics.Only(await Topics.Subscription(topic, name), "f", new ServiceBusRuleData { FilterType = ServiceBusFilterType.CorrelationFilter, CorrelationFilter = filter });
    await Topics.Only(await Topics.Subscription(topic, "empty-to"), "f", new ServiceBusRuleData
    {
        FilterType = ServiceBusFilterType.CorrelationFilter, CorrelationFilter = new ServiceBusCorrelationFilter { SendTo = "" },
    });
    // Resource Manager can't tell an int from a long, so the typed properties are added with the
    // rule manager, whose AMQP map keeps each type.
    var typed = new (string Name, string Property, object Value, bool Selects)[]
    {
        ("text", "text", "a", true), ("text-name-case", "TEXT", "a", true), ("text-value-case", "text", "A", false),
        ("int", "int", 5, true), ("long", "long", 5L, true), ("double", "double", 2.5, true), ("bool", "bool", true, true),
        ("date", "date", date, true), ("int-as-long", "int", 5L, false), ("int-as-string", "int", "5", false),
        ("int-as-double", "int", 5.0, false), ("missing", "nope", "a", false),
    };
    await Topics.Subscription(topic, "all");
    await using var client = await Fixture.Client();
    foreach (var (name, property, value, _) in typed)
    {
        await Topics.Subscription(topic, name);
        await using var rules = client.CreateRuleManager(topicName, name);
        var filter = new CorrelationRuleFilter();
        filter.ApplicationProperties[property] = value;
        await rules.CreateRuleAsync("f", filter);
        await rules.DeleteRuleAsync("$Default");
    }
    await using var sender = client.CreateSender(topicName);
    var full = new ServiceBusMessage(BinaryData.FromString("full"))
    {
        MessageId = "full", CorrelationId = "c1", To = "to1", ReplyTo = "reply1", Subject = "red", SessionId = "session1",
        ReplyToSessionId = "rs1", ContentType = "text/plain",
    };
    full.ApplicationProperties["text"] = "a";
    full.ApplicationProperties["int"] = 5;
    full.ApplicationProperties["long"] = 5L;
    full.ApplicationProperties["double"] = 2.5;
    full.ApplicationProperties["bool"] = true;
    full.ApplicationProperties["date"] = date;
    await sender.SendMessageAsync(full);
    await sender.SendMessageAsync(Work("bare"));
    await sender.SendMessageAsync(new ServiceBusMessage(BinaryData.FromString("empty")) { MessageId = "empty", To = "", Subject = "" });
    await Topics.Arrived(client, topicName, "all", 3);
    var wrong = new List<string>();
    var emptyTo = string.Join(",", (await Topics.Take(client, topicName, "empty-to")).Select(message => message.MessageId));
    if (emptyTo != "empty") wrong.Add($"empty-to received '{emptyTo}'");
    foreach (var (name, selects) in filters.Select(f => (f.Name, f.Selects)).Concat(typed.Select(t => (t.Name, t.Selects))))
    {
        var ids = string.Join(",", (await Topics.Take(client, topicName, name)).Select(message => message.MessageId));
        if (ids != (selects ? "full" : "")) wrong.Add($"{name} received '{ids}'");
    }
    Check(wrong.Count == 0, string.Join("; ", wrong));
    const string Empty = "At least one system or user property must be set for a correlation filter.";
    var refused = await Topics.Subscription(topic, "refused");
    await ArmRefused("filter without a value", () => Topics.Only(refused, "f", new ServiceBusRuleData
    {
        FilterType = ServiceBusFilterType.CorrelationFilter, CorrelationFilter = new ServiceBusCorrelationFilter(),
    }), 400, "MessagingGatewayBadRequest", Empty);
}

// The seven messages the SQL filter scenarios send, m1 to m7.
static IEnumerable<ServiceBusMessage> SqlMessages()
{
    var m1 = Work("m1");
    m1.Subject = "subject1";
    m1.CorrelationId = "c1";
    m1.To = "to1";
    m1.ReplyTo = "r1";
    m1.ContentType = "ct";
    foreach (var (name, value) in new (string, object)[] { ("color", "red"), ("size", 10), ("price", 2.5), ("flag", true), ("big", 6000000000L),
        ("my prop", 1), ("guid", Guid.Parse("a0a0a0a0-0000-0000-0000-000000000001")) })
        m1.ApplicationProperties[name] = value;
    yield return m1;
    var m2 = Work("m2");
    m2.ApplicationProperties["color"] = "blue";
    m2.ApplicationProperties["size"] = 20L;
    m2.ApplicationProperties["flag"] = false;
    yield return m2;
    yield return Work("m3");
    var m4 = Work("m4");
    m4.ApplicationProperties["color"] = "it's";
    m4.ApplicationProperties["size"] = "10";
    yield return m4;
    var m5 = Work("m5");
    m5.ApplicationProperties["color"] = null;
    m5.ApplicationProperties["size"] = 10.0;
    yield return m5;
    var m6 = Work("m6");
    m6.ApplicationProperties["color"] = "RED";
    m6.ApplicationProperties["size"] = 10m;
    yield return m6;
    var m7 = Work("m7");
    m7.ApplicationProperties["color"] = "a%b";
    m7.ApplicationProperties["size"] = (byte)10;
    yield return m7;
}

// Creates one subscription per filter, each with the filter as its only rule, and the subscription
// all with $Default, sends m1 to m7, and once all holds them, checks what each subscription and
// its dead-letter queue got. `dead` lists the dead-lettered
// messages by description, as "m1,m2 (description); m4 (description)".
static async Task SqlCases(params (string Filter, string Received, string Dead)[] cases)
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    for (var index = 0; index < cases.Length; index++)
        await Topics.Only(await Topics.Subscription(topic, $"f{index}"), "f", Topics.Sql(cases[index].Filter));
    await Topics.Subscription(topic, "all");
    await using var client = await Fixture.Client();
    await using var sender = client.CreateSender(topicName);
    var messages = SqlMessages().ToList();
    foreach (var message in messages) await sender.SendMessageAsync(message);
    await Topics.Arrived(client, topicName, "all", messages.Count);
    var wrong = new List<string>();
    for (var index = 0; index < cases.Length; index++)
    {
        var received = Topics.Ids(await Topics.Take(client, topicName, $"f{index}"));
        var dead = await Topics.Take(client, topicName, $"f{index}", dead: true);
        var groups = string.Join("; ", dead.OrderBy(message => message.MessageId, StringComparer.Ordinal)
            .GroupBy(message => $"{message.DeadLetterReason}: {message.DeadLetterErrorDescription}")
            .Select(group => $"{string.Join(",", group.Select(message => message.MessageId))} ({group.Key.Split(": ", 2)[1]})"));
        if (dead.Any(message => message.DeadLetterReason != "FilterException")) wrong.Add($"[{cases[index].Filter}] dead-lettered with another reason");
        if (received != cases[index].Received || groups != cases[index].Dead)
            wrong.Add($"[{cases[index].Filter}] -> '{received}', dead-lettered '{groups}'");
    }
    Check(wrong.Count == 0, string.Join(" ", wrong));
}

static string Op(string op, string left, string right) => $"Operator '{op}' cannot be applied to operands of type '{left}' and '{right}'";

static Task test_sql_system_properties() => SqlCases(
    ("sys.MessageId = 'm1'", "m1", ""), ("sys.label = 'subject1'", "m1", ""), ("sys.Label = 'subject1'", "m1", ""),
    ("sys.CorrelationId = 'c1'", "m1", ""), ("sys.To = 'to1'", "m1", ""), ("sys.ReplyTo = 'r1'", "m1", ""),
    ("sys.DeliveryCount = 0", "", ""), ("sys.ContentType = 'ct'", "m1", ""), ("sys.MessageId LIKE 'm%'", Topics.All, ""),
    ("sys.SessionId IS NULL", Topics.All, ""), ("sys.Label IS NULL", "m2,m3,m4,m5,m6,m7", ""),
    ("sys.EnqueuedTimeUtc > '2020-01-01'", "", $"{Topics.All} ({Op(">", "System.DateTime", "string")})"),
    ("sys.SequenceNumber > 0", Topics.All, ""));

static Task test_sql_missing_and_null() => SqlCases(
    ("nope = 1", "", ""), ("nope = 1 AND 1 = 1", "", ""), ("NOT nope = 1", "", ""), ("color IS NULL", "m3,m5", ""),
    ("color IS NOT NULL", "m1,m2,m4,m6,m7", ""), ("EXISTS(color)", "m1,m2,m4,m5,m6,m7", ""), ("NOT EXISTS(color)", "m3", ""),
    ("nope IS NULL", Topics.All, ""), ("nope = 1 OR 1 = 1", Topics.All, ""), ("color = NULL", "m5", ""));

static Task test_sql_text()
{
    const string NotRed = "m2,m4,m5,m6,m7";
    return SqlCases(
        ("color > 'a'", "", $"m1,m2,m4,m6,m7 ({Op(">", "string", "string")}); m5 ({Op(">", "<null>", "string")})"),
        ("color LIKE '_ed'", "m1", ""), ("color = 'red'", "m1", ""), ("COLOR = 'red'", "m1", ""), ("NOT (color = 'red')", NotRed, ""),
        ("color <> 'red'", NotRed, ""), ("color NOT LIKE 'r%'", NotRed, ""), ("NOT color = 'red'", NotRed, ""), ("color LIKE 'R%'", "m6", ""),
        ("color LIKE 'r%'", "m1", ""), ("color != 'red'", NotRed, ""), ("color = 'RED'", "m6", ""), ("color LIKE 'a!%b' ESCAPE '!'", "m7", ""),
        ("color IN ('red', 'blue')", "m1,m2", ""), ("color NOT IN ('red')", NotRed, ""), ("\"my prop\" = 1", "m1", ""), ("[my prop] = 1", "m1", ""),
        ("color = 'it''s'", "m4", ""), ("user.color = 'red'", "m1", ""), ("guid = 'a0a0a0a0-0000-0000-0000-000000000001'", "m1", ""),
        ("property('color') = 'red'", "m1", ""), ("property('my prop') = 1", "m1", ""), ("p('color') = 'red'", "m1", ""));
}

static Task test_sql_arithmetic()
{
    const string Ten = "m1,m5,m6,m7";
    return SqlCases(
        ("size + 5 = 15", Ten, $"m4 ({Op("==", "string", "long")})"), ("size / 3 = 3", "m1,m7", $"m4 ({Op("/", "string", "long")})"),
        ("size - 5 = 5", Ten, $"m4 ({Op("-", "string", "long")})"), ("size * 2 = 20", Ten, $"m4 ({Op("*", "string", "long")})"),
        ("size % 3 = 1", Ten, $"m4 ({Op("%", "string", "long")})"), ("-size = -10", Ten, "m4 (Operator '-' cannot be applied to operand of type 'string')"),
        ("size + 'a' = 'x'", "", ""), ("size / 0 = 1", "", $"m1,m2,m6,m7 (Attempted to divide by zero.); m4 ({Op("/", "string", "long")})"),
        ("color + 'x' = 'redx'", "m1", ""), ("price + size = 12.5", "m1", ""));
}

static async Task test_sql_numbers_and_types()
{
    var refusing = await Topics.Subscription(await Topics.Topic(Fixture.Unique("topic-")), "s");
    await ArmRefused("filter that is one property", () => Topics.Only(refusing, "f", Topics.Sql("flag")), 400, "MessagingGatewayBadRequest",
        Parse(2, 0, "", "syntax error, unexpected EOF"));
    var stringLong = $"m4 ({Op("==", "string", "long")})";
    await SqlCases(
        ("size = 10", "m1,m5,m6,m7", stringLong),
        ("size = '10'", "m4", $"m1 ({Op("==", "int", "string")}); m2 ({Op("==", "long", "string")}); m5 ({Op("==", "double", "string")}); m6 ({Op("==", "decimal", "string")}); m7 ({Op("==", "byte", "string")})"),
        ("size >= 10", "m1,m2,m5,m6,m7", $"m4 ({Op(">=", "string", "long")})"),
        ("size = 10.0", "m1,m5,m7", $"m4 ({Op("==", "string", "double")}); m6 ({Op("==", "decimal", "double")})"),
        ("size < 15", "m1,m5,m6,m7", $"m4 ({Op("<", "string", "long")})"), ("size > 5", "m1,m2,m5,m6,m7", $"m4 ({Op(">", "string", "long")})"),
        ("color > 5", "", $"m1,m2,m4,m6,m7 ({Op(">", "string", "long")})"), ("size LIKE '1%'", "m1,m4,m5,m6,m7", ""),
        ("price = 2.5", "m1", ""), ("flag = TRUE", "m1", ""), ("price > 2", "m1", ""), ("flag = true", "m1", ""),
        ("size IN (10, 20)", "m1,m2,m5,m6,m7", stringLong), ("NOT flag = FALSE", "m1", ""),
        ("flag = 1", "", $"m1,m2 ({Op("==", "bool", "long")})"), ("big > 5000000000", "m1", ""), ("1 = 0", "", ""), ("1 = 1", Topics.All, ""));
}

static Task test_sql_logic()
{
    var stringLong = $"m4 ({Op("==", "string", "long")})";
    return SqlCases(
        ("color = 'red' AND size = 10", "m1", ""), ("color = 'blue' OR color = 'red' AND size = 99", "m2", ""),
        ("color = 'red' OR size = 20", "m1,m2", stringLong), ("NOT color = 'red' AND size = 20", "m2", stringLong),
        ("color = 'red' OR size / 0 = 1", "m1", $"m2,m6,m7 (Attempted to divide by zero.); m4 ({Op("/", "string", "long")})"));
}

// The message of the refusal of a filter whose SQL Azure can't parse.
static string Parse(int line, int column, string token, string details) =>
    $"There was an error parsing the SQL expression. [Token line={line}, column={column}, Token in error= {token}, Additional details= {details}]";

static async Task RuleCases(bool actions, params (string Expression, string? Refusal)[] cases)
{
    var topic = await Topics.Topic(Fixture.Unique("topic-"));
    var subscription = await Topics.Subscription(topic, "s");
    var rules = subscription.GetServiceBusRules();
    var wrong = new List<string>();
    var eof = Parse(2, 0, "", "syntax error, unexpected EOF");
    for (var index = 0; index < cases.Length; index++)
    {
        var (expression, refusal) = cases[index];
        var data = actions ? Topics.Sql("1=1", expression) : Topics.Sql(expression);
        try
        {
            await rules.CreateOrUpdateAsync(WaitUntil.Completed, $"r{index}", data);
            if (refusal != null) wrong.Add($"[{expression}] was accepted");
        }
        catch (RequestFailedException error)
        {
            var got = $"{error.Status} {error.ErrorCode}: {Topics.ArmMessage(error)}";
            var expected = refusal == "EOF" ? $"400 MessagingGatewayBadRequest: {eof}" : refusal;
            if (got != expected) wrong.Add($"[{expression}] -> {got}");
        }
    }
    Check(wrong.Count == 0, string.Join(" | ", wrong));
}

static Task test_sql_refused_filters()
{
    const string Bad = "400 MessagingGatewayBadRequest: ";
    return RuleCases(false,
        ("", "400 RequestJsonDeserializationFailure: Failed to deserialize input. Got error message: Value cannot be null. Parameter name: sqlExpression"),
        ("color LIKE '%' ESCAPE 'ab'", null), ("color =", "EOF"),
        ("color LIKE 5", Bad + "Expression of type 'System.Int64' cannot be used for parameter of type 'System.Object' of method 'System.Nullable`1[System.Boolean] LikeMethod(System.Object, System.Object, System.Object)'"),
        ("color = 'red", Bad + Parse(2, 0, "", "The string (red) was not terminated properly.")),
        ("color == 'red'", Bad + Parse(1, 7, "=", "syntax error, unexpected EQ")),
        ("sys.Nope = 1", Bad + "The specified property Nope does not exist, or it is not a gettable property of the Microsoft.ServiceBus.Messaging.BrokeredMessage class. Parameter name: qualifiedPropertyName"),
        ("color IN ()", Bad + Parse(1, 10, ")", "syntax error, unexpected ')'")), ("color", "EOF"), (" ", "EOF"), ("color = \"red\"", null),
        ("= 1", Bad + Parse(1, 0, "=", "syntax error, unexpected EQ")), ("color IN (1, 'a')", null), ("sys.label = 'x'", null), ("NOT color", "EOF"),
        ("foo.bar = 1", Bad + Parse(1, 4, "bar", "The specified scope (foo) is not supported.")), ("1", "EOF"),
        ("sys.Subject = 'x'", Bad + "The specified property Subject does not exist, or it is not a gettable property of the Microsoft.ServiceBus.Messaging.BrokeredMessage class. Parameter name: qualifiedPropertyName"),
        ("user.color = 'red'", null),
        ("color BETWEEN 1 AND 2", Bad + Parse(1, 6, "BETWEEN", "'BETWEEN' is a reserved keyword. Use a delimited identifier if you intended to use a reserved keyword as a property name.")),
        ("newid() = 'x'", null), ("TRUE", "EOF"), ("property(color) = 1", null),
        ("nope(color) = 1", Bad + "The specified function name (nope) is unknown. Make sure the function name is correct."), ("p('color') = 1", null),
        ("color = @x", Bad + "A parameter (@x) used in the expression specified in SqlExpression is missing from the Parameters property."),
        ("a = 1; b = 2", Bad + Parse(1, 5, ";", "Unrecognized character. ';'")), ("SET a = 1", Bad + Parse(1, 0, "SET", "syntax error, unexpected SET")),
        ("my-prop = 1", null), ("a = 1e400", Bad + Parse(1, 4, "1e400", "Value was either too large or too small for a Double.")),
        ("\"my prop\" = 1", null), ("[my prop] = 1", null), ("a = 0x1F", Bad + Parse(1, 5, "x1F", "syntax error, unexpected IDENTIFIER")),
        ("a = 99999999999999999999", Bad + Parse(1, 4, "99999999999999999999", "Value was either too large or too small for an Int64.")),
        ("a = '" + new string('y', 1100) + "'", "400 RequestJsonDeserializationFailure: Failed to deserialize input. Got error message: The length of the filter statement is 1106, which exceeds the maximum length of 1024 Parameter name: sqlExpression"),
        ("NOT EXISTS(color)", null), ("EXISTS color", Bad + Parse(1, 7, "color", "syntax error, unexpected IDENTIFIER, expecting '('")),
        ("EXISTS(color)", null), ("a = 1 AND", "EOF"), ("(a = 1", Bad + Parse(2, 0, "", "syntax error, unexpected EOF, expecting ')', or AND, or OR")),
        ("a <> 1 OR b != 2", null), ("-- comment\na = 1", Bad + Parse(2, 0, "a", "syntax error, unexpected IDENTIFIER")), ("a = NULL", null),
        ("a IS NOT NULL", null), ("a = '" + new string('x', 994) + "'", null));
}

static Task test_sql_refused_actions()
{
    const string Bad = "400 MessagingGatewayBadRequest: ";
    static string Settable(string name) =>
        Bad + $"The specified property ({name}) does not exist or it is not a settable property of the Microsoft.ServiceBus.Messaging.BrokeredMessage class. Parameter name: property";
    return RuleCases(true,
        ("SET", Bad + Parse(2, 0, "", "syntax error, unexpected EOF, expecting IDENTIFIER, or DELIMITED_IDENTIFIER")), ("SET sys.MessageId = 'x'", null),
        ("SET sys.Label = 'x'", null), ("SET a = 1, b = 2", Bad + Parse(1, 9, ",", "Unrecognized character. ','")),
        ("", Bad + "The property 'SqlExpression' is null or empty."), ("SET a = 1; SET b = 'x'", null),
        ("SET a", Bad + Parse(2, 0, "", "syntax error, unexpected EOF, expecting '='")), ("REMOVE sys.Label", null), ("REMOVE a", null),
        ("SET a = 1 SET b = 2", null), ("SET a = 1", null),
        ("REMOVE", Bad + Parse(2, 0, "", "syntax error, unexpected EOF, expecting IDENTIFIER, or DELIMITED_IDENTIFIER")),
        ("SET sys.SequenceNumber = 1", Settable("SequenceNumber")), ("SET a = b + 1", null), ("SET sys.Nope = 1", Settable("Nope")),
        ("SET sys.EnqueuedTimeUtc = 1", Settable("EnqueuedTimeUtc")),
        ("a = 1", Bad + Parse(1, 0, "a", "syntax error, unexpected IDENTIFIER, expecting SET, or REMOVE")), ("SET a = color + 'x'", null),
        ("SET a = 1;", null), ("SET a = newid()", null), ("SET sys.TimeToLive = '00:01:00'", null), ("SET user.a = 1", null), ("SET a = NULL", null));
}

static async Task test_rule_actions()
{
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    var single = new[]
    {
        "SET a = 1", "SET sys.Label = 'new'", "REMOVE color", "SET sys.CorrelationId = 'new'", "SET a = 1; SET b = 'x'",
        "SET sys.ContentType = 'new'", "SET a = newid()", "SET size = size + 1", "SET sys.To = 'new'", "SET sys.MessageId = 'new'",
        "SET sys.ReplyTo = 'new'", "SET size = size + 1; SET size = size * 2", "SET a = nope + 1", "SET a = size / 0", "SET a = 2.5",
        "SET a = sys.MessageId", "SET a = TRUE", "SET \"my prop\" = 1", "SET COLOR = 'other'", "SET a = NULL", "SET a = color + '-x'",
        "SET color = 5; SET a = color",
    };
    for (var index = 0; index < single.Length; index++)
        await Topics.Only(await Topics.Subscription(topic, $"a{index}"), "r", Topics.Sql("1=1", single[index]));
    var listed = new List<string>();
    var noRules = await Topics.Subscription(topic, "no-rules");
    listed.Add("rules of no-rules after creating them: " + await Topics.RuleNames(noRules));
    await (await noRules.GetServiceBusRules().GetAsync("$Default")).Value.DeleteAsync(WaitUntil.Completed);
    var groups = new (string Name, (string Name, string Filter, string? Action)[] Rules)[]
    {
        ("two-plain", new[] { ("r1", "1=1", (string?)null), ("r2", "color='red'", null) }),
        ("two-actions", new[] { ("r1", "1=1", (string?)"SET a = 1"), ("r2", "color='red'", "SET b = 2") }),
        ("action-and-plain", new[] { ("r1", "1=1", (string?)"SET a = 1"), ("r2", "color='red'", null), ("r3", "size=10", null) }),
        ("same-actions", new[] { ("r1", "1=1", (string?)"SET a = 1"), ("r2", "1=1", "SET a = 1") }),
    };
    await using var client = await Fixture.Client();
    foreach (var (name, rules) in groups)
    {
        var subscription = await Topics.Subscription(topic, name);
        foreach (var (rule, filter, action) in rules) await Topics.Only(subscription, rule, Topics.Sql(filter, action));
        listed.Add($"rules of {name} after creating them: " + await Topics.RuleNames(subscription));
    }
    var withDefault = await Topics.Subscription(topic, "with-default");
    await using (var manager = client.CreateRuleManager(topicName, "with-default"))
        await manager.CreateRuleAsync(new CreateRuleOptions("r1", new SqlRuleFilter("1=1")) { Action = new SqlRuleAction("SET a = 1") });
    listed.Add("rules of with-default after creating them: " + await Topics.RuleNames(withDefault));
    var expectedRules = new[]
    {
        "rules of no-rules after creating them: $Default", "rules of two-plain after creating them: r1,r2",
        "rules of two-actions after creating them: r1,r2", "rules of action-and-plain after creating them: r1,r2,r3",
        "rules of same-actions after creating them: r1,r2", "rules of with-default after creating them: $Default,r1",
    };
    Check(listed.SequenceEqual(expectedRules), string.Join(" | ", listed));
    await using var sender = client.CreateSender(topicName);
    var m = Work("m");
    m.Subject = "old";
    m.ApplicationProperties["color"] = "red";
    m.ApplicationProperties["size"] = 10;
    await sender.SendMessageAsync(m);
    // The rule of a0 selects every message.
    await Topics.Arrived(client, topicName, "a0", 1);
    async Task<string> Result(string subscription) =>
        Topics.Describe(await Topics.Take(client, topicName, subscription)) + " | dead " + Topics.Describe(await Topics.Take(client, topicName, subscription, dead: true));
    const string Base = "m seq=1 enq=1 n=1 subject=old";
    const string Props = "color:String=red,size:Int32=10";
    string Copy(string extra = "", string props = Props + ",RuleName:String=r") => $"[{Base}{extra} props={props}] | dead ";
    var expected = new[]
    {
        Copy(props: Props + ",RuleName:String=r,a:Int64=1"),
        $"[m seq=1 enq=1 n=1 subject=new props={Props},RuleName:String=r] | dead ",
        Copy(props: "size:Int32=10,RuleName:String=r"),
        Copy(" corr=new"),
        Copy(props: Props + ",RuleName:String=r,a:Int64=1,b:String=x"),
        Copy(" type=new"),
        Copy(props: Props + ",RuleName:String=r,a:Guid=<guid>"),
        Copy(props: "color:String=red,size:Int32=11,RuleName:String=r"),
        Copy(" to=new"),
        Copy(),
        Copy(" replyTo=new"),
        Copy(props: "color:String=red,size:Int32=22,RuleName:String=r"),
        Copy(props: Props + ",RuleName:String=r,a:="),
        $" | dead [{Base} dlq=RuleActionException/Attempted to divide by zero./ props={Props},RuleName:String=r,DeadLetterSource:String=FilteringEngine,DeadLetterReason:String=RuleActionException,DeadLetterErrorDescription:String=Attempted to divide by zero.]",
        Copy(props: Props + ",RuleName:String=r,a:Double=2.5"),
        Copy(props: Props + ",RuleName:String=r,a:String=m"),
        Copy(props: Props + ",RuleName:String=r,a:Boolean=True"),
        Copy(props: Props + ",RuleName:String=r,my prop:Int64=1"),
        Copy(props: "color:String=other,size:Int32=10,RuleName:String=r"),
        Copy(props: Props + ",RuleName:String=r,a:="),
        Copy(props: Props + ",RuleName:String=r,a:String=red-x"),
        Copy(props: "color:String=5,size:Int32=10,RuleName:String=r,a:String=5"),
    };
    var wrong = new List<string>();
    for (var index = 0; index < single.Length; index++)
    {
        var got = await Result($"a{index}");
        if (got != expected[index]) wrong.Add($"result {single[index]} => {got}");
    }
    var plain = $"[{Base} props={Props}]";
    var grouped = new (string Name, string Expected)[]
    {
        ("no-rules", " | dead "),
        ("two-plain", $"{plain} | dead "),
        ("two-actions", $"[{Base} props={Props},RuleName:String=r2,b:Int64=2] [m seq=2 enq=1 n=1 subject=old props={Props},RuleName:String=r1,a:Int64=1] | dead "),
        ("action-and-plain", $"{plain} [m seq=2 enq=1 n=1 subject=old props={Props},RuleName:String=r1,a:Int64=1] | dead "),
        ("with-default", $"{plain} [m seq=2 enq=1 n=1 subject=old props={Props},RuleName:String=r1,a:Int64=1] | dead "),
        ("same-actions", $"[{Base} props={Props},RuleName:String=r2,a:Int64=1] [m seq=2 enq=1 n=1 subject=old props={Props},RuleName:String=r1,a:Int64=1] | dead "),
    };
    foreach (var (name, want) in grouped)
    {
        var got = await Result(name);
        if (got != want) wrong.Add($"result {name} => {got}");
    }
    Check(wrong.Count == 0, string.Join(" || ", wrong));
}

static async Task<string> ManagerRules(ServiceBusRuleManager manager)
{
    var rules = new List<string>();
    await foreach (var rule in manager.GetRulesAsync()) rules.Add($"{rule.Name} filter={rule.Filter} action={rule.Action}");
    return string.Join("; ", rules);
}

static async Task test_rule_manager()
{
    var space = await Fixture.Namespace();
    var topicName = Fixture.Unique("topic-");
    var topic = await Topics.Topic(topicName);
    var subscription = await Topics.Subscription(topic, "s");
    await using var client = await Fixture.Client();
    await using var manager = client.CreateRuleManager(topicName, "s");
    var initial = await ManagerRules(manager);
    Check(initial == "$Default filter=TrueRuleFilter action=", $"The list of a new subscription is: {initial}");
    await manager.CreateRuleAsync(new CreateRuleOptions("sql", new SqlRuleFilter("color = 'red'")) { Action = new SqlRuleAction("SET a = 1") });
    var correlation = new CorrelationRuleFilter { Subject = "s" };
    correlation.ApplicationProperties["n"] = "5";
    correlation.ApplicationProperties["t"] = "x";
    await manager.CreateRuleAsync("corr", correlation);
    await manager.CreateRuleAsync("true", new TrueRuleFilter());
    await manager.CreateRuleAsync("false", new FalseRuleFilter());
    const string Unable = "The service was unable to process the request; please retry the operation.";
    var withParameter = new SqlRuleFilter("color = @c");
    withParameter.Parameters["@c"] = "red";
    await BusRefused("add with parameter", () => manager.CreateRuleAsync("param", withParameter), ServiceBusFailureReason.GeneralError, Unable);
    var exists = ServiceBusFailureReason.MessagingEntityAlreadyExists;
    await BusRefused("add duplicate name", () => manager.CreateRuleAsync("sql", new TrueRuleFilter()), exists,
        $"The messaging entity '{space.Data.Name}:Topic:{topicName}|s|sql' already exists.");
    await BusRefused("add duplicate name other case", () => manager.CreateRuleAsync("SQL", new TrueRuleFilter()), exists,
        $"The messaging entity '{space.Data.Name}:Topic:{topicName}|s|SQL' already exists.");
    await BusRefused("add bad sql", () => manager.CreateRuleAsync("bad", new SqlRuleFilter("color =")), ServiceBusFailureReason.GeneralError, Unable);
    await BusRefused("add bad action", () => manager.CreateRuleAsync(new CreateRuleOptions("bad", new TrueRuleFilter()) { Action = new SqlRuleAction("SET") }),
        ServiceBusFailureReason.GeneralError, Unable);
    var rules = "corr filter=CorrelationRuleFilter: sys.Label = 's' AND n = '5' AND t = 'x' action=; false filter=SqlRuleFilter: 1=0 action=; sql filter=SqlRuleFilter: color = 'red' action=SqlRuleAction: SET a = 1; true filter=SqlRuleFilter: 1=1 action=";
    var listed = await ManagerRules(manager);
    Check(listed == "$Default filter=TrueRuleFilter action=; " + rules, $"The list after the adds is: {listed}");
    await BusRefused("remove missing", () => manager.DeleteRuleAsync("missing"), ServiceBusFailureReason.MessagingEntityNotFound,
        $"The messaging entity '{space.Data.Name}:Topic:{topicName}|s|missing' could not be found.");
    await manager.DeleteRuleAsync("$Default");
    listed = await ManagerRules(manager);
    Check(listed == rules, $"The list after removing $Default is: {listed}");
    await using (var missing = client.CreateRuleManager(topicName, "missing"))
        await BusRefused("list of missing subscription", async () => await ManagerRules(missing), ServiceBusFailureReason.MessagingEntityNotFound,
            $"The messaging entity '{space.Data.Name}:Topic:{topicName}|missing' could not be found.");
    var host = Topics.Host(await Fixture.ConnectionString());
    await using (var missingTopic = client.CreateRuleManager("missing-topic", "s"))
        await BusRefused("add in missing topic", () => missingTopic.CreateRuleAsync("r", new TrueRuleFilter()), ServiceBusFailureReason.MessagingEntityNotFound,
            $"Put token failed. status-code: 404, status-description: The messaging entity 'sb://{host}/missing-topic/Subscriptions/s/$management' could not be found.");
    var count = 0;
    await foreach (var _ in subscription.GetServiceBusRules().GetAllAsync()) count++;
    Check(count == 4, $"Resource Manager shows {count} rules.");
}

static async Task test_rule_manager_operations()
{
    var topicName = Fixture.Unique("topic-");
    await Topics.Subscription(await Topics.Topic(topicName), "s");
    await using var client = await Fixture.Client();
    await using var manager = client.CreateRuleManager(topicName, "s");
    var steps = new List<string> { await ManagerRules(manager) };
    await manager.CreateRuleAsync("red", new SqlRuleFilter("color = 'red'"));
    steps.Add(await ManagerRules(manager));
    await manager.DeleteRuleAsync("$Default");
    steps.Add(await ManagerRules(manager));
    var expected = new[]
    {
        "$Default filter=TrueRuleFilter action=",
        "$Default filter=TrueRuleFilter action=; red filter=SqlRuleFilter: color = 'red' action=",
        "red filter=SqlRuleFilter: color = 'red' action=",
    };
    Check(steps.SequenceEqual(expected), string.Join(" | ", steps));
}

static async Task test_rules_arm_to_client()
{
    var topicName = Fixture.Unique("topic-");
    var subscription = await Topics.Subscription(await Topics.Topic(topicName), "s");
    await Topics.Only(subscription, "arm-sql", Topics.Sql("color = 'red'", "SET a = 1"));
    await Topics.Only(subscription, "arm-corr", new ServiceBusRuleData
    {
        FilterType = ServiceBusFilterType.CorrelationFilter, CorrelationFilter = new ServiceBusCorrelationFilter { Subject = "s" },
    });
    await using var client = await Fixture.Client();
    await using var manager = client.CreateRuleManager(topicName, "s");
    var rules = new Dictionary<string, RuleProperties>();
    await foreach (var rule in manager.GetRulesAsync()) rules[rule.Name] = rule;
    Check(rules.TryGetValue("arm-sql", out var sql) && sql.Filter is SqlRuleFilter { SqlExpression: "color = 'red'" }
        && sql.Action is SqlRuleAction { SqlExpression: "SET a = 1" }, "arm-sql doesn't show with its filter and action.");
    Check(rules.TryGetValue("arm-corr", out var corr) && corr.Filter is CorrelationRuleFilter { Subject: "s" }, "arm-corr doesn't show with its subject.");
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
        var credentialOptions = new ClientSecretCredentialOptions
        {
            AuthorityHost = new Uri(Authority),
#if AZURE_DOUBLE_TEST
            // WARNING: Don't keep this setting in production code. It turns off authority
            // validation, so the client doesn't confirm that its sign-in server is a genuine
            // Microsoft one. It's off here only because the client can't validate Azure
            // Double's authority:
            // https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
            // and https://github.com/Azure/double/issues/986
            DisableInstanceDiscovery = true,
#endif
        };
        var credential = new ClientSecretCredential(created.Id, created.Application, created.Secret, credentialOptions);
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

    // The suite's name server also knows the host name of this namespace.
    static readonly string RecreatedName = AzureTarget.Current == null ? "sbrecreate" : NewNamespaceName("again");

    // The connection string of a namespace that a case deletes and creates again.
    public static async Task<string> RecreatedNamespace(params string[] queues)
    {
        var made = (await (await Group()).GetServiceBusNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, RecreatedName,
            new ServiceBusNamespaceData(Location) { Sku = new ServiceBusSku(ServiceBusSkuName.Standard) })).Value;
        foreach (var queue in queues)
            await made.GetServiceBusQueues().CreateOrUpdateAsync(WaitUntil.Completed, queue, new ServiceBusQueueData());
        var rule = (await made.GetServiceBusNamespaceAuthorizationRuleAsync("RootManageSharedAccessKey")).Value;
        var connection = (await rule.GetKeysAsync()).Value.PrimaryConnectionString;
        if (AzureTarget.Current != null) await WaitForNamespace(connection);
        return connection;
    }

    public static async Task DeleteRecreatedNamespace() =>
        await (await (await Group()).GetServiceBusNamespaceAsync(RecreatedName)).Value.DeleteAsync(WaitUntil.Completed);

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

    // Opens a new link, sends one message on it, and returns "accepted" or the condition of the error.
    public async Task<string> Send(string address, string id)
    {
        SendingAmqpLink link;
        try
        {
            link = await Sender(address);
        }
        catch (Exception error) when (Condition(error) is { } condition)
        {
            return condition;
        }
        return await Send(link, id);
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

    // Asks the $management node of an entity to settle the messages with these locks, and returns the status it answers.
    public async Task<int> Settle(string address, string disposition, params Guid[] locks)
    {
        var link = new RequestResponseAmqpLink("entity-mgmt", await Session(), $"{address}/$management", new Fields());
        await link.OpenAsync(Timeout);
        using var request = AmqpMessage.Create(new AmqpValue
        {
            Value = new AmqpMap { [new MapKey("disposition-status")] = disposition, [new MapKey("lock-tokens")] = locks },
        });
        request.ApplicationProperties.Map["operation"] = "com.microsoft:update-disposition";
        using var response = await link.RequestAsync(request, Timeout);
        return (int)response.ApplicationProperties.Map["statusCode"];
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

// Topics, subscriptions and rules that a case creates for itself, and the forms in which the cases
// compare what Azure answers.
static class Topics
{
    public const string All = "m1,m2,m3,m4,m5,m6,m7";

    // A new topic, so no message another case left behind reaches it.
    public static async Task<ServiceBusTopicResource> Topic(string name, bool duplicates = false)
    {
        var data = new ServiceBusTopicData();
        if (duplicates)
        {
            data.RequiresDuplicateDetection = true;
            data.DuplicateDetectionHistoryTimeWindow = TimeSpan.FromMinutes(1);
        }
        return (await (await Fixture.Namespace()).GetServiceBusTopics().CreateOrUpdateAsync(WaitUntil.Completed, name, data)).Value;
    }

    public static async Task<ServiceBusSubscriptionResource> Subscription(ServiceBusTopicResource topic, string name, ServiceBusSubscriptionData? data = null) =>
        (await topic.GetServiceBusSubscriptions().CreateOrUpdateAsync(WaitUntil.Completed, name, data ?? new ServiceBusSubscriptionData())).Value;

    // Writes the rule `name` through Resource Manager, which removes $Default.
    public static async Task Only(ServiceBusSubscriptionResource subscription, string name, ServiceBusRuleData rule) =>
        await subscription.GetServiceBusRules().CreateOrUpdateAsync(WaitUntil.Completed, name, rule);

    public static ServiceBusRuleData Sql(string expression, string? action = null)
    {
        var rule = new ServiceBusRuleData { FilterType = ServiceBusFilterType.SqlFilter, SqlFilter = new ServiceBusSqlFilter { SqlExpression = expression } };
        if (action != null) rule.Action = new ServiceBusFilterAction { SqlExpression = action };
        return rule;
    }

    public static async Task<string> RuleNames(ServiceBusSubscriptionResource subscription)
    {
        var names = new List<string>();
        await foreach (var rule in subscription.GetServiceBusRules().GetAllAsync()) names.Add(rule.Data.Name);
        return string.Join(",", names);
    }

    // Receives and completes every message of a subscription, or of its dead-letter queue.
    public static async Task<List<ServiceBusReceivedMessage>> Drain(ServiceBusClient client, string topic, string subscription,
        bool dead = false, TimeSpan? wait = null)
    {
        var options = new ServiceBusReceiverOptions { ReceiveMode = ServiceBusReceiveMode.PeekLock, PrefetchCount = 0, SubQueue = dead ? SubQueue.DeadLetter : SubQueue.None };
        await using var receiver = client.CreateReceiver(topic, subscription, options);
        var messages = new List<ServiceBusReceivedMessage>();
        while (await receiver.ReceiveMessageAsync(messages.Count == 0 ? wait ?? TimeSpan.FromSeconds(3) : TimeSpan.FromSeconds(1)) is { } message)
        {
            messages.Add(message);
            await receiver.CompleteMessageAsync(message);
        }
        return messages;
    }

    // Every message that a subscription, or its dead-letter queue, holds now, by peeking, which
    // doesn't wait for a message that isn't there.
    public static async Task<List<ServiceBusReceivedMessage>> Peek(ServiceBusClient client, string topic, string subscription, bool dead = false)
    {
        await using var receiver = client.CreateReceiver(topic, subscription, new ServiceBusReceiverOptions { SubQueue = dead ? SubQueue.DeadLetter : SubQueue.None });
        var messages = new List<ServiceBusReceivedMessage>();
        while (await receiver.PeekMessagesAsync(50) is { Count: > 0 } batch) messages.AddRange(batch);
        return messages;
    }

    // Receives and completes every message that a subscription, or its dead-letter queue, holds
    // now. A peek counts them first, so no receive waits for a message that isn't there.
    public static async Task<List<ServiceBusReceivedMessage>> Take(ServiceBusClient client, string topic, string subscription, bool dead = false)
    {
        var count = (await Peek(client, topic, subscription, dead)).Count;
        var options = new ServiceBusReceiverOptions { ReceiveMode = ServiceBusReceiveMode.PeekLock, PrefetchCount = 0, SubQueue = dead ? SubQueue.DeadLetter : SubQueue.None };
        await using var receiver = client.CreateReceiver(topic, subscription, options);
        var messages = new List<ServiceBusReceivedMessage>();
        while (messages.Count < count && await receiver.ReceiveMessageAsync(TimeSpan.FromSeconds(10)) is { } message)
        {
            messages.Add(message);
            await receiver.CompleteMessageAsync(message);
        }
        return messages;
    }

    // Waits until `subscription`, whose rules select every message the topic got, holds `count`
    // messages, which shows that the topic has given each message to its subscriptions.
    public static async Task Arrived(ServiceBusClient client, string topic, string subscription, int count)
    {
        var until = DateTimeOffset.UtcNow + TimeSpan.FromSeconds(10);
        int held;
        while ((held = (await Peek(client, topic, subscription)).Count) < count)
        {
            if (DateTimeOffset.UtcNow > until) throw new ScenarioFailure($"{subscription} holds {held} of the {count} messages sent.");
            await Task.Delay(TimeSpan.FromMilliseconds(250));
        }
    }

    // A message as the scenarios write it: its ID, sequence number, enqueued sequence number and
    // delivery count, then what it has of its state, time to live, system properties, dead-letter
    // reason, description and source, and application properties with their types.
    public static string Describe(ServiceBusReceivedMessage message)
    {
        var parts = new List<string> { message.MessageId, $"seq={message.SequenceNumber}", $"enq={message.EnqueuedSequenceNumber}", $"n={message.DeliveryCount}" };
        if (message.State != ServiceBusMessageState.Active) parts.Add($"state={message.State}");
        if (message.TimeToLive != TimeSpan.MaxValue) parts.Add($"ttl={message.TimeToLive:c}");
        if (message.Subject != null) parts.Add($"subject={message.Subject}");
        if (message.CorrelationId != null) parts.Add($"corr={message.CorrelationId}");
        if (message.To != null) parts.Add($"to={message.To}");
        if (message.ReplyTo != null) parts.Add($"replyTo={message.ReplyTo}");
        if (message.ContentType != null) parts.Add($"type={message.ContentType}");
        if (message.DeadLetterReason != null) parts.Add($"dlq={message.DeadLetterReason}/{message.DeadLetterErrorDescription}/{message.DeadLetterSource}");
        if (message.ApplicationProperties.Count > 0)
            parts.Add("props=" + string.Join(",", message.ApplicationProperties.Select(property =>
                $"{property.Key}:{property.Value?.GetType().Name}={(property.Value is Guid ? "<guid>" : Convert.ToString(property.Value, System.Globalization.CultureInfo.InvariantCulture))}")));
        return "[" + string.Join(" ", parts) + "]";
    }

    public static string Describe(IEnumerable<ServiceBusReceivedMessage> messages) => string.Join(" ", messages.Select(Describe));

    public static string Ids(IEnumerable<ServiceBusReceivedMessage> messages) =>
        string.Join(",", messages.Select(message => message.MessageId).OrderBy(id => id, StringComparer.Ordinal));

    // The host of the namespace that a connection string names.
    public static string Host(string connection) => ServiceBusConnectionStringProperties.Parse(connection).FullyQualifiedNamespace;

    // The message of a RequestFailedException on one line, without the status and the content that
    // the client adds to it, and without Azure's link to its documentation and its tracking ID.
    public static string ArmMessage(RequestFailedException error)
    {
        var message = error.Message.ReplaceLineEndings("\n");
        var cut = message.IndexOf("\nStatus: ", StringComparison.Ordinal);
        if (cut >= 0) message = message[..cut];
        return Unlinked(System.Text.RegularExpressions.Regex.Replace(message, @"\s*TrackingId:.*$", "", System.Text.RegularExpressions.RegexOptions.Singleline));
    }

    // The message on one line, up to Azure's link to its documentation.
    private static string Unlinked(string message)
    {
        message = System.Text.RegularExpressions.Regex.Replace(message, @"\s+", " ");
        foreach (var link in new[] { " To know more visit ", " For more information on exception types" })
        {
            var cut = message.IndexOf(link, StringComparison.Ordinal);
            if (cut >= 0) message = message[..cut];
        }
        return message.Trim();
    }

    // The message of a ServiceBusException without what the client and Azure add to it: the
    // troubleshooting link, the entity path in parentheses, a tracking ID with its time, and the link
    // to Azure's documentation.
    public static string Plain(string message)
    {
        var cut = message.IndexOf(" For troubleshooting information", StringComparison.Ordinal);
        if (cut >= 0) message = message[..cut];
        message = System.Text.RegularExpressions.Regex.Replace(message, @"\s*TrackingId:[^,)]*(,\s*SystemTracker:[^,)]*)?(,\s*Timestamp:[^)]*)?", "");
        message = System.Text.RegularExpressions.Regex.Replace(message, @" \([^()]*\)\.?$", "");
        message = Unlinked(message);
        // The AMQP library ends "Put token failed. status-code: {0}, status-description: {1}." with
        // its own period, after the one that ends the description.
        if (message.StartsWith("Put token failed.", StringComparison.Ordinal) && message.EndsWith("..", StringComparison.Ordinal)) message = message[..^1];
        return message;
    }
}
