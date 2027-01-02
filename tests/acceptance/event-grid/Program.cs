using System.Net.Http.Json;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;
using Azure;
using Azure.Core;
using Azure.Identity;
using Azure.Messaging;
using Azure.Messaging.EventGrid;
using Azure.Messaging.EventGrid.Namespaces;
using Azure.ResourceManager;
using Azure.ResourceManager.EventGrid;
using Azure.ResourceManager.EventGrid.Models;
using Azure.ResourceManager.Resources;

// The public cloud's Resource Manager audience, as ArmEnvironment.AzurePublicCloud names it.
const string ResourceManagerAudience = "https://management.azure.com/";

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return 0;
}

var state = new State();

// The scenarios in the order they build on each other: the resources first, then the publishes.
var tests = new (string Id, Func<Task> Run)[]
{
    ("arm-topic-create-event-grid-schema", test_arm_topic_create_event_grid_schema),
    ("arm-topic-create-cloudevents-schema", test_arm_topic_create_cloudevents_schema),
    ("arm-topic-get", test_arm_topic_get),
    ("arm-topic-list-keys", test_arm_topic_list_keys),
    ("publish-event-grid-one-key", test_publish_event_grid_one_key),
    ("publish-event-grid-batch-key", test_publish_event_grid_batch_key),
    ("publish-cloudevents-key", test_publish_cloudevents_key),
    ("publish-event-grid-sas-token", test_publish_event_grid_sas_token),
    ("publish-cloudevents-sas-token", test_publish_cloudevents_sas_token),
    ("publish-event-grid-entra-token", test_publish_event_grid_entra_token),
    ("publish-cloudevents-entra-token", test_publish_cloudevents_entra_token),
    ("publish-wrong-key", test_publish_wrong_key),
    ("publish-schema-mismatch-event-grid-to-cloudevents-topic", test_publish_schema_mismatch_event_grid_to_cloudevents_topic),
    ("publish-schema-mismatch-cloudevents-to-event-grid-topic", test_publish_schema_mismatch_cloudevents_to_event_grid_topic),
    ("arm-namespace-create", test_arm_namespace_create),
    ("arm-namespace-topic-create", test_arm_namespace_topic_create),
    ("arm-namespace-event-subscription-create", test_arm_namespace_event_subscription_create),
    ("namespace-publish-one-and-receive", test_namespace_publish_one_and_receive),
    ("namespace-publish-batch-and-receive", test_namespace_publish_batch_and_receive),
    ("namespace-acknowledge", test_namespace_acknowledge),
    ("namespace-release", test_namespace_release),
    ("namespace-reject", test_namespace_reject),
    ("namespace-acknowledge-unknown-lock-token", test_namespace_acknowledge_unknown_lock_token),
};

if (args is ["--results", var results])
{
    var cases = new List<object>();
    foreach (var (id, run) in tests)
    {
        string outcome = "passed", detail = "The released client matched the expected result.";
        try
        {
            await run();
        }
        catch (RequestFailedException error)
        {
            (outcome, detail) = ("failed", error.Status == 0
                ? $"The client received no HTTP response. {Describe(error)}"
                : $"Unexpected status {error.Status}, code {error.ErrorCode}.");
        }
        catch (ScenarioFailure error)
        {
            (outcome, detail) = ("failed", error.Message);
        }
        catch (Exception error)
        {
            (outcome, detail) = ("failed", Describe(error));
        }
        cases.Add(new { id, outcome, detail, tests = new[] { $"tests/acceptance/event-grid/Program.cs::{TestName(id)}" } });
    }
    File.WriteAllText(results, JsonSerializer.Serialize(new { cases }));
    return 0;
}
// One test by name, after the scenarios it builds on. An unhandled exception leaves the process
// running in the driver image, so a failing test reports its exception and exits with status 1.
var index = Array.FindIndex(tests, test => TestName(test.Id) == args.Single());
if (index < 0) throw new ArgumentException($"No test is named {args.Single()}.");
try
{
    foreach (var (_, run) in tests.Take(index + 1)) await run();
}
catch (Exception error)
{
    Console.Error.WriteLine(error);
    return 1;
}
return 0;

static string TestName(string id) => "test_" + id.Replace('-', '_');

// An exception and each one inside it, on one line, so a failed case says why it got no answer.
static string Describe(Exception error) =>
    $"{error.GetType().Name}: {error.Message}".ReplaceLineEndings(" ") +
    (error.InnerException is { } inner ? $" Inner: {Describe(inner)}" : "");

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static void Check(bool passed, string message)
{
    if (!passed) throw new ScenarioFailure(message);
}

// The address in a setting, or the default. It must be a loopback address with the default's scheme.
static Uri Local(string setting, string fallback)
{
    var endpoint = new Uri(Environment.GetEnvironmentVariable(setting) ?? fallback);
    Check(endpoint.Scheme == new Uri(fallback).Scheme && endpoint.IsLoopback,
        $"Use a loopback URL such as {fallback} in {setting}.");
    return endpoint;
}

// Creates, through Azure Double's management API, a tenant with a subscription, an application that
// has a X
// Test setup, not a released client.
static async Task<Tenant> CreateTenant()
{
    var tenant = new Tenant(NewId(), NewId(), Convert.ToBase64String(RandomNumberGenerator.GetBytes(24)), NewId());
    var document = new
    {
        organization = new { id = tenant.Id, displayName = "Synthetic Tenant" },
        subscriptions = new[] { new { subscriptionId = tenant.Subscription, displayName = "Synthetic Subscription" } },
        applications = new[]
        {
            new
            {
                id = NewId(),
                appId = tenant.Application,
                passwordCredentials = new[]
                {
                    new
                    {
                        keyId = NewId(),
                        secretText = tenant.Secret,
                        startDateTime = "2020-01-01T00:00:00Z",
                        endDateTime = "2099-01-01T00:00:00Z",
                    },
                },
            },
        },
        servicePrincipals = new object[]
        {
            new { id = NewId(), appId = tenant.Application },
            new
            {
                id = NewId(),
                appId = "797f4846-ba00-4fd7-ba43-dac1f8f63013",
                servicePrincipalNames = new[] { ResourceManagerAudience, "https://management.azure.com" },
            },
            new { id = NewId(), appId = NewId(), servicePrincipalNames = new[] { "https://eventgrid.azure.net" } },
        },
    };
    using var http = Management();
    using var response = await http.PostAsJsonAsync("api/management/tenants", new { document });
    Check(response.IsSuccessStatusCode, $"Setup: importing the tenant answered {(int)response.StatusCode}.");
    return tenant;
}

// A plain client of Azure Double's management API. Test setup, not a released client.
static HttpClient Management() => new(new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false })
{
    BaseAddress = Local("EVENT_GRID_PORTAL", "http://127.0.0.1:7400/"),
    Timeout = TimeSpan.FromSeconds(30),
};

static string NewId() => Guid.NewGuid().ToString();

// The run's tenant, which the first test that needs it creates.
async Task<Tenant> RunTenant() => state.Tenant ??= await CreateTenant();

// The released Azure.Identity client, signed in as the application of the run's tenant. It asks the
// local authority.
async Task<ClientSecretCredential> Credential()
{
    var tenant = await RunTenant();
    return state.Credential ??= new ClientSecretCredential(tenant.Id, tenant.Application, tenant.Secret,
        new ClientSecretCredentialOptions
        {
            AuthorityHost = Local("EVENT_GRID_AUTHORITY", "https://localhost:7402/"),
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
}

// The released ArmClient, with the run's credential.
async Task<ArmClient> Arm()
{
    var options = new ArmClientOptions
    {
        Environment = new ArmEnvironment(
            Local("EVENT_GRID_RESOURCE_MANAGER", "https://localhost:7401/"), ResourceManagerAudience),
    };
    // Azure Double serves resource groups at api-version 2024-11-01, the version Azure CLI 2.94.1
    // sends; this client's default for resource groups is older.
    options.SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01");
    return new ArmClient(await Credential(), (await RunTenant()).Subscription, options);
}

// Checks that a custom topic accepted exactly these events so far, in order, by asking Azure
// Double's management API.
async Task Accepted(EventGridTopicResource topic, params string[] ids)
{
    using var http = Management();
    var listed = await http.GetFromJsonAsync<JsonElement>(
        $"api/management/event-grid/subscriptions/{topic.Id.SubscriptionId}/groups/{topic.Id.ResourceGroupName}/topics/{topic.Id.Name}/events");
    var accepted = listed.EnumerateArray().Select(entry => entry.GetProperty("id").GetString()).ToList();
    Check(accepted.SequenceEqual(ids), $"The topic accepted {string.Join(", ", accepted)}, not {string.Join(", ", ids)}.");
}

async Task<ResourceGroupResource> Group()
{
    if (state.Group != null) return state.Group;
    var subscription = (await Arm()).GetSubscriptionResource(
        SubscriptionResource.CreateResourceIdentifier((await RunTenant()).Subscription));
    var created = await subscription.GetResourceGroups().CreateOrUpdateAsync(WaitUntil.Completed,
        "events", new ResourceGroupData(AzureLocation.WestUS));
    return state.Group = created.Value;
}

async Task<EventGridTopicResource> CreateTopic(string name, EventGridInputSchema schema)
{
    var group = await Group();
    var data = new EventGridTopicData(AzureLocation.WestUS) { InputSchema = schema };
    var created = await group.GetEventGridTopics().CreateOrUpdateAsync(WaitUntil.Completed, name, data);
    var topic = created.Value;
    var response = created.GetRawResponse();
    Check(response.Status == 201 && created.HasCompleted, $"The create answered {response.Status}.");
    Check(topic.Data.Name == name && topic.Data.ResourceType.ToString() == "Microsoft.EventGrid/topics"
        && topic.Data.InputSchema == schema && topic.Data.ProvisioningState == EventGridTopicProvisioningState.Succeeded
        && topic.Data.Location == AzureLocation.WestUS
        && topic.Id.ToString().Equals(group.Id + "/providers/Microsoft.EventGrid/topics/" + name, StringComparison.OrdinalIgnoreCase),
        $"The created topic is {topic.Id}, {topic.Data.InputSchema}, {topic.Data.ProvisioningState}.");
    return topic;
}

// Reads the topic back for its endpoint and lists its keys for key1.
async Task<(Uri Endpoint, string Key)> Address(EventGridTopicResource topic)
{
    var read = (await topic.GetAsync()).Value;
    var keys = (await read.GetSharedAccessKeysAsync()).Value;
    return (read.Data.Endpoint!, keys.Key1!);
}

static EventGridEvent GridEvent(int number) =>
    new($"orders/{number}", "Contoso.Orders.Created", "1.0", new { order = number }) { Id = $"grid-{number}" };

static CloudEvent Cloud(string id) =>
    new("/contoso/orders", "Contoso.Orders.Created", new { order = id }) { Id = id };

// The publish succeeds only on 200, and the client throws otherwise.
static async Task Sent(Task<Response> publish)
{
    var response = await publish;
    Check(response.Status == 200, $"The publish answered {response.Status}.");
}

static async Task Refused(Func<Task> publish, int status)
{
    try
    {
        await publish();
    }
    catch (RequestFailedException error) when (error.Status == status)
    {
        using var body = JsonDocument.Parse(error.GetRawResponse()!.Content.ToString());
        var detail = body.RootElement.GetProperty("error");
        Check(detail.GetProperty("code").ValueKind == JsonValueKind.String
            && detail.GetProperty("message").ValueKind == JsonValueKind.String,
            "The error body lacks error.code or error.message.");
        return;
    }
    throw new ScenarioFailure($"The publish wasn't refused with {status}.");
}

static string SharedAccessSignature(Uri endpoint, string key) =>
    new EventGridSasBuilder(endpoint, DateTimeOffset.UtcNow.AddHours(1)).GenerateSas(new AzureKeyCredential(key));

async Task test_arm_topic_create_event_grid_schema() =>
    state.GridTopic = await CreateTopic("orders", EventGridInputSchema.EventGridSchema);

async Task test_arm_topic_create_cloudevents_schema() =>
    state.CloudTopic = await CreateTopic("orders-cloud", EventGridInputSchema.CloudEventSchemaV1_0);

async Task test_arm_topic_get()
{
    var read = (await state.GridTopic!.GetAsync()).Value;
    var endpoint = read.Data.Endpoint;
    Check(read.Data.Name == "orders" && read.Data.InputSchema == EventGridInputSchema.EventGridSchema
        && read.Data.ProvisioningState == EventGridTopicProvisioningState.Succeeded
        && endpoint != null && endpoint.Scheme == "https" && endpoint.AbsolutePath == "/api/events",
        $"The topic reads back with endpoint {endpoint}.");
    state.GridEndpoint = endpoint!;
}

async Task test_arm_topic_list_keys()
{
    var keys = (await state.GridTopic!.GetSharedAccessKeysAsync()).Value;
    Check(!string.IsNullOrEmpty(keys.Key1) && !string.IsNullOrEmpty(keys.Key2), "key1 or key2 is empty.");
    state.GridKey = keys.Key1!;
    (state.CloudEndpoint, state.CloudKey) = await Address(state.CloudTopic!);
}

async Task test_publish_event_grid_one_key()
{
    await Sent(new EventGridPublisherClient(state.GridEndpoint!, new AzureKeyCredential(state.GridKey!)).SendEventAsync(GridEvent(1)));
    await Accepted(state.GridTopic!, "grid-1");
}

async Task test_publish_event_grid_batch_key()
{
    await Sent(new EventGridPublisherClient(state.GridEndpoint!, new AzureKeyCredential(state.GridKey!))
        .SendEventsAsync(new[] { GridEvent(2), GridEvent(3), GridEvent(4) }));
    await Accepted(state.GridTopic!, "grid-1", "grid-2", "grid-3", "grid-4");
}

async Task test_publish_cloudevents_key()
{
    await Sent(new EventGridPublisherClient(state.CloudEndpoint!, new AzureKeyCredential(state.CloudKey!))
        .SendEventsAsync(new[] { Cloud("cloud-1"), Cloud("cloud-2") }));
    await Accepted(state.CloudTopic!, "cloud-1", "cloud-2");
}

async Task test_publish_event_grid_sas_token()
{
    await Sent(new EventGridPublisherClient(state.GridEndpoint!, new AzureSasCredential(SharedAccessSignature(state.GridEndpoint!, state.GridKey!)))
        .SendEventAsync(GridEvent(5)));
    await Accepted(state.GridTopic!, "grid-1", "grid-2", "grid-3", "grid-4", "grid-5");
}

async Task test_publish_cloudevents_sas_token()
{
    await Sent(new EventGridPublisherClient(state.CloudEndpoint!, new AzureSasCredential(SharedAccessSignature(state.CloudEndpoint!, state.CloudKey!)))
        .SendEventsAsync(new[] { Cloud("cloud-3"), Cloud("cloud-4") }));
    await Accepted(state.CloudTopic!, "cloud-1", "cloud-2", "cloud-3", "cloud-4");
}

async Task test_publish_event_grid_entra_token()
{
    await Sent(new EventGridPublisherClient(state.GridEndpoint!, await Credential()).SendEventAsync(GridEvent(6)));
    await Accepted(state.GridTopic!, "grid-1", "grid-2", "grid-3", "grid-4", "grid-5", "grid-6");
}

async Task test_publish_cloudevents_entra_token()
{
    await Sent(new EventGridPublisherClient(state.CloudEndpoint!, await Credential()).SendEventsAsync(new[] { Cloud("cloud-5"), Cloud("cloud-6") }));
    await Accepted(state.CloudTopic!, "cloud-1", "cloud-2", "cloud-3", "cloud-4", "cloud-5", "cloud-6");
}

async Task test_publish_wrong_key()
{
    var wrong = Convert.ToBase64String(RandomNumberGenerator.GetBytes(32));
    Check(wrong != state.GridKey, "The random key is the topic's key.");
    var client = new EventGridPublisherClient(state.GridEndpoint!, new AzureKeyCredential(wrong));
    await Refused(() => client.SendEventAsync(GridEvent(7)), 401);
    await Accepted(state.GridTopic!, "grid-1", "grid-2", "grid-3", "grid-4", "grid-5", "grid-6");
}

async Task test_publish_schema_mismatch_event_grid_to_cloudevents_topic()
{
    var client = new EventGridPublisherClient(state.CloudEndpoint!, new AzureKeyCredential(state.CloudKey!));
    await Refused(() => client.SendEventAsync(GridEvent(8)), 400);
    await Accepted(state.CloudTopic!, "cloud-1", "cloud-2", "cloud-3", "cloud-4", "cloud-5", "cloud-6");
}

async Task test_publish_schema_mismatch_cloudevents_to_event_grid_topic()
{
    var client = new EventGridPublisherClient(state.GridEndpoint!, new AzureKeyCredential(state.GridKey!));
    await Refused(() => client.SendEventsAsync(new[] { Cloud("cloud-7"), Cloud("cloud-8") }), 400);
    await Accepted(state.GridTopic!, "grid-1", "grid-2", "grid-3", "grid-4", "grid-5", "grid-6");
}

async Task test_arm_namespace_create()
{
    var group = await Group();
    var created = await group.GetEventGridNamespaces().CreateOrUpdateAsync(WaitUntil.Completed, "contoso",
        new EventGridNamespaceData(AzureLocation.WestUS));
    var data = created.Value.Data;
    Check(data.Name == "contoso" && data.ResourceType.ToString() == "Microsoft.EventGrid/namespaces"
        && data.Location == AzureLocation.WestUS && data.ProvisioningState == NamespaceProvisioningState.Succeeded
        && !string.IsNullOrEmpty(data.TopicsConfiguration?.Hostname),
        $"The namespace is {data.ProvisioningState} with hostname {data.TopicsConfiguration?.Hostname}.");
    state.Namespace = created.Value;
    state.NamespaceEndpoint = new Uri("https://" + data.TopicsConfiguration!.Hostname);
}

async Task test_arm_namespace_topic_create()
{
    var created = await state.Namespace!.GetNamespaceTopics().CreateOrUpdateAsync(WaitUntil.Completed, "orders",
        new NamespaceTopicData { PublisherType = PublisherType.Custom, InputSchema = EventInputSchema.CloudEventSchemaV10 });
    var data = created.Value.Data;
    Check(data.Name == "orders" && data.ResourceType.ToString() == "Microsoft.EventGrid/namespaces/topics"
        && data.PublisherType == PublisherType.Custom && data.InputSchema == EventInputSchema.CloudEventSchemaV10
        && data.ProvisioningState == NamespaceTopicProvisioningState.Succeeded,
        $"The namespace topic is {data.PublisherType}, {data.InputSchema}, {data.ProvisioningState}.");
    state.NamespaceTopic = created.Value;
}

async Task test_arm_namespace_event_subscription_create()
{
    var data = new NamespaceTopicEventSubscriptionData
    {
        DeliveryConfiguration = new DeliveryConfiguration
        {
            DeliveryMode = DeliveryMode.Queue,
            Queue = new QueueInfo { ReceiveLockDurationInSeconds = 60, MaxDeliveryCount = 10 },
        },
        EventDeliverySchema = DeliverySchema.CloudEventSchemaV10,
    };
    var created = await state.NamespaceTopic!.GetNamespaceTopicEventSubscriptions().CreateOrUpdateAsync(WaitUntil.Completed, "workers", data);
    var read = created.Value.Data;
    Check(read.Name == "workers" && read.ResourceType.ToString() == "Microsoft.EventGrid/namespaces/topics/eventSubscriptions"
        && read.DeliveryConfiguration?.DeliveryMode == DeliveryMode.Queue
        && read.DeliveryConfiguration.Queue?.ReceiveLockDurationInSeconds == 60
        && read.DeliveryConfiguration.Queue?.MaxDeliveryCount == 10
        && read.ProvisioningState == SubscriptionProvisioningState.Succeeded,
        $"The event subscription is {read.DeliveryConfiguration?.DeliveryMode}, {read.ProvisioningState}.");
}

async Task<EventGridSenderClient> Sender() => new(state.NamespaceEndpoint!, "orders", await Credential());

async Task<EventGridReceiverClient> Receiver() => new(state.NamespaceEndpoint!, "orders", "workers", await Credential());

async Task<IReadOnlyList<ReceiveDetails>> Receive() =>
    (await (await Receiver()).ReceiveAsync(maxEvents: 10, maxWaitTime: TimeSpan.FromSeconds(10))).Value.Details;

static void SameEvent(CloudEvent received, CloudEvent sent)
{
    Check(received.Id == sent.Id && received.Source == sent.Source && received.Type == sent.Type
        && received.Data?.ToString() == sent.Data?.ToString(), $"Event {received.Id} doesn't match what was published.");
}

async Task test_namespace_publish_one_and_receive()
{
    var sent = Cloud("namespace-1");
    await Sent((await Sender()).SendAsync(sent));
    var details = await Receive();
    Check(details.Count == 1, $"The receive returned {details.Count} events.");
    SameEvent(details[0].Event, sent);
    Check(!string.IsNullOrEmpty(details[0].BrokerProperties.LockToken) && details[0].BrokerProperties.DeliveryCount == 1,
        $"The delivery count is {details[0].BrokerProperties.DeliveryCount}.");
    await (await Receiver()).AcknowledgeAsync(new[] { details[0].BrokerProperties.LockToken });
}

async Task test_namespace_publish_batch_and_receive()
{
    var sent = new[] { Cloud("batch-1"), Cloud("batch-2"), Cloud("batch-3") };
    await Sent((await Sender()).SendAsync(sent));
    var details = await Receive();
    Check(details.Select(detail => detail.Event.Id).OrderBy(id => id).SequenceEqual(sent.Select(cloud => cloud.Id).OrderBy(id => id)),
        $"The receive returned {details.Count} events.");
    foreach (var detail in details) SameEvent(detail.Event, sent.Single(cloud => cloud.Id == detail.Event.Id));
    var tokens = details.Select(detail => detail.BrokerProperties.LockToken).ToList();
    Check(tokens.All(token => !string.IsNullOrEmpty(token)) && tokens.Distinct().Count() == 3
        && details.All(detail => detail.BrokerProperties.DeliveryCount == 1), "The lock tokens or delivery counts are wrong.");
    state.Received = details.ToList();
}

async Task test_namespace_acknowledge()
{
    var tokens = state.Received!.Select(detail => detail.BrokerProperties.LockToken).ToList();
    var result = (await (await Receiver()).AcknowledgeAsync(tokens)).Value;
    Check(result.SucceededLockTokens.OrderBy(token => token).SequenceEqual(tokens.OrderBy(token => token))
        && result.FailedLockTokens.Count == 0, "The acknowledge didn't settle every token.");
    var ids = state.Received!.Select(detail => detail.Event.Id).ToHashSet();
    Check((await Receive()).All(detail => !ids.Contains(detail.Event.Id)), "A later receive returned an acknowledged event.");
}

async Task test_namespace_release()
{
    await Sent((await Sender()).SendAsync(Cloud("release-1")));
    var first = (await Receive()).Single();
    Check(first.BrokerProperties.DeliveryCount == 1, $"The first delivery count is {first.BrokerProperties.DeliveryCount}.");
    var result = (await (await Receiver()).ReleaseAsync(new[] { first.BrokerProperties.LockToken })).Value;
    Check(result.SucceededLockTokens.SequenceEqual(new[] { first.BrokerProperties.LockToken }) && result.FailedLockTokens.Count == 0,
        "The release didn't settle the token.");
    var again = (await Receive()).Single(detail => detail.Event.Id == "release-1");
    Check(again.BrokerProperties.DeliveryCount > 1, $"The redelivery count is {again.BrokerProperties.DeliveryCount}.");
    await (await Receiver()).AcknowledgeAsync(new[] { again.BrokerProperties.LockToken });
}

async Task test_namespace_reject()
{
    await Sent((await Sender()).SendAsync(Cloud("reject-1")));
    var received = (await Receive()).Single();
    var result = (await (await Receiver()).RejectAsync(new[] { received.BrokerProperties.LockToken })).Value;
    Check(result.SucceededLockTokens.SequenceEqual(new[] { received.BrokerProperties.LockToken }) && result.FailedLockTokens.Count == 0,
        "The reject didn't settle the token.");
    Check((await Receive()).All(detail => detail.Event.Id != "reject-1"), "A later receive returned the rejected event.");
}

async Task test_namespace_acknowledge_unknown_lock_token()
{
    var unknown = Convert.ToBase64String(RandomNumberGenerator.GetBytes(24));
    var result = (await (await Receiver()).AcknowledgeAsync(new[] { unknown })).Value;
    Check(result.FailedLockTokens.Count == 1 && result.FailedLockTokens[0].LockToken == unknown
        && !string.IsNullOrEmpty(result.FailedLockTokens[0].Error?.Code) && result.FailedLockTokens[0].Error?.Message != null,
        "The acknowledge didn't report the failed token with its error.");
}

/// What the scenarios hand on to the ones that build on them.
sealed class State
{
    public Tenant? Tenant;
    public ClientSecretCredential? Credential;
    public ResourceGroupResource? Group;
    public EventGridTopicResource? GridTopic, CloudTopic;
    public Uri? GridEndpoint, CloudEndpoint;
    public string? GridKey, CloudKey;
    public EventGridNamespaceResource? Namespace;
    public NamespaceTopicResource? NamespaceTopic;
    public Uri? NamespaceEndpoint;
    public List<ReceiveDetails>? Received;
}

// What a run's tenant holds: its ID, the client ID and secret of its application, and its subscription.
sealed record Tenant(string Id, string Application, string Secret, string Subscription);

sealed class ScenarioFailure(string message) : Exception(message);
