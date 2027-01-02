using System.Net.Http.Json;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;
using Azure;
using Azure.Core;
using Azure.Identity;
using Azure.ResourceManager;
using Azure.ResourceManager.Network;
using Azure.ResourceManager.Network.Models;
using Azure.ResourceManager.Resources;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return 0;
}

var tests = new Dictionary<string, Action>
{
    ["create-network-with-two-subnets"] = test_create_network_with_two_subnets,
    ["list-networks-in-resource-group-and-subscription"] = test_list_networks_in_resource_group_and_subscription,
    ["update-network-tags"] = test_update_network_tags,
    ["add-read-and-list-subnet"] = test_add_read_and_list_subnet,
    ["delete-subnet-then-network-reads-404"] = test_delete_subnet_then_network_reads_404,
    ["subnet-prefix-outside-address-space"] = test_subnet_prefix_outside_address_space,
    ["subnet-prefix-overlaps-another-subnet"] = test_subnet_prefix_overlaps_another_subnet,
};
if (args is ["--results", var results])
{
    var cases = tests.Select(test =>
    {
        try
        {
            test.Value();
            return Result(test.Key, "passed", "The released Azure.ResourceManager.Network client matched the expected result.");
        }
        catch (RequestFailedException error)
        {
            var detail = error.Status == 0
                ? $"The SDK received no HTTP response. {Describe(error)}"
                : $"Unexpected SDK status {error.Status}, code {error.ErrorCode}.";
            return Result(test.Key, "failed", detail);
        }
        catch (ScenarioFailure error)
        {
            return Result(test.Key, "failed", error.Message);
        }
        catch (Exception error)
        {
            return Result(test.Key, "failed", Describe(error));
        }
    }).ToArray();
    File.WriteAllText(results, JsonSerializer.Serialize(new { cases }));
    return 0;
}
// An unhandled exception leaves the process running in the driver image, so a failing test reports
// its exception and exits with status 1.
try
{
    tests.Single(test => TestName(test.Key) == args.Single()).Value();
}
catch (Exception error)
{
    Console.Error.WriteLine(error);
    return 1;
}
return 0;

static string TestName(string id) => "test_" + id.Replace('-', '_');

static object Result(string id, string outcome, string detail) =>
    new { id, outcome, detail, tests = new[] { $"tests/acceptance/virtual-network/Program.cs::{TestName(id)}" } };

// An exception and each one inside it, on one line, so a failed case says why it got no answer.
static string Describe(Exception error) =>
    $"{error.GetType().Name}: {error.Message}".ReplaceLineEndings(" ") +
    (error.InnerException is { } inner ? $" Inner: {Describe(inner)}" : "");

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static void Check(bool success, string detail)
{
    if (!success) throw new ScenarioFailure(detail);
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
// has a secret, and the service principal of Azure Resource Manager that the token's audience names.
// Test setup, not a released client.
static Tenant CreateTenant()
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
                servicePrincipalNames = new[] { "https://management.azure.com/", "https://management.azure.com" },
            },
        },
    };
    using var http = new HttpClient(new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false })
    {
        BaseAddress = Local("VNET_PORTAL", "http://127.0.0.1:7400/"),
        Timeout = TimeSpan.FromSeconds(30),
    };
    using var response = http.PostAsJsonAsync("api/management/tenants", new { document }).GetAwaiter().GetResult();
    Check(response.IsSuccessStatusCode, $"Setup: importing the tenant answered {(int)response.StatusCode}.");
    return tenant;
}

// The run's tenant, which the first test that needs it creates.
static Tenant RunTenant() => Tenant.Current ??= CreateTenant();

static string NewId() => Guid.NewGuid().ToString();

// The released ArmClient, signed in with the released Azure.Identity client as the application of
// the run's tenant. The credential asks the local authority.
static ArmClient Arm()
{
    var credential = new ClientSecretCredential(RunTenant().Id, RunTenant().Application, RunTenant().Secret,
        new ClientSecretCredentialOptions
        {
            AuthorityHost = Local("VNET_AUTHORITY", "https://localhost:7402/"),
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
    var options = new ArmClientOptions
    {
        Environment = new ArmEnvironment(
            Local("VNET_RESOURCE_MANAGER", "https://localhost:7401/"), "https://management.azure.com/"),
    };
    // Azure Double serves resource groups at api-version 2024-11-01, the version Azure CLI 2.94.1
    // sends; this client's default for resource groups is older.
    options.SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01");
    return new ArmClient(credential, RunTenant().Subscription, options);
}

// Reads the subscription (Subscriptions_Get), creates the resource group in westus
// (ResourceGroups_CreateOrUpdate), and deletes any virtual network an earlier test left in the
// subscription, so each test starts with none.
static ResourceGroupResource Group(ArmClient arm, string name)
{
    var subscription = arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(RunTenant().Subscription))
        .Get().Value;
    foreach (var network in subscription.GetVirtualNetworks().ToArray())
        network.Delete(WaitUntil.Completed);
    return subscription.GetResourceGroups()
        .CreateOrUpdate(WaitUntil.Completed, name, new ResourceGroupData(AzureLocation.WestUS)).Value;
}

static VirtualNetworkData Network(string prefix, params (string Name, string Prefix)[] subnets)
{
    var data = new VirtualNetworkData { Location = AzureLocation.WestUS };
    data.AddressPrefixes.Add(prefix);
    foreach (var (name, subnetPrefix) in subnets)
        data.Subnets.Add(new SubnetData { Name = name, AddressPrefix = subnetPrefix });
    return data;
}

static VirtualNetworkResource Create(ResourceGroupResource group, string name, VirtualNetworkData data)
{
    var created = group.GetVirtualNetworks().CreateOrUpdate(WaitUntil.Completed, name, data);
    Check(created.HasCompleted, $"CreateOrUpdate of {name} completes.");
    return created.Value;
}

static string Subnets(IEnumerable<SubnetData> subnets) =>
    string.Join(", ", subnets.Select(subnet => $"{subnet.Name}={subnet.AddressPrefix}").Order());

static bool Tags(IDictionary<string, string> tags, string value) =>
    tags.Count == 1 && tags.TryGetValue("env", out var env) && env == value;

static void test_create_network_with_two_subnets()
{
    var arm = Arm();
    var group = Group(arm, "rg-vnet");
    var data = Network("10.0.0.0/16", ("subnet-a", "10.0.0.0/24"), ("subnet-b", "10.0.1.0/24"));
    data.Tags["env"] = "test";

    var polled = new List<int>();
    var operation = group.GetVirtualNetworks().CreateOrUpdate(WaitUntil.Started, "vnet-1", data);
    var started = operation.GetRawResponse();
    Check(started.Status is 200 or 201, $"The PUT answers 200 or 201, not {started.Status}.");
    Check(started.Headers.TryGetValue("Azure-AsyncOperation", out var link) &&
        Uri.TryCreate(link, UriKind.Absolute, out var status) && status.Scheme == "https",
        "The PUT carries an absolute https Azure-AsyncOperation URL.");
    operation.WaitForCompletion();
    Check(operation.HasCompleted && operation.Value.Data.Name == "vnet-1", "CreateOrUpdate completes.");

    var network = operation.Value.Get().Value.Data;
    var id = VirtualNetworkResource.CreateResourceIdentifier(RunTenant().Subscription, "rg-vnet", "vnet-1");
    Check(network.Name == "vnet-1" && network.Id == id &&
        network.ResourceType == new ResourceType("Microsoft.Network/virtualNetworks"),
        "The network's name, ID and type.");
    Check(network.Location == AzureLocation.WestUS, "The network is in westus.");
    Check(Tags(network.Tags, "test"), "The network's tags are {\"env\": \"test\"}.");
    Check(network.AddressPrefixes.SequenceEqual(["10.0.0.0/16"]), "The address space is 10.0.0.0/16.");
    Check(Subnets(network.Subnets) == "subnet-a=10.0.0.0/24, subnet-b=10.0.1.0/24",
        $"The subnets are exactly subnet-a and subnet-b, not {Subnets(network.Subnets)}.");
    Check(network.Subnets.All(subnet => subnet.Id == new ResourceIdentifier($"{id}/subnets/{subnet.Name}")),
        "Each subnet's ID is the network's ID followed by /subnets/{name}.");
    Check(network.ProvisioningState == NetworkProvisioningState.Succeeded, "The provisioning state is Succeeded.");
    Check(network.ETag is { } etag && etag.ToString().Length > 0, "The network has a non-empty ETag.");
}

static void test_list_networks_in_resource_group_and_subscription()
{
    var arm = Arm();
    var group = Group(arm, "rg-vnet");
    var other = arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(RunTenant().Subscription))
        .GetResourceGroups().CreateOrUpdate(WaitUntil.Completed, "rg-other", new ResourceGroupData(AzureLocation.WestUS)).Value;
    Create(group, "vnet-1", Network("10.0.0.0/16"));
    Create(other, "vnet-2", Network("10.1.0.0/16"));

    static string Listed(IEnumerable<VirtualNetworkResource> networks) =>
        string.Join(", ", networks.Select(network => network.Data)
            .Select(data => $"{data.Name} {data.Id.ResourceGroupName} {data.Location} {string.Join(" ", data.AddressPrefixes)}")
            .Order());

    var inGroup = Listed(group.GetVirtualNetworks().GetAll());
    Check(inGroup == "vnet-1 rg-vnet westus 10.0.0.0/16",
        $"The resource group lists exactly vnet-1, not {inGroup}.");
    var subscription = arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(RunTenant().Subscription));
    var inSubscription = Listed(subscription.GetVirtualNetworks());
    Check(inSubscription == "vnet-1 rg-vnet westus 10.0.0.0/16, vnet-2 rg-other westus 10.1.0.0/16",
        $"The subscription lists exactly vnet-1 and vnet-2, not {inSubscription}.");
}

static void test_update_network_tags()
{
    var arm = Arm();
    var group = Group(arm, "rg-vnet");
    var data = Network("10.0.0.0/16", ("subnet-a", "10.0.0.0/24"));
    data.Tags["env"] = "dev";
    var network = Create(group, "vnet-1", data);
    var before = network.Get().Value.Data;

    var tags = new NetworkTagsObject();
    tags.Tags["env"] = "test";
    var updated = network.Update(tags);
    Check(updated.GetRawResponse().Status == 200, "The PATCH answers 200.");
    Check(Tags(updated.Value.Data.Tags, "test"), "The PATCH answers the network with tags {\"env\": \"test\"}.");

    var read = network.Get();
    Check(read.GetRawResponse().Status == 200, "The read back answers 200.");
    var after = read.Value.Data;
    Check(Tags(after.Tags, "test"), "The read back has tags {\"env\": \"test\"}.");
    Check(after.Name == before.Name && after.Location == before.Location &&
        after.AddressPrefixes.SequenceEqual(before.AddressPrefixes) &&
        Subnets(after.Subnets) == Subnets(before.Subnets),
        "The name, location, address space and subnets are unchanged.");
}

static void test_add_read_and_list_subnet()
{
    var arm = Arm();
    var group = Group(arm, "rg-vnet");
    var network = Create(group, "vnet-1",
        Network("10.0.0.0/16", ("subnet-a", "10.0.0.0/24"), ("subnet-b", "10.0.1.0/24")));

    var operation = network.GetSubnets().CreateOrUpdate(WaitUntil.Started, "subnet-c",
        new SubnetData { AddressPrefix = "10.0.2.0/24" });
    var started = operation.GetRawResponse();
    Check(started.Status is 200 or 201, $"The PUT answers 200 or 201, not {started.Status}.");
    Check(started.Headers.TryGetValue("Azure-AsyncOperation", out var link) &&
        Uri.TryCreate(link, UriKind.Absolute, out var status) && status.Scheme == "https",
        "The PUT carries an absolute https Azure-AsyncOperation URL.");
    operation.WaitForCompletion();
    Check(operation.HasCompleted, "CreateOrUpdate completes.");

    var read = network.GetSubnets().Get("subnet-c");
    Check(read.GetRawResponse().Status == 200, "The read back answers 200.");
    var subnet = read.Value.Data;
    Check(subnet.Name == "subnet-c" &&
        subnet.Id == SubnetResource.CreateResourceIdentifier(RunTenant().Subscription, "rg-vnet", "vnet-1", "subnet-c"),
        "The subnet's name and ID.");
    Check(subnet.AddressPrefix == "10.0.2.0/24", "The subnet's address prefix is 10.0.2.0/24.");
    Check(subnet.ProvisioningState == NetworkProvisioningState.Succeeded, "The subnet's provisioning state is Succeeded.");

    var listed = Subnets(network.GetSubnets().GetAll().Select(item => item.Data));
    Check(listed == "subnet-a=10.0.0.0/24, subnet-b=10.0.1.0/24, subnet-c=10.0.2.0/24",
        $"The network lists exactly subnet-a, subnet-b and subnet-c, not {listed}.");
}

static void test_delete_subnet_then_network_reads_404()
{
    var arm = Arm();
    var group = Group(arm, "rg-vnet");
    var network = Create(group, "vnet-1",
        Network("10.0.0.0/16", ("subnet-a", "10.0.0.0/24"), ("subnet-c", "10.0.2.0/24")));
    var subnets = network.GetSubnets();

    var deleted = subnets.Get("subnet-c").Value.Delete(WaitUntil.Completed);
    Check(deleted.GetRawResponse().Status is 200 or 202 or 204 && deleted.HasCompleted,
        "The subnet's DELETE completes.");
    Check(!subnets.Exists("subnet-c").Value, "After the delete, the subnet doesn't exist.");
    NotFound(() => subnets.Get("subnet-c"), "subnet-c");

    var removed = network.Delete(WaitUntil.Completed);
    Check(removed.GetRawResponse().Status is 200 or 202 or 204 && removed.HasCompleted,
        "The network's DELETE completes.");
    var networks = group.GetVirtualNetworks();
    Check(!networks.Exists("vnet-1").Value, "After the delete, the network doesn't exist.");
    NotFound(() => networks.Get("vnet-1"), "vnet-1");
}

static void test_subnet_prefix_outside_address_space() => RefusedSubnet("10.1.0.0/24",
    "NetcfgSubnetRangeOutsideVnet",
    "Subnet 'subnet-b' is not valid because its IP address range is outside the IP address range of virtual network 'vnet-1'.");

static void test_subnet_prefix_overlaps_another_subnet() => RefusedSubnet("10.0.0.0/24",
    "NetcfgSubnetRangesOverlap",
    "Subnet 'subnet-b' is not valid because its IP address range overlaps with that of an existing subnet in virtual network 'vnet-1'.");

// Creates a network in 10.0.0.0/16 whose subnet-a holds 10.0.0.0/24 and whose subnet-b holds the
// given range, and checks that Azure's recorded error refuses it and that no network is saved.
static void RefusedSubnet(string prefix, string code, string message)
{
    var arm = Arm();
    var networks = Group(arm, "rg-vnet").GetVirtualNetworks();
    try
    {
        networks.CreateOrUpdate(WaitUntil.Completed, "vnet-1",
            Network("10.0.0.0/16", ("subnet-a", "10.0.0.0/24"), ("subnet-b", prefix)));
    }
    catch (RequestFailedException error) when (error.Status == 400)
    {
        Check(error.ErrorCode == code, $"The 400 carries the code {code}, not {error.ErrorCode}.");
        using var body = JsonDocument.Parse(error.GetRawResponse()!.Content.ToString());
        var answered = body.RootElement.GetProperty("error").GetProperty("message").GetString();
        Check(answered == message, $"The 400 carries Azure's message, not {answered}.");
        Check(!networks.Exists("vnet-1").Value, "The refused request saved no network.");
        return;
    }
    throw new ScenarioFailure($"Creating a network with a subnet at {prefix} didn't fail with 400.");
}

// Checks that the read throws RequestFailedException with status 404 and a CloudError body with an
// error code and message.
static void NotFound(Action read, string name)
{
    try
    {
        read();
    }
    catch (RequestFailedException error) when (error.Status == 404)
    {
        Check(!string.IsNullOrEmpty(error.ErrorCode), $"The 404 for {name} carries an error code.");
        using var body = JsonDocument.Parse(error.GetRawResponse()!.Content.ToString());
        var cloudError = body.RootElement.GetProperty("error");
        Check(cloudError.GetProperty("code").GetString() is { Length: > 0 } &&
            cloudError.GetProperty("message").GetString() is { Length: > 0 },
            $"The 404 for {name} is a CloudError with a code and a message.");
        return;
    }
    throw new ScenarioFailure($"Reading {name} after its delete didn't fail with 404.");
}

// The tenant this run creates. Its identifiers and its secret are new for each run.
sealed record Tenant(string Id, string Application, string Secret, string Subscription)
{
    public static Tenant? Current { get; set; }
}

sealed class ScenarioFailure(string message) : Exception(message);
