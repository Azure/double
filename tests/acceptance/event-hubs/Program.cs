using System.Net.Http.Json;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Messaging.EventHubs;
using Azure.Messaging.EventHubs.Consumer;
using Azure.Messaging.EventHubs.Producer;
using Azure.ResourceManager;
using Azure.ResourceManager.EventHubs;
using Azure.ResourceManager.EventHubs.Models;
using Azure.ResourceManager.Resources;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return 0;
}

var tests = new Dictionary<string, Func<Task>>
{
    ["namespace-create-and-get"] = test_namespace_create_and_get,
    ["namespace-root-authorization-rule"] = test_namespace_root_authorization_rule,
    ["namespace-list-keys"] = test_namespace_list_keys,
    ["eventhub-create"] = test_eventhub_create,
    ["eventhub-get"] = test_eventhub_get,
    ["eventhub-list-by-namespace"] = test_eventhub_list_by_namespace,
    ["eventhub-delete"] = test_eventhub_delete,
    ["consumer-group-create-and-list"] = test_consumer_group_create_and_list,
    ["amqp-native-listener-session"] = test_amqp_native_listener_session,
    ["eventhub-properties-read"] = test_eventhub_properties_read,
    ["send-batch-read-partition-from-start"] = test_send_batch_read_partition_from_start,
    ["read-is-non-destructive"] = test_read_is_non_destructive,
    ["read-after-sequence-number"] = test_read_after_sequence_number,
    ["read-from-latest-position"] = test_read_from_latest_position,
    ["send-by-partition-key"] = test_send_by_partition_key,
    ["send-without-partition"] = test_send_without_partition,
    ["partition-properties-after-send"] = test_partition_properties_after_send,
    ["partition-properties-empty"] = test_partition_properties_empty,
    ["producer-missing-event-hub"] = test_producer_missing_event_hub,
    ["consumer-missing-event-hub"] = test_consumer_missing_event_hub,
    ["wrong-key-refused"] = test_wrong_key_refused,
    ["read-from-other-positions"] = test_read_from_other_positions,
    ["events-spread-across-partitions"] = test_events_spread_across_partitions,
    ["partition-properties-match-events"] = test_partition_properties_match_events,
    ["recreated-event-hub-is-empty"] = test_recreated_event_hub_is_empty,
    ["higher-owner-level-takes-over"] = test_higher_owner_level_takes_over,
    ["reader-without-owner-level-refused"] = test_reader_without_owner_level_refused,
    ["signature-for-another-event-hub-refused"] = test_signature_for_another_event_hub_refused,
    ["expired-signature-refused"] = test_expired_signature_refused,
    ["event-too-large-refused"] = test_event_too_large_refused,
    ["event-hubs-take-turns-separately"] = test_event_hubs_take_turns_separately,
    ["sixth-reader-refused"] = test_sixth_reader_refused,
    ["equal-owner-level-takes-over"] = test_equal_owner_level_takes_over,
    ["signature-expires-on-open-links"] = test_signature_expires_on_open_links,
    ["basic-event-too-large-refused"] = test_basic_event_too_large_refused,
    ["basic-consumer-group-refused"] = test_basic_consumer_group_refused,
    ["consumer-group-limit"] = test_consumer_group_limit,
    ["event-hub-limit"] = test_event_hub_limit,
};
if (args is ["--results", var results])
{
    var cases = new List<object>();
    foreach (var test in tests)
    {
        // A failed cleanup fails its case too, and the results file still gets every case.
        var failure = await Failure(test.Value);
        if (await Failure(Fixture.DeleteEventHubs) is { } cleanup) failure = $"{failure} The cleanup failed: {cleanup}".TrimStart();
        cases.Add(Result(test.Key, failure == null ? "passed" : "failed", failure ?? "The released clients matched the expected result."));
    }
    File.WriteAllText(results, JsonSerializer.Serialize(new { cases }));
    return 0;
}
// An unhandled exception leaves the process running in the driver image, so a failing test reports
// its exception and exits with status 1.
try
{
    await tests.Single(test => TestName(test.Key) == args.Single()).Value();
}
catch (Exception error)
{
    Console.Error.WriteLine(error);
    return 1;
}
return 0;

static string TestName(string id) => "test_" + id.Replace('-', '_');
static object Result(string id, string outcome, string detail) =>
    new { id, outcome, detail, tests = new[] { $"tests/acceptance/event-hubs/Program.cs::{TestName(id)}" } };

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
    catch (EventHubsException error)
    {
        return $"Unexpected EventHubsException with reason {error.Reason}.";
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

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static void Check(bool condition, string failure)
{
    if (!condition) throw new ScenarioFailure(failure);
}

static async Task test_namespace_create_and_get()
{
    var group = await Fixture.Group();
    var name = Fixture.Unique("ehcreate");
    Recorder.Seen.Clear();
    var data = new EventHubsNamespaceData(Fixture.Location) { Sku = new EventHubsSku(EventHubsSkuName.Standard) };
    var created = (await group.GetEventHubsNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, name, data)).Value;
    var put = Recorder.Seen.FirstOrDefault(seen => seen.Method == "PUT" && seen.Path.EndsWith($"/namespaces/{name}"));
    Check(put != null && put.Status is 200 or 201 or 202, $"The namespace PUT answered {put?.Status}.");
    Check(created.Data.Name == name, $"The namespace is named {created.Data.Name}.");
    Check(created.Data.Location == Fixture.Location, $"The namespace is in {created.Data.Location}.");
    Check(created.Data.Sku?.Name == EventHubsSkuName.Standard, $"The namespace SKU is {created.Data.Sku?.Name}.");
    Check(created.Data.ProvisioningState == "Succeeded", $"The provisioning state is {created.Data.ProvisioningState}.");
    var read = (await group.GetEventHubsNamespaceAsync(name)).Value;
    Check(read.Id == created.Id && read.Data.Name == name && read.Data.Location == Fixture.Location &&
        read.Data.ProvisioningState == "Succeeded", $"Namespaces_Get read {read.Id} in state {read.Data.ProvisioningState}.");
    Check(Recorder.Seen.LastOrDefault(seen => seen.Method == "GET" && seen.Path.EndsWith($"/namespaces/{name}"))?.Status == 200,
        "Namespaces_Get didn't answer 200.");
    Check(new Uri(read.Data.ServiceBusEndpoint).Host == $"{name}.event-hubs.azure-double.localhost",
        $"The serviceBusEndpoint is {read.Data.ServiceBusEndpoint}.");
}

static async Task test_namespace_root_authorization_rule()
{
    var space = await Fixture.Namespace();
    var rule = (await space.GetEventHubsNamespaceAuthorizationRuleAsync("RootManageSharedAccessKey")).Value;
    Check(rule.Data.Name == "RootManageSharedAccessKey", $"The rule is named {rule.Data.Name}.");
    Check(rule.Data.Rights.Contains(EventHubsAccessRight.Manage), "The rule's rights lack Manage.");
}

static async Task test_namespace_list_keys()
{
    var space = await Fixture.Namespace();
    var rule = (await space.GetEventHubsNamespaceAuthorizationRuleAsync("RootManageSharedAccessKey")).Value;
    var keys = (await rule.GetKeysAsync()).Value;
    Check(keys.KeyName == "RootManageSharedAccessKey", $"The key name is {keys.KeyName}.");
    Check(!string.IsNullOrEmpty(keys.PrimaryKey) && !string.IsNullOrEmpty(keys.SecondaryKey), "A key is empty.");
    var host = new Uri(space.Data.ServiceBusEndpoint).Host;
    foreach (var (connection, key) in new[] { (keys.PrimaryConnectionString, keys.PrimaryKey), (keys.SecondaryConnectionString, keys.SecondaryKey) })
    {
        var parsed = EventHubsConnectionStringProperties.Parse(connection);
        Check(parsed.FullyQualifiedNamespace == host, $"The connection string's endpoint is {parsed.Endpoint}.");
        Check(parsed.SharedAccessKeyName == "RootManageSharedAccessKey", $"The key name is {parsed.SharedAccessKeyName}.");
        Check(parsed.SharedAccessKey == key, "A connection string's key isn't its key.");
    }
}

static async Task test_eventhub_create()
{
    var space = await Fixture.Namespace();
    var name = Fixture.Unique("created-");
    Recorder.Seen.Clear();
    var hub = (await space.GetEventHubs().CreateOrUpdateAsync(WaitUntil.Completed, name, new EventHubData { PartitionCount = 4 })).Value;
    var puts = Recorder.Seen.Where(seen => seen.Method == "PUT" && seen.Path.EndsWith($"/eventhubs/{name}")).ToList();
    Check(puts.Count == 1 && puts[0].Status == 200, $"The event hub PUT answered {string.Join(",", puts.Select(put => put.Status))}.");
    Check(!Recorder.Seen.Any(seen => seen.Method == "GET"), "The client polled the event hub create.");
    Check(hub.Data.Name == name, $"The event hub is named {hub.Data.Name}.");
    Check(hub.Data.PartitionCount == 4, $"The partition count is {hub.Data.PartitionCount}.");
}

static async Task test_eventhub_get()
{
    var name = await Fixture.EventHub(4);
    var hub = (await (await Fixture.Namespace()).GetEventHubAsync(name)).Value;
    Check(hub.Data.Name == name, $"The event hub read is named {hub.Data.Name}.");
    Check(hub.Data.PartitionCount == 4, $"The partition count read is {hub.Data.PartitionCount}.");
}

static async Task test_eventhub_list_by_namespace()
{
    var name = await Fixture.EventHub(4);
    var listed = new List<EventHubData>();
    await foreach (var hub in (await Fixture.Namespace()).GetEventHubs().GetAllAsync()) listed.Add(hub.Data);
    var found = listed.Where(hub => hub.Name == name).ToList();
    Check(found.Count == 1 && found[0].PartitionCount == 4, $"The list has the event hub {found.Count} times.");
}

static async Task test_eventhub_delete()
{
    var space = await Fixture.Namespace();
    var name = await Fixture.EventHub(2);
    Recorder.Seen.Clear();
    await (await space.GetEventHubAsync(name)).Value.DeleteAsync(WaitUntil.Completed);
    var delete = Recorder.Seen.FirstOrDefault(seen => seen.Method == "DELETE");
    Check(delete?.Status is 200 or 204, $"The DELETE answered {delete?.Status}.");
    await foreach (var hub in space.GetEventHubs().GetAllAsync())
        Check(hub.Data.Name != name, "The list after the delete includes the event hub.");
}

static async Task test_consumer_group_create_and_list()
{
    var space = await Fixture.Namespace();
    var hub = (await space.GetEventHubAsync(await Fixture.EventHub(4))).Value;
    var name = Fixture.Unique("group-");
    var group = (await hub.GetEventHubsConsumerGroups().CreateOrUpdateAsync(WaitUntil.Completed, name, new EventHubsConsumerGroupData())).Value;
    Check(group.Data.Name == name, $"The consumer group is named {group.Data.Name}.");
    var names = new List<string>();
    await foreach (var listed in hub.GetEventHubsConsumerGroups().GetAllAsync()) names.Add(listed.Data.Name);
    Check(names.Count(listed => listed == name) == 1 && names.Count(listed => listed == "$Default") == 1,
        $"The consumer groups are {string.Join(", ", names)}.");
}

static async Task test_amqp_native_listener_session()
{
    var hub = await Fixture.EventHub(4);
    var producer = await Fixture.Producer(hub);
    await producer.SendAsync(new[] { new EventData("session") });
    await producer.CloseAsync();
    Check(producer.IsClosed, "The producer isn't closed.");
    var stored = 0;
    foreach (var partition in new[] { "0", "1", "2", "3" })
        stored += (await Fixture.Read(hub, partition, EventPosition.Earliest, 2)).Count(item => item.EventBody.ToString() == "session");
    Check(stored == 1, $"The accepted event was stored {stored} times.");
}

static async Task test_eventhub_properties_read()
{
    var hub = await Fixture.EventHub(4);
    await using var producer = await Fixture.Producer(hub);
    var properties = await producer.GetEventHubPropertiesAsync();
    Check(properties.Name == hub, $"The event hub's properties name {properties.Name}.");
    Check(properties.PartitionIds.Distinct().Count() == 4 && properties.PartitionIds.Length == 4,
        $"The partition IDs are {string.Join(", ", properties.PartitionIds)}.");
}

// Sends three events, with the bodies and the application property index 0, 1 and 2, in one batch to the
// first partition of a new event hub, and returns the event hub, the partition, and what a read from its start got.
static async Task<(string Hub, string Partition, List<EventData> Read)> SendThree(string? hubName = null)
{
    var hub = hubName ?? await Fixture.EventHub(4);
    await using var producer = await Fixture.Producer(hub);
    var partition = (await producer.GetPartitionIdsAsync())[0];
    using var batch = await producer.CreateBatchAsync(new CreateBatchOptions { PartitionId = partition });
    for (var index = 0; index < 3; index++)
    {
        var item = new EventData($"event-{index}");
        item.Properties["index"] = index;
        Check(batch.TryAdd(item), "The batch refused an event.");
    }
    await producer.SendAsync(batch);
    var read = await Fixture.Read(hub, partition, EventPosition.Earliest, 3);
    return (hub, partition, read);
}

static void CheckThree(List<EventData> read, string which)
{
    Check(read.Count == 3, $"The {which} read got {read.Count} events.");
    for (var index = 0; index < 3; index++)
    {
        Check(read[index].EventBody.ToString() == $"event-{index}", $"The {which} read's event {index} is {read[index].EventBody}.");
        Check(read[index].Properties.TryGetValue("index", out var value) && Equals(value, index),
            $"The {which} read's event {index} lacks its index.");
    }
    Check(read[0].SequenceNumber < read[1].SequenceNumber && read[1].SequenceNumber < read[2].SequenceNumber,
        $"The {which} read's sequence numbers don't ascend.");
}

static async Task test_send_batch_read_partition_from_start()
{
    var (_, _, read) = await SendThree();
    CheckThree(read, "first");
    Check(read.All(item => !string.IsNullOrEmpty(item.OffsetString) && item.EnqueuedTime != default),
        "An event lacks its offset or enqueued time.");
}

static async Task test_read_is_non_destructive()
{
    var (hub, partition, first) = await SendThree();
    var group = Fixture.Unique("other-");
    await (await (await Fixture.Namespace()).GetEventHubAsync(hub)).Value.GetEventHubsConsumerGroups()
        .CreateOrUpdateAsync(WaitUntil.Completed, group, new EventHubsConsumerGroupData());
    foreach (var (again, which) in new[]
    {
        (await Fixture.Read(hub, partition, EventPosition.Earliest, 3), "second"),
        (await Fixture.Read(hub, partition, EventPosition.Earliest, 3, group), "other group's"),
    })
    {
        CheckThree(again, which);
        for (var index = 0; index < 3; index++)
            Check(again[index].SequenceNumber == first[index].SequenceNumber && again[index].EnqueuedTime == first[index].EnqueuedTime,
                $"The {which} read's event {index} differs from the first read's.");
    }
}

static async Task test_read_after_sequence_number()
{
    var (hub, partition, first) = await SendThree();
    var later = await Fixture.Read(hub, partition, EventPosition.FromSequenceNumber(first[0].SequenceNumber, isInclusive: false), 3);
    Check(later.Select(item => item.SequenceNumber).SequenceEqual(new[] { first[1].SequenceNumber, first[2].SequenceNumber }),
        $"The read after {first[0].SequenceNumber} got {string.Join(", ", later.Select(item => item.SequenceNumber))}.");
    Check(later[0].EventBody.ToString() == "event-1" && later[1].EventBody.ToString() == "event-2", "The later events' bodies differ.");
}

static async Task test_read_from_latest_position()
{
    var (hub, partition, _) = await SendThree();
    await using var consumer = await Fixture.Consumer(hub);
    await using var producer = await Fixture.Producer(hub);
    var read = new List<string>();
    var sent = false;
    var empties = 0;
    using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(60));
    await foreach (var item in consumer.ReadEventsFromPartitionAsync(partition, EventPosition.Latest,
        new ReadEventOptions { MaximumWaitTime = TimeSpan.FromSeconds(1) }, cancel.Token))
    {
        if (item.Data == null)
        {
            if (!sent)
            {
                sent = true;
                await producer.SendAsync(new[] { new EventData("latest-0"), new EventData("latest-1") },
                    new SendEventOptions { PartitionId = partition });
            }
            else if (++empties > 5) break;
            continue;
        }
        read.Add(item.Data.EventBody.ToString());
        if (read.Count == 2) break;
    }
    Check(read.SequenceEqual(new[] { "latest-0", "latest-1" }), $"The read from the latest position got {string.Join(", ", read)}.");
}

static async Task<Dictionary<string, long>> LastSequenceNumbers(string hub)
{
    await using var producer = await Fixture.Producer(hub);
    var last = new Dictionary<string, long>();
    foreach (var partition in await producer.GetPartitionIdsAsync())
        last[partition] = (await producer.GetPartitionPropertiesAsync(partition)).LastEnqueuedSequenceNumber;
    return last;
}

static async Task<Dictionary<string, List<EventData>>> ReadAfter(string hub, Dictionary<string, long> last, int most)
{
    var read = new Dictionary<string, List<EventData>>();
    foreach (var (partition, sequence) in last)
        read[partition] = await Fixture.Read(hub, partition,
            sequence < 0 ? EventPosition.Earliest : EventPosition.FromSequenceNumber(sequence, isInclusive: false), most);
    return read;
}

static async Task test_send_by_partition_key()
{
    var hub = await Fixture.EventHub(4);
    var last = await LastSequenceNumbers(hub);
    await using var producer = await Fixture.Producer(hub);
    var sent = new List<string>();
    for (var round = 0; round < 3; round++)
    {
        using var batch = await producer.CreateBatchAsync(new CreateBatchOptions { PartitionKey = "orders-key" });
        for (var index = 0; index < 2; index++)
        {
            var body = $"keyed-{round}-{index}";
            sent.Add(body);
            Check(batch.TryAdd(new EventData(body)), "The batch refused an event.");
        }
        await producer.SendAsync(batch);
    }
    var read = await ReadAfter(hub, last, sent.Count);
    var holding = read.Where(pair => pair.Value.Count > 0).ToList();
    Check(holding.Count == 1, $"The keyed events arrived in {holding.Count} partitions.");
    var events = holding[0].Value;
    Check(events.Select(item => item.EventBody.ToString()).OrderBy(body => body).SequenceEqual(sent.OrderBy(body => body)),
        "The keyed events read differ from the ones sent.");
    Check(events.All(item => item.PartitionKey == "orders-key"), "An event lacks its partition key.");
}

static async Task test_send_without_partition()
{
    var hub = await Fixture.EventHub(4);
    var last = await LastSequenceNumbers(hub);
    await using var producer = await Fixture.Producer(hub);
    var sent = Enumerable.Range(0, 8).Select(index => $"spread-{index}").ToList();
    foreach (var body in sent) await producer.SendAsync(new[] { new EventData(body) });
    var read = (await ReadAfter(hub, last, sent.Count)).Values.SelectMany(events => events)
        .Select(item => item.EventBody.ToString()).OrderBy(body => body).ToList();
    Check(read.SequenceEqual(sent.OrderBy(body => body)), $"The events read are {string.Join(", ", read)}.");
}

static async Task test_partition_properties_after_send()
{
    var (hub, partition, read) = await SendThree();
    await using var producer = await Fixture.Producer(hub);
    var properties = await producer.GetPartitionPropertiesAsync(partition);
    Check(properties.Id == partition && properties.EventHubName == hub, $"The properties name {properties.EventHubName}/{properties.Id}.");
    Check(properties.LastEnqueuedSequenceNumber == read[^1].SequenceNumber,
        $"The last enqueued sequence number is {properties.LastEnqueuedSequenceNumber}.");
    Check(!properties.IsEmpty, "The partition says that it is empty.");
    Check(!string.IsNullOrEmpty(properties.LastEnqueuedOffsetString) && properties.LastEnqueuedTime != default,
        "The properties lack the last offset or enqueued time.");
}

static async Task test_partition_properties_empty()
{
    var hub = await Fixture.EventHub(2);
    await using var producer = await Fixture.Producer(hub);
    var properties = await producer.GetPartitionPropertiesAsync((await producer.GetPartitionIdsAsync())[0]);
    Check(properties.IsEmpty, "The empty partition says that it isn't empty.");
    Check(properties.BeginningSequenceNumber == -1 && properties.LastEnqueuedSequenceNumber == -1
        && properties.LastEnqueuedOffsetString == "-1" && properties.LastEnqueuedTime == DateTimeOffset.UnixEpoch,
        $"The empty partition has the sequence numbers {properties.BeginningSequenceNumber} and {properties.LastEnqueuedSequenceNumber}, "
        + $"the offset {properties.LastEnqueuedOffsetString}, and the time {properties.LastEnqueuedTime:O}.");
}

static async Task ExpectNotFound(Func<Task> action)
{
    try
    {
        await action();
    }
    catch (EventHubsException error) when (error.Reason == EventHubsException.FailureReason.ResourceNotFound)
    {
        return;
    }
    throw new ScenarioFailure("The call succeeded.");
}

static async Task test_producer_missing_event_hub()
{
    var missing = Fixture.Unique("missing-");
    await using var producer = await Fixture.Producer(missing);
    await ExpectNotFound(() => producer.SendAsync(new[] { new EventData("lost") }));
    var names = new List<string>();
    await foreach (var hub in (await Fixture.Namespace()).GetEventHubs().GetAllAsync()) names.Add(hub.Data.Name);
    Check(!names.Contains(missing), "The missing event hub appeared.");
}

static async Task test_consumer_missing_event_hub()
{
    await using var consumer = await Fixture.Consumer(Fixture.Unique("missing-"));
    await ExpectNotFound(() => Fixture.First(consumer, "0"));
}

static async Task test_wrong_key_refused()
{
    var hub = await Fixture.EventHub(4);
    var partition = "0";
    var connection = await Fixture.ConnectionString();
    var key = EventHubsConnectionStringProperties.Parse(connection).SharedAccessKey;
    var wrong = connection.Replace(key, Convert.ToBase64String(RandomNumberGenerator.GetBytes(32)));
    await using (var producer = new EventHubProducerClient(wrong, hub, Fixture.ProducerOptions(connection)))
    {
        try
        {
            await producer.SendAsync(new[] { new EventData("refused-0"), new EventData("refused-1") },
                new SendEventOptions { PartitionId = partition });
            throw new ScenarioFailure("SendAsync with the wrong key succeeded.");
        }
        catch (UnauthorizedAccessException)
        {
        }
    }
    var stored = await Fixture.Read(hub, partition, EventPosition.Earliest, 2);
    Check(stored.Count == 0, $"{stored.Count} refused events were stored.");
}

static async Task test_read_from_other_positions()
{
    var (hub, partition, first) = await SendThree();
    await Task.Delay(TimeSpan.FromSeconds(1));
    await using (var producer = await Fixture.Producer(hub))
        await producer.SendAsync(new[] { new EventData("event-3") }, new SendEventOptions { PartitionId = partition });
    var all = await Fixture.Read(hub, partition, EventPosition.Earliest, 4);
    Check(all.Count == 4 && all[3].EnqueuedTime > first[2].EnqueuedTime, "The later event has no later enqueued time.");
    foreach (var (position, from, which) in new[]
    {
        (EventPosition.FromSequenceNumber(first[1].SequenceNumber, isInclusive: true), 1, "sequence number, inclusive"),
        (EventPosition.FromOffset(first[1].OffsetString, isInclusive: false), 2, "offset, exclusive"),
        (EventPosition.FromOffset(first[1].OffsetString, isInclusive: true), 1, "offset, inclusive"),
        // The client drops the part of the time below a millisecond.
        (EventPosition.FromEnqueuedTime(first[2].EnqueuedTime.AddMilliseconds(1)), 3, "enqueued time"),
    })
    {
        var read = await Fixture.Read(hub, partition, position, 4);
        Check(read.Select(item => item.SequenceNumber).SequenceEqual(all.Skip(from).Select(item => item.SequenceNumber)),
            $"The read from the {which} got {string.Join(", ", read.Select(item => item.EventBody))}.");
    }
}

static async Task test_events_spread_across_partitions()
{
    var hub = await Fixture.EventHub(4);
    await using var producer = await Fixture.Producer(hub);
    for (var index = 0; index < 8; index++) await producer.SendAsync(new[] { new EventData($"spread-{index}") });
    foreach (var partition in await producer.GetPartitionIdsAsync())
    {
        var read = await Fixture.Read(hub, partition, EventPosition.Earliest, 8);
        Check(read.Count == 2, $"Partition {partition} got {read.Count} of the eight events.");
    }
}

static async Task test_partition_properties_match_events()
{
    var (hub, partition, read) = await SendThree();
    await using var producer = await Fixture.Producer(hub);
    var properties = await producer.GetPartitionPropertiesAsync(partition);
    Check(properties.BeginningSequenceNumber == read[0].SequenceNumber,
        $"The beginning sequence number is {properties.BeginningSequenceNumber}.");
    Check(properties.LastEnqueuedSequenceNumber == read[2].SequenceNumber,
        $"The last enqueued sequence number is {properties.LastEnqueuedSequenceNumber}.");
    Check(properties.LastEnqueuedOffsetString == read[2].OffsetString,
        $"The last enqueued offset is {properties.LastEnqueuedOffsetString}.");
    Check(properties.LastEnqueuedTime == read[2].EnqueuedTime, $"The last enqueued time is {properties.LastEnqueuedTime:O}.");
}

static async Task test_event_hubs_take_turns_separately()
{
    var hubs = new[] { await Fixture.EventHub(2), await Fixture.EventHub(2) };
    await using var first = await Fixture.Producer(hubs[0]);
    await using var second = await Fixture.Producer(hubs[1]);
    for (var index = 0; index < 4; index++)
        foreach (var producer in new[] { first, second }) await producer.SendAsync(new[] { new EventData($"turn-{index}") });
    foreach (var hub in hubs)
        foreach (var partition in new[] { "0", "1" })
        {
            var read = await Fixture.Read(hub, partition, EventPosition.Earliest, 4);
            Check(read.Count == 2, $"Partition {partition} of {hub} got {read.Count} of the event hub's four events.");
        }
}

static async Task test_recreated_event_hub_is_empty()
{
    var (hub, partition, _) = await SendThree();
    var space = await Fixture.Namespace();
    await using var producer = await Fixture.Producer(hub);
    var toPartition = new SendEventOptions { PartitionId = partition };
    await producer.SendAsync(new[] { new EventData("before") }, toPartition);
    await (await space.GetEventHubAsync(hub)).Value.DeleteAsync(WaitUntil.Completed);
    await ExpectNotFound(() => producer.SendAsync(new[] { new EventData("between") }, toPartition));
    await space.GetEventHubs().CreateOrUpdateAsync(WaitUntil.Completed, hub, new EventHubData { PartitionCount = 4 });
    // The links of a new event hub can take a few seconds to open in Azure.
    for (var tries = 1; ; tries++)
    {
        try
        {
            await producer.SendAsync(new[] { new EventData("after") }, toPartition);
            break;
        }
        catch (EventHubsException error) when (error.Reason == EventHubsException.FailureReason.ResourceNotFound && tries < 30)
        {
            await Task.Delay(TimeSpan.FromSeconds(1));
        }
    }
    var read = await Fixture.Read(hub, partition, EventPosition.Earliest, 5);
    Check(read.Count == 1 && read[0].EventBody.ToString() == "after",
        $"The recreated event hub has {string.Join(", ", read.Select(item => item.EventBody))}.");
}

static async Task ExpectDisconnected(Func<Task> action, string which)
{
    try
    {
        await action();
    }
    catch (EventHubsException error) when (error.Reason == EventHubsException.FailureReason.ConsumerDisconnected)
    {
        return;
    }
    throw new ScenarioFailure($"The {which} kept reading.");
}

// Reads the first event of the partition with the owner level, and returns the open reader.
static async Task<IAsyncEnumerator<PartitionEvent>> OpenReader(EventHubConsumerClient consumer, string partition, long? level,
    CancellationToken cancel)
{
    var options = new ReadEventOptions { OwnerLevel = level, MaximumWaitTime = TimeSpan.FromSeconds(1) };
    var reader = consumer.ReadEventsFromPartitionAsync(partition, EventPosition.Earliest, options, cancel).GetAsyncEnumerator(cancel);
    Check(await reader.MoveNextAsync() && reader.Current.Data?.EventBody.ToString() == "event-0",
        $"The reader with owner level {level} didn't get the first event.");
    return reader;
}

// Reads until the service ends the reader, for at most 20 reads.
static async Task Drain(IAsyncEnumerator<PartitionEvent> reader)
{
    for (var read = 0; read < 20; read++) await reader.MoveNextAsync();
}

// Sends an event to the partition, and checks that the reader gets the events in `bodies`, the last of which is the new
// one. The client may hold earlier events already, so only a new event shows that the reader still has its link.
static async Task SendAndExpect(string hub, string partition, IAsyncEnumerator<PartitionEvent> reader, params string[] bodies)
{
    await SendTo(hub, partition, bodies[^1]);
    await Expect(reader, bodies);
}

static async Task SendTo(string hub, string partition, string body)
{
    await using var producer = await Fixture.Producer(hub);
    await producer.SendAsync(new[] { new EventData(body) }, new SendEventOptions { PartitionId = partition });
}

static async Task Expect(IAsyncEnumerator<PartitionEvent> reader, params string[] bodies)
{
    var got = new List<string>();
    // A read that waits a second for nothing yields no event.
    for (var read = 0; read < 20 && got.Count < bodies.Length; read++)
        if (await reader.MoveNextAsync() && reader.Current.Data is { } item) got.Add(item.EventBody.ToString());
    Check(got.SequenceEqual(bodies), $"The reader that keeps the partition got {string.Join(", ", got)} after the new event.");
}

static async Task test_higher_owner_level_takes_over()
{
    var (hub, partition, _) = await SendThree();
    using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(60));
    await using var plainConsumer = await Fixture.Consumer(hub);
    await using var lowConsumer = await Fixture.Consumer(hub);
    await using var highConsumer = await Fixture.Consumer(hub);
    var plain = await OpenReader(plainConsumer, partition, null, cancel.Token);
    var low = await OpenReader(lowConsumer, partition, 1, cancel.Token);
    await ExpectDisconnected(() => Drain(plain), "reader without an owner level");
    var high = await OpenReader(highConsumer, partition, 2, cancel.Token);
    await ExpectDisconnected(() => Drain(low), "reader with the lower owner level");
    Check(await high.MoveNextAsync() && high.Current.Data?.EventBody.ToString() == "event-1",
        "The reader with the higher owner level didn't get the next event.");
    await SendAndExpect(hub, partition, high, "event-2", "after");
    await high.DisposeAsync();
}

static async Task test_reader_without_owner_level_refused()
{
    var (hub, partition, _) = await SendThree();
    using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(60));
    await using var ownerConsumer = await Fixture.Consumer(hub);
    var owner = await OpenReader(ownerConsumer, partition, 2, cancel.Token);
    foreach (long? level in new long?[] { null, 1 })
    {
        await using var consumer = await Fixture.Consumer(hub);
        await ExpectDisconnected(() => OpenReader(consumer, partition, level, cancel.Token), $"reader with owner level {level}");
    }
    Check(await owner.MoveNextAsync() && owner.Current.Data?.EventBody.ToString() == "event-1",
        "The owner didn't get the next event.");
    await SendAndExpect(hub, partition, owner, "event-2", "after");
    await owner.DisposeAsync();
}

static async Task test_equal_owner_level_takes_over()
{
    var (hub, partition, _) = await SendThree();
    using var cancel = new CancellationTokenSource(TimeSpan.FromMinutes(3));
    await using var firstConsumer = await Fixture.Consumer(hub);
    await using var secondConsumer = await Fixture.Consumer(hub);
    var first = await OpenReader(firstConsumer, partition, 0, cancel.Token);
    var second = await OpenReader(secondConsumer, partition, 0, cancel.Token);
    var bodies = new List<string> { "event-1", "event-2" };
    // Azure lets both readers read for some seconds, so the partition gets events until the first one is disconnected.
    await ExpectDisconnected(async () =>
    {
        for (var count = 0; count < 12; count++)
        {
            bodies.Add($"after-{count}");
            await SendTo(hub, partition, bodies[^1]);
            while (await first.MoveNextAsync() && first.Current.Data != null)
            {
            }
        }
    }, "first reader with the owner level");
    await Expect(second, bodies.ToArray());
    await second.DisposeAsync();
}

static async Task test_sixth_reader_refused()
{
    var (hub, partition, _) = await SendThree();
    using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(60));
    await using var consumer = await Fixture.Consumer(hub);
    var readers = new List<IAsyncEnumerator<PartitionEvent>>();
    for (var count = 0; count < 5; count++) readers.Add(await OpenReader(consumer, partition, null, cancel.Token));
    try
    {
        await OpenReader(consumer, partition, null, cancel.Token);
        throw new ScenarioFailure("The sixth reader opened the partition.");
    }
    catch (EventHubsException error) when (error.Reason == EventHubsException.FailureReason.QuotaExceeded)
    {
    }
    await SendAndExpect(hub, partition, readers[0], "event-1", "event-2", "after");
    foreach (var reader in readers) await reader.DisposeAsync();
}

static async Task ExpectUnauthorized(Func<Task> action, string which)
{
    try
    {
        await action();
    }
    catch (UnauthorizedAccessException)
    {
        return;
    }
    throw new ScenarioFailure($"The {which} succeeded.");
}

static async Task test_signature_for_another_event_hub_refused()
{
    var signed = await Fixture.EventHub(1);
    var other = await Fixture.EventHub(1);
    var signature = await Fixture.Signature(signed, DateTimeOffset.UtcNow.AddMinutes(10));
    await using (var producer = await Fixture.SignedProducer(signed, signature))
        await producer.SendAsync(new[] { new EventData("covered") });
    await using (var producer = await Fixture.SignedProducer(other, signature))
        await ExpectUnauthorized(() => producer.SendAsync(new[] { new EventData("refused") }), "send to the other event hub");
    await using (var consumer = await Fixture.SignedConsumer(other, signature))
        await ExpectUnauthorized(() => Fixture.First(consumer, "0"), "read of the other event hub");
    Check((await Fixture.Read(signed, "0", EventPosition.Earliest, 2)).Count == 1, "The covered event wasn't stored.");
    Check((await Fixture.Read(other, "0", EventPosition.Earliest, 2)).Count == 0, "A refused event was stored.");
}

static async Task test_expired_signature_refused()
{
    var hub = await Fixture.EventHub(1);
    var signature = await Fixture.Signature(hub, DateTimeOffset.UtcNow.AddMinutes(-10));
    await using (var producer = await Fixture.SignedProducer(hub, signature))
        await ExpectUnauthorized(() => producer.SendAsync(new[] { new EventData("refused") }), "send with an expired signature");
    await using (var consumer = await Fixture.SignedConsumer(hub, signature))
        await ExpectUnauthorized(() => Fixture.First(consumer, "0"), "read with an expired signature");
    Check((await Fixture.Read(hub, "0", EventPosition.Earliest, 2)).Count == 0, "A refused event was stored.");
}

static async Task test_signature_expires_on_open_links()
{
    var hub = await Fixture.EventHub(1);
    var expires = DateTimeOffset.UtcNow.AddSeconds(15);
    var signature = await Fixture.Signature(hub, expires);
    using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(60));
    await using var producer = await Fixture.SignedProducer(hub, signature);
    await using var consumer = await Fixture.SignedConsumer(hub, signature);
    await producer.SendAsync(new[] { new EventData("event-0") });
    var reader = await OpenReader(consumer, "0", null, cancel.Token);
    Check(DateTimeOffset.UtcNow < expires, "The signature expired before the links opened.");
    // The service reads whole seconds. Azure accepts an expired signature for about five minutes more,
    // and keeps the open links for longer than that, so the case opens new ones.
    await Task.Delay(expires - DateTimeOffset.UtcNow + TimeSpan.FromSeconds(3));
    await using (var late = await Fixture.SignedProducer(hub, signature))
        await ExpectUnauthorized(() => late.SendAsync(new[] { new EventData("refused") }), "send after the signature expired");
    await using (var late = await Fixture.SignedConsumer(hub, signature))
        await ExpectUnauthorized(() => Fixture.First(late, "0"), "read after the signature expired");
    // An open reader that the service has ended reports it here.
    await Failure(async () => await reader.DisposeAsync());
    Check((await Fixture.Read(hub, "0", EventPosition.Earliest, 2)).Count == 1, "The event sent after the signature expired was stored.");
}

static async Task test_basic_event_too_large_refused()
{
    var hub = await Fixture.EventHub(1, basic: true);
    await using var producer = await Fixture.Producer(hub, basic: true);
    await producer.SendAsync(new[] { new EventData(new byte[250_000]) });
    using (var batch = await producer.CreateBatchAsync())
        Check(batch.MaximumSizeInBytes == 262_144, $"The link takes {batch.MaximumSizeInBytes} bytes.");
    try
    {
        await producer.SendAsync(new[] { new EventData(new byte[300_000]) });
        throw new ScenarioFailure("SendAsync of an event over 256 KB to a Basic namespace succeeded.");
    }
    catch (EventHubsException error) when (error.Reason == EventHubsException.FailureReason.MessageSizeExceeded)
    {
    }
    // The refusal leaves the producer working.
    await producer.SendAsync(new[] { new EventData("after") });
    var sizes = (await Fixture.Read(hub, "0", EventPosition.Earliest, 3, basic: true)).Select(item => item.EventBody.ToMemory().Length);
    Check(sizes.SequenceEqual(new[] { 250_000, 5 }), $"The stored events have the sizes {string.Join(", ", sizes)}.");
}

// Creates consumer groups until the event hub has `most` besides $Default, and checks that it takes no more.
static async Task CheckGroupLimit(bool basic, int most)
{
    var hub = (await (await Fixture.Namespace(basic)).GetEventHubAsync(await Fixture.EventHub(1, basic))).Value;
    var groups = hub.GetEventHubsConsumerGroups();
    Task Create() => groups.CreateOrUpdateAsync(WaitUntil.Completed, Fixture.Unique("group-"), new EventHubsConsumerGroupData());
    for (var count = 0; count < most; count++) await Create();
    if (basic) await ExpectRefused(Create, 400, "MessagingGatewayBadRequest", "consumer group in the Basic tier");
    else await ExpectRefused(Create, 409, "MessagingGatewayForbidden", $"consumer group over the {most}");
    var listed = 0;
    await foreach (var _ in groups.GetAllAsync()) listed++;
    Check(listed == most + 1, $"The event hub has {listed} consumer groups.");
}

static async Task ExpectRefused(Func<Task> action, int status, string code, string which)
{
    try
    {
        await action();
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == status && error.ErrorCode == code, $"The {which} was refused with {error.Status} {error.ErrorCode}.");
        return;
    }
    throw new ScenarioFailure($"Resource Manager created the {which}.");
}

static Task test_basic_consumer_group_refused() => CheckGroupLimit(basic: true, 0);

static Task test_consumer_group_limit() => CheckGroupLimit(basic: false, 20);

static async Task test_event_hub_limit()
{
    foreach (var basic in new[] { false, true })
    {
        for (var count = 0; count < 10; count++) await Fixture.EventHub(1, basic);
        await ExpectRefused(() => Fixture.EventHub(1, basic), 409, "MessagingGatewayForbidden", "eleventh event hub");
        var listed = 0;
        await foreach (var _ in (await Fixture.Namespace(basic)).GetEventHubs().GetAllAsync()) listed++;
        Check(listed == 10, $"The namespace has {listed} event hubs.");
    }
}

static async Task test_event_too_large_refused()
{
    var hub = await Fixture.EventHub(1);
    await using var producer = await Fixture.Producer(hub);
    await producer.SendAsync(new[] { new EventData(new byte[1_000_000]) });
    try
    {
        await producer.SendAsync(new[] { new EventData(new byte[1_048_577]) });
        throw new ScenarioFailure("SendAsync of an event over 1 MB succeeded.");
    }
    catch (EventHubsException error) when (error.Reason == EventHubsException.FailureReason.MessageSizeExceeded)
    {
    }
    var stored = await Fixture.Read(hub, "0", EventPosition.Earliest, 2);
    Check(stored.Count == 1 && stored[0].EventBody.ToMemory().Length == 1_000_000, $"{stored.Count} events were stored.");
}

sealed record SyntheticTenant(string Id, string Application, string Secret, string Subscription);

// The test's tenant and resource group, and a namespace with its connection string for each tier, created once.
static class Fixture
{
    public static readonly AzureLocation Location = AzureLocation.WestUS;
    static readonly string Portal = Environment.GetEnvironmentVariable("EVENT_HUBS_PORTAL") ?? "http://127.0.0.1:7400/";
    static readonly string Arm = Environment.GetEnvironmentVariable("EVENT_HUBS_RESOURCE_MANAGER") ?? "https://localhost:7401/";
    static readonly string Authority = Environment.GetEnvironmentVariable("EVENT_HUBS_AUTHORITY") ?? "https://localhost:7402/";
    // The suite's name server knows the host names of these namespaces.
    const string NamespaceName = "ehacceptance";
    const string BasicNamespaceName = "ehacceptancebasic";
    const string ResourceManagerApplication = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
    public static string Unique(string prefix) => prefix + Convert.ToHexString(RandomNumberGenerator.GetBytes(4)).ToLowerInvariant();
    static Task<SyntheticTenant>? tenant;
    static Task<ResourceGroupResource>? group;
    static Task<EventHubsNamespaceResource>? space;
    static Task<EventHubsNamespaceResource>? basicSpace;
    static Task<string>? connection;
    static Task<string>? basicConnection;

    static Task<SyntheticTenant> Tenant() => tenant ??= CreateTenant();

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

    public static Task<ResourceGroupResource> Group() => group ??= CreateGroup();

    static async Task<ResourceGroupResource> CreateGroup()
    {
        var created = await Tenant();
        var credential = new ClientSecretCredential(created.Id, created.Application, created.Secret,
            new ClientSecretCredentialOptions { AuthorityHost = new Uri(Authority), DisableInstanceDiscovery = true });
        var options = new ArmClientOptions { Environment = new ArmEnvironment(new Uri(Arm), "https://management.azure.com/") };
        // The Resource Manager double serves resource groups at 2024-11-01.
        options.SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01");
        options.AddPolicy(new Recorder(), HttpPipelinePosition.PerRetry);
        var arm = new ArmClient(credential, created.Subscription, options);
        var subscription = arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(created.Subscription));
        return (await subscription.GetResourceGroups().CreateOrUpdateAsync(WaitUntil.Completed, "eh-acceptance",
            new ResourceGroupData(Location))).Value;
    }

    public static Task<EventHubsNamespaceResource> Namespace(bool basic = false) => basic
        ? basicSpace ??= CreateNamespace(BasicNamespaceName, EventHubsSkuName.Basic)
        : space ??= CreateNamespace(NamespaceName, EventHubsSkuName.Standard);

    static async Task<EventHubsNamespaceResource> CreateNamespace(string name, EventHubsSkuName sku) =>
        (await (await Group()).GetEventHubsNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, name,
            new EventHubsNamespaceData(Location) { Sku = new EventHubsSku(sku) })).Value;

    public static Task<string> ConnectionString(bool basic = false) => basic
        ? basicConnection ??= ReadConnectionString(basic)
        : connection ??= ReadConnectionString(basic);

    static async Task<string> ReadConnectionString(bool basic)
    {
        var rule = (await (await Namespace(basic)).GetEventHubsNamespaceAuthorizationRuleAsync("RootManageSharedAccessKey")).Value;
        return (await rule.GetKeysAsync()).Value.PrimaryConnectionString;
    }

    // The most that the Basic tier allows, which is less than the retention of an event hub whose request names none.
    static RetentionDescription OneDay() =>
        new() { CleanupPolicy = CleanupPolicyRetentionDescription.Delete, RetentionTimeInHours = 24 };

    // A new event hub with `partitions` partitions, so no event another case sent reaches this one.
    public static async Task<string> EventHub(int partitions, bool basic = false)
    {
        var name = Unique("hub-");
        await (await Namespace(basic)).GetEventHubs().CreateOrUpdateAsync(WaitUntil.Completed, name,
            new EventHubData { PartitionCount = partitions, RetentionDescription = basic ? OneDay() : null });
        return name;
    }

    // Deletes every event hub of the namespaces, because a namespace holds ten at most.
    public static async Task DeleteEventHubs()
    {
        foreach (var created in new[] { space, basicSpace })
        {
            if (created is not { IsCompletedSuccessfully: true }) continue;
            var hubs = new List<EventHubResource>();
            await foreach (var hub in (await created).GetEventHubs().GetAllAsync()) hubs.Add(hub);
            foreach (var hub in hubs) await hub.DeleteAsync(WaitUntil.Completed);
        }
    }

    // A shared access signature for one event hub, made with the namespace's key.
    public static async Task<AzureSasCredential> Signature(string hub, DateTimeOffset expires)
    {
        var parsed = EventHubsConnectionStringProperties.Parse(await ConnectionString());
        var resource = Uri.EscapeDataString($"amqps://{parsed.FullyQualifiedNamespace}/{hub}");
        var expiry = expires.ToUnixTimeSeconds();
        var hash = HMACSHA256.HashData(Encoding.UTF8.GetBytes(parsed.SharedAccessKey), Encoding.UTF8.GetBytes($"{resource}\n{expiry}"));
        return new AzureSasCredential(
            $"SharedAccessSignature sr={resource}&sig={Uri.EscapeDataString(Convert.ToBase64String(hash))}&se={expiry}&skn={parsed.SharedAccessKeyName}");
    }

    public static async Task<EventHubProducerClient> SignedProducer(string hub, AzureSasCredential signature)
    {
        var connection = await ConnectionString();
        return new EventHubProducerClient(EventHubsConnectionStringProperties.Parse(connection).FullyQualifiedNamespace, hub, signature,
            ProducerOptions(connection));
    }

    public static async Task<EventHubConsumerClient> SignedConsumer(string hub, AzureSasCredential signature)
    {
        var connection = await ConnectionString();
        return new EventHubConsumerClient(EventHubConsumerClient.DefaultConsumerGroupName,
            EventHubsConnectionStringProperties.Parse(connection).FullyQualifiedNamespace, hub, signature,
            new EventHubConsumerClientOptions { ConnectionOptions = ConnectionOptions(connection), RetryOptions = Retry() });
    }

    // The double's AMQP 1.0 listener for the namespace that `connection` names.
    static EventHubConnectionOptions ConnectionOptions(string connection) => new()
    {
        CustomEndpointAddress = new Uri($"amqps://{EventHubsConnectionStringProperties.Parse(connection).FullyQualifiedNamespace}:5671"),
    };

    static EventHubsRetryOptions Retry() => new() { MaximumRetries = 0, TryTimeout = TimeSpan.FromSeconds(30) };

    public static EventHubProducerClientOptions ProducerOptions(string connection) =>
        new() { ConnectionOptions = ConnectionOptions(connection), RetryOptions = Retry() };

    public static async Task<EventHubProducerClient> Producer(string hub, bool basic = false)
    {
        var connection = await ConnectionString(basic);
        return new EventHubProducerClient(connection, hub, ProducerOptions(connection));
    }

    public static async Task<EventHubConsumerClient> Consumer(string hub, string group = EventHubConsumerClient.DefaultConsumerGroupName,
        bool basic = false)
    {
        var connection = await ConnectionString(basic);
        return new EventHubConsumerClient(group, connection, hub,
            new EventHubConsumerClientOptions { ConnectionOptions = ConnectionOptions(connection), RetryOptions = Retry() });
    }

    // Reads the partition from `position` until it has `most` events or a wait of 2 seconds passes with none.
    public static async Task<List<EventData>> Read(string hub, string partition, EventPosition position, int most,
        string group = EventHubConsumerClient.DefaultConsumerGroupName, bool basic = false)
    {
        await using var consumer = await Consumer(hub, group, basic);
        var read = new List<EventData>();
        using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(60));
        await foreach (var item in consumer.ReadEventsFromPartitionAsync(partition, position,
            new ReadEventOptions { MaximumWaitTime = TimeSpan.FromSeconds(2) }, cancel.Token))
        {
            if (item.Data == null) break;
            read.Add(item.Data);
            if (read.Count >= most) break;
        }
        return read;
    }

    // Moves to the first event of the partition from its start.
    public static async Task First(EventHubConsumerClient consumer, string partition)
    {
        using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(60));
        await foreach (var _ in consumer.ReadEventsFromPartitionAsync(partition, EventPosition.Earliest,
            new ReadEventOptions { MaximumWaitTime = TimeSpan.FromSeconds(2) }, cancel.Token))
            break;
    }
}

// Keeps each Resource Manager response, so a case can check the status of a request the client sends on its own.
sealed class Recorder : HttpPipelineSynchronousPolicy
{
    public static readonly List<Seen> Seen = new();

    public override void OnReceivedResponse(HttpMessage message) =>
        Seen.Add(new Seen(message.Request.Method.ToString(), message.Request.Uri.Path, message.Response.Status));
}

sealed record Seen(string Method, string Path, int Status);

sealed class ScenarioFailure(string message) : Exception(message);
