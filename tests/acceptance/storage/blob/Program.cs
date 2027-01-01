using System.Diagnostics;
using System.Globalization;
using System.Net.Http.Json;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;
using System.Text.RegularExpressions;
using System.Xml.Linq;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.ResourceManager;
using Azure.ResourceManager.Resources;
using Azure.ResourceManager.Storage;
using Azure.ResourceManager.Storage.Models;
using Azure.Storage;
using Azure.Storage.Blobs;
using Azure.Storage.Blobs.Models;
using Azure.Storage.Blobs.Specialized;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return 0;
}

if (args is ["--check-paging"])
{
    CheckPaging();
    return 0;
}

var tests = new Dictionary<string, Action>
{
    ["arm-create-storage-account"] = test_arm_create_storage_account,
    ["arm-list-storage-account-keys"] = test_arm_list_storage_account_keys,
    ["container-create"] = test_container_create,
    ["container-list-finds-created"] = test_container_list_finds_created,
    ["container-delete"] = test_container_delete,
    ["container-create-already-exists"] = test_container_create_already_exists,
    ["container-create-invalid-name"] = test_container_create_invalid_name,
    ["blob-upload-download-round-trip"] = test_blob_upload_download_round_trip,
    ["blob-get-properties"] = test_blob_get_properties,
    ["blob-upload-without-overwrite-conflicts"] = test_blob_upload_without_overwrite_conflicts,
    ["blob-upload-with-overwrite"] = test_blob_upload_with_overwrite,
    ["blob-list-by-prefix"] = test_blob_list_by_prefix,
    ["blob-delete-then-missing"] = test_blob_delete_then_missing,
    ["container-not-found"] = test_container_not_found,
    ["wrong-key-refused"] = test_wrong_key_refused,
    ["common-shared-key-blob-flow"] = test_common_shared_key_blob_flow,
    ["container-get-properties"] = test_container_get_properties,
    ["container-set-metadata"] = test_container_set_metadata,
    ["container-set-metadata-invalid"] = test_container_set_metadata_invalid,
    ["blob-set-metadata"] = test_blob_set_metadata,
    ["blob-set-metadata-invalid"] = test_blob_set_metadata_invalid,
    ["blob-set-http-headers"] = test_blob_set_http_headers,
    ["blob-set-http-headers-invalid-md5"] = test_blob_set_http_headers_invalid_md5,
    ["blob-download-range"] = test_blob_download_range,
    ["blob-download-range-invalid"] = test_blob_download_range_invalid,
    ["blob-download-chunked"] = test_blob_download_chunked,
    ["blob-download-if-match-stale"] = test_blob_download_if_match_stale,
};
// The cases an Azure run skips, each with its reason. Every other case must get the same answer from Azure.
const string NoResourceManager =
    "The case calls Resource Manager, and the Azure run gives the driver only the key of a temporary account.";
var skippedOnAzure = new Dictionary<string, string>
{
    ["arm-create-storage-account"] = NoResourceManager,
    ["arm-list-storage-account-keys"] = NoResourceManager,
};
if (args is [("--results" or "--lifecycle-results"), var results])
{
    var endpoint = Endpoint();
    Responses.Endpoint = endpoint;
    var started = OnAzure() ? WaitForAccount() : (DateTimeOffset?)null;
    var selected = args[0] == "--lifecycle-results"
        ? new Dictionary<string, Action>
        {
            ["blob-recreate-isolation"] = test_blob_recreate_isolation,
            ["dotnet-arm-storage-lifecycle"] = test_dotnet_arm_storage_lifecycle,
        }
        : tests;
    var cases = selected.Select(test =>
    {
        Responses.Clear();
        if (started != null && skippedOnAzure.TryGetValue(test.Key, out var reason))
            return Result(test.Key, "skipped", reason);
        try
        {
            test.Value();
            return Result(test.Key, "passed", "The released client matched the expected result.");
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
            versions = new[] { "Azure.Storage.Blobs", "Azure.Storage.Common" }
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
    tests.Single(test => TestName(test.Key) == args.Single()).Value();
}
catch (Exception error)
{
    Console.Error.WriteLine(error);
    return 1;
}
return 0;

static string TestName(string id) => "test_" + id.Replace('-', '_');
static Case Result(string id, string outcome, string detail)
{
    var tests = new[] { $"tests/acceptance/storage/blob/Program.cs::{TestName(id)}" };
    return OnAzure()
        ? new Case(id, outcome, detail, tests, Responses.Seen.ToArray(), Responses.Exchanges.ToArray())
        : new Case(id, outcome, detail, tests, exchanges: Responses.Exchanges.ToArray());
}

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static string Setting(string name) =>
    Environment.GetEnvironmentVariable(name) ?? throw new InvalidOperationException($"Set {name}.");

// The key of the temporary Azure account that the suite tests, or null in a run against Azure Double.
static string? AzureKey() => Environment.GetEnvironmentVariable("BLOB_AZURE_KEY");

static bool OnAzure() => AzureKey() != null;

// A new account's host name and key take a while to work everywhere. Returns Azure's time of the first answer.
static DateTimeOffset WaitForAccount()
{
    var waited = Stopwatch.StartNew();
    while (true)
    {
        try
        {
            return Service().GetProperties().GetRawResponse().Headers.Date
                ?? throw new ScenarioFailure("Azure's response has no Date header.");
        }
        catch (RequestFailedException error)
        {
            var answer = $"status {error.Status} {error.ErrorCode}";
            if (waited.Elapsed > TimeSpan.FromMinutes(5))
                throw new ScenarioFailure($"The new account didn't answer in 5 minutes: {answer}");
            Console.Error.WriteLine($"Waiting for the new account: {answer}");
            Thread.Sleep(TimeSpan.FromSeconds(5));
        }
    }
}

// The Blob Storage address of the account. Azure Double's is path-style, and Azure's has the account's
// name in the host.
static Uri Endpoint()
{
    var endpoint = new Uri(Setting("BLOB_ENDPOINT"));
    if (OnAzure())
    {
        Check(endpoint.Scheme == "https" && endpoint.IsDefaultPort && endpoint.AbsolutePath == "/" &&
            endpoint.Host.EndsWith(AzureSuffix, StringComparison.Ordinal), "Use an Azure Blob Storage endpoint.");
        return endpoint;
    }
    Check(endpoint.Scheme == "http" && endpoint.Host == "127.0.0.1", "Use an IPv4 loopback endpoint.");
    Check(Account(endpoint).Length > 0 && !Account(endpoint).Contains('/'),
        "Use a path-style endpoint with the account path.");
    return endpoint;
}

static string Account(Uri endpoint) =>
    OnAzure() ? endpoint.Host[..^AzureSuffix.Length] : endpoint.AbsolutePath.Trim('/');

static BlobServiceClient Service(string? key = null, Counter? counter = null)
{
    var endpoint = Endpoint();
    var account = Account(endpoint);
    var options = new BlobClientOptions();
    options.Retry.MaxRetries = 0;
    options.AddPolicy(new Responses(), HttpPipelinePosition.PerRetry);
    if (counter != null) options.AddPolicy(counter, HttpPipelinePosition.PerRetry);
    return new BlobServiceClient(endpoint,
        new StorageSharedKeyCredential(account, key ?? AccountKey(account)), options);
}

static BlobContainerClient Fresh(string name)
{
    var container = Service().GetBlobContainerClient(name);
    Check(container.Create().GetRawResponse().Status == 201, "Create the fixture container.");
    return container;
}

// Signs in to the synthetic application tenant.json seeds with a plain request, as the Queue Storage
// driver does, verifying the authority against the installation root. This is test setup, not a
// released sign-in client.
static string Token()
{
    var authority = Local("BLOB_AUTHORITY", "https://localhost:7402/");
    using var http = new HttpClient(new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false })
        { Timeout = TimeSpan.FromSeconds(30) };
    using var response = http.PostAsync(
        new Uri(authority, "11111111-1111-4111-8111-111111111111/oauth2/v2.0/token"),
        new FormUrlEncodedContent(new Dictionary<string, string>
        {
            ["grant_type"] = "client_credentials",
            ["client_id"] = "22222222-2222-4222-8222-222222222222",
            ["client_secret"] = "synthetic-client-secret",
            ["scope"] = "https://management.azure.com/.default",
        })).GetAwaiter().GetResult();
    Check(response.IsSuccessStatusCode, $"Setup: the token request answered {(int)response.StatusCode}.");
    return response.Content.ReadFromJsonAsync<JsonElement>().GetAwaiter().GetResult()
        .GetProperty("access_token").GetString()!;
}

static ArmClient Arm(HttpPipelinePolicy? observer = null)
{
    var options = new ArmClientOptions
    {
        Environment = new ArmEnvironment(
            Local("BLOB_RESOURCE_MANAGER", "https://localhost:7401/"), "https://management.azure.com/"),
    };
    options.Retry.MaxRetries = 0;
    if (observer != null) options.AddPolicy(observer, HttpPipelinePosition.PerRetry);
    return new ArmClient(new IssuedToken(Token()), Subscription, options);
}

// Creates the storage account through Azure Resource Manager in the resource group, as an application
// does in Azure. The application and its secret are the synthetic ones tenant.json seeds.
static StorageAccountResource CreateAccount(string account, string? marker = null)
{
    var groups = Arm().GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(Subscription))
        .GetResourceGroups();
    var group = groups.CreateOrUpdate(WaitUntil.Completed, "blob-acceptance",
        new ResourceGroupData(AzureLocation.WestUS)).Value;
    var content = new StorageAccountCreateOrUpdateContent(
        new StorageSku(StorageSkuName.StandardLrs), StorageKind.StorageV2, AzureLocation.WestUS);
    if (marker != null) content.Tags["marker"] = marker;
    return group.GetStorageAccounts().CreateOrUpdate(WaitUntil.Completed, account, content).Value;
}

// Returns the generated key1 of the account. In a run against Azure Double, it creates the account once.
static string AccountKey(string account)
{
    if (AzureKey() is { } azureKey) return azureKey;
    if (Keys.ByAccount.TryGetValue(account, out var cached)) return cached;
    var key = CreateAccount(account).GetKeys().FirstOrDefault(item => item.KeyName == "key1")?.Value;
    Check(!string.IsNullOrEmpty(key), "Read the storage account's key1.");
    return Keys.ByAccount[account] = key!;
}

static Uri Local(string setting, string fallback)
{
    var endpoint = new Uri(Environment.GetEnvironmentVariable(setting) ?? fallback);
    Check(endpoint.Scheme == "https" && endpoint.IsLoopback, $"Use an HTTPS loopback URL in {setting}.");
    return endpoint;
}

static void Check(bool success, string detail)
{
    if (!success) throw new ScenarioFailure(detail);
}

// Checks the exception, the x-ms-error-code header and the body's Code. A HEAD response has no body.
static void Reject(Action action, int status, string code, bool head = false)
{
    try { action(); }
    catch (RequestFailedException error) when (error.Status == status && error.ErrorCode == code)
    {
        var response = error.GetRawResponse()!;
        Check(response.Headers.TryGetValue("x-ms-error-code", out var header) && header == code,
            $"The x-ms-error-code header is {code}.");
        var body = response.Content.ToString();
        Check(head ? body.Length == 0 : XDocument.Parse(body.TrimStart('\uFEFF')).Root?.Element("Code")?.Value == code,
            head ? "A HEAD response has no body." : $"The body's Code is {code}.");
        return;
    }
    throw new ScenarioFailure($"The SDK did not reject the request with {status} {code}.");
}

static bool Listed(string name) =>
    Service().GetBlobContainers(prefix: name).Any(item => item.Name == name);

static BlobClient Greeting(string container) => Upload(Fresh(container).GetBlobClient("greeting.txt")).Blob;

static (BlobClient Blob, ETag ETag) Upload(BlobClient blob)
{
    var uploaded = blob.Upload(BinaryData.FromString("Hello, world!"), new BlobUploadOptions
    {
        HttpHeaders = new BlobHttpHeaders { ContentType = "text/plain" },
        Metadata = new Dictionary<string, string> { ["origin"] = "test" },
        Conditions = new BlobRequestConditions { IfNoneMatch = ETag.All },
    });
    Check(uploaded.GetRawResponse().Status == 201 && uploaded.Value.LastModified != default,
        "Upload the 13-byte blob, with Last-Modified.");
    return (blob, uploaded.Value.ETag);
}

static bool Origin(IDictionary<string, string> metadata) =>
    metadata.Count == 1 && metadata.TryGetValue("origin", out var value) && value == "test";

static void test_arm_create_storage_account()
{
    var account = "blobarm" + Guid.NewGuid().ToString("N")[..12];
    var data = CreateAccount(account).Data;
    Check(data.Id == StorageAccountResource.CreateResourceIdentifier(Subscription, "blob-acceptance", account),
        "The account's ID is in the subscription and resource group.");
    Check(data.Name == account && data.Location == AzureLocation.WestUS && data.Kind == StorageKind.StorageV2 &&
        data.Sku.Name == StorageSkuName.StandardLrs && data.ProvisioningState == StorageProvisioningState.Succeeded,
        "The created storage account's name, location, kind, SKU, and provisioning state.");
}

static void test_dotnet_arm_storage_lifecycle()
{
    const string groupName = "dotnet-lifecycle";
    var accountName = "lifecycle" + Guid.NewGuid().ToString("N")[..12];
    var subscriptionId = SubscriptionResource.CreateResourceIdentifier(Subscription);
    var endpoint = Local("BLOB_RESOURCE_MANAGER", "https://localhost:7401/");
    var trace = new ArmTrace();
    var subscription = Arm(trace).GetSubscriptionResource(subscriptionId);
    var group = subscription.GetResourceGroups()
        .CreateOrUpdate(WaitUntil.Completed, groupName, new ResourceGroupData(AzureLocation.WestUS)).Value;
    trace.Requests.Clear();
    var availability = subscription.CheckStorageAccountNameAvailability(
        new StorageAccountNameAvailabilityContent(accountName, StorageAccountResource.ResourceType));
    Check(availability.Value.IsNameAvailable == true, "The unused account name is available.");

    var account = group.GetStorageAccounts().CreateOrUpdate(
        WaitUntil.Completed, accountName, new StorageAccountCreateOrUpdateContent(
            new StorageSku(StorageSkuName.StandardLrs), StorageKind.StorageV2, AzureLocation.WestUS)).Value;
    var expected = StorageAccountResource.CreateResourceIdentifier(Subscription, groupName, accountName);
    var data = account.Get().Value.Data;
    Check(data.Id == expected && data.Name == accountName && data.Location == AzureLocation.WestUS &&
        data.Kind == StorageKind.StorageV2 && data.Sku.Name == StorageSkuName.StandardLrs,
        "The account has the requested identity, location, kind, and SKU.");
    Check(account.GetKeys().Select(key => key.KeyName).Order().SequenceEqual(["key1", "key2"]),
        "List the two account key names.");

    account.Delete(WaitUntil.Completed);
    account.Delete(WaitUntil.Completed);
    try
    {
        account.Get();
        throw new ScenarioFailure("GET found a deleted account.");
    }
    catch (RequestFailedException error) when (error.Status == 404 && error.ErrorCode == "ResourceNotFound")
    {
    }

    string Address(string resource) =>
        $"{endpoint.GetLeftPart(UriPartial.Authority)}{resource.ToLowerInvariant()}?api-version=2026-09-01";
    Check(trace.Requests.SequenceEqual([
        ("POST", Address($"{subscriptionId}/providers/Microsoft.Storage/checkNameAvailability"), 200, true),
        ("PUT", Address(expected.ToString()), 200, true),
        ("GET", Address(expected.ToString()), 200, true),
        ("POST", Address($"{expected}/listKeys"), 200, true),
        ("DELETE", Address(expected.ToString()), 200, true),
        ("DELETE", Address(expected.ToString()), 204, true),
        ("GET", Address(expected.ToString()), 404, true),
    ]), "ARM sends the expected requests with a bearer token and does not poll after DELETE.");
}

static void test_blob_recreate_isolation()
{
    const string target = "lifecycleblobtarget";
    const string control = "lifecycleblobcontrol";
    var targetAccount = CreateAccount(target);
    var controlAccount = CreateAccount(control);
    var oldKeys = targetAccount.GetKeys().Select(key => key.Value).ToArray();
    Check(oldKeys.Length == 2, "Read both original account keys.");

    BlockBlobClient Blob(string account, string key, bool create)
    {
        var options = new BlobClientOptions();
        options.Retry.MaxRetries = 0;
        var endpoint = new Uri(Endpoint(), $"/{account}/lifecycle");
        var container = new BlobContainerClient(endpoint, new StorageSharedKeyCredential(account, key), options);
        if (create) Check(container.Create().GetRawResponse().Status == 201, "Create the lifecycle container.");
        return container.GetBlockBlobClient("payload");
    }

    var original = Blob(target, oldKeys[0], true);
    var unrelated = Blob(control, controlAccount.GetKeys().First().Value, true);
    byte[] targetBytes = [1, 2, 3];
    byte[] controlBytes = [4, 5, 6];
    using var targetContent = new MemoryStream(targetBytes);
    using var controlContent = new MemoryStream(controlBytes);
    original.Upload(targetContent);
    unrelated.Upload(controlContent);
    Check(original.DownloadContent().Value.Content.ToArray().SequenceEqual(targetBytes), "Read the target payload.");
    Check(unrelated.DownloadContent().Value.Content.ToArray().SequenceEqual(controlBytes), "Read the control payload.");

    var updated = CreateAccount(target, "updated");
    Check(updated.Data.Tags["marker"] == "updated", "Repeat PUT changed the target tags.");
    Check(updated.GetKeys().Select(key => key.Value).SequenceEqual(oldKeys), "Repeat PUT preserved the target keys.");
    Check(original.DownloadContent().Value.Content.ToArray().SequenceEqual(targetBytes),
        "The original client reads the target payload after repeat PUT.");
    Check(unrelated.DownloadContent().Value.Content.ToArray().SequenceEqual(controlBytes),
        "Repeat PUT preserved the unrelated payload.");

    targetAccount.Delete(WaitUntil.Completed);
    var replacement = Blob(target, CreateAccount(target).GetKeys().First().Value, true);
    foreach (var key in oldKeys)
        Reject(() => Blob(target, key, false).DownloadContent(), 403, "AuthenticationFailed");
    Reject(() => replacement.DownloadContent(), 404, "BlobNotFound");
    Check(unrelated.DownloadContent().Value.Content.ToArray().SequenceEqual(controlBytes), "The control payload changed.");
}

static void test_arm_list_storage_account_keys()
{
    var account = CreateAccount(Account(Endpoint()));
    var first = account.GetKeys().ToArray();
    var second = account.GetKeys().ToArray();
    Check(first.Select(key => key.KeyName).SequenceEqual(["key1", "key2"]), "Keys named key1 and key2.");
    Check(first.All(key => key.Permissions == StorageAccountKeyPermission.Full &&
        Convert.FromBase64String(key.Value).Length > 0), "Full, non-empty base64 keys.");
    Check(first.Select(key => key.Value).SequenceEqual(second.Select(key => key.Value)), "Stable keys.");
    var blobs = Service(first[0].Value).GetBlobContainers().ToArray();
    Check(blobs != null, "key1 signs Blob Storage requests.");
}

static void test_container_create()
{
    var created = Service().GetBlobContainerClient("container-create").Create();
    var raw = created.GetRawResponse();
    Check(raw.Status == 201, "Create answers 201.");
    Check(raw.Headers.TryGetValue("ETag", out var tag) && Regex.IsMatch(tag, "^\"[^\"]+\"$") &&
        created.Value.ETag.ToString("H") == tag, "A quoted ETag header, which BlobContainerInfo returns.");
    Check(raw.Headers.TryGetValue("Last-Modified", out var date) && DateTimeOffset.TryParseExact(date, "R",
        CultureInfo.InvariantCulture, DateTimeStyles.AssumeUniversal, out var modified) &&
        created.Value.LastModified == modified,
        "An RFC 1123 Last-Modified header, which BlobContainerInfo returns.");
}

static void test_container_list_finds_created()
{
    Fresh("container-list");
    CheckContainerList(Service().GetBlobContainers(prefix: "container-list").AsPages());
}

static void CheckContainerList(IEnumerable<Page<BlobContainerItem>> pages)
{
    var listed = Items(pages);
    Check(listed.Length == 1 && listed[0].Name == "container-list" &&
        listed[0].Properties.ETag.ToString().Length > 0 && listed[0].Properties.LastModified != default,
        "Exactly the created container, with its ETag and Last-Modified.");
}

// A listing's items. Page boundaries are the service's choice, so only each page's status is checked.
static T[] Items<T>(IEnumerable<Page<T>> pages) => pages.SelectMany(page =>
{
    Check(page.GetRawResponse().Status == 200, "Listing answers 200.");
    return page.Values;
}).ToArray();

static void test_container_delete()
{
    var container = Fresh("container-delete");
    Check(container.Delete().Status == 202, "Delete answers 202.");
    Check(!Listed("container-delete"), "The deleted container isn't listed.");
}

static void test_container_create_already_exists()
{
    Fresh("container-exists");
    var before = ListedETag("container-exists");
    var counter = new Counter();
    Reject(() => Service(counter: counter).GetBlobContainerClient("container-exists").Create(), 409,
        "ContainerAlreadyExists");
    Check(counter.Requests == 1, "The client doesn't retry.");
    Check(ListedETag("container-exists") == before, "The existing container is unchanged.");
}

static ETag ListedETag(string name) =>
    Service().GetBlobContainers(prefix: name).Single(item => item.Name == name).Properties.ETag;

static void test_container_create_invalid_name()
{
    var counter = new Counter();
    Reject(() => Service(counter: counter).GetBlobContainerClient("Invalid_Name").Create(), 400,
        "InvalidResourceName");
    Check(counter.Requests == 1, "Exactly one request is sent.");
    Check(Service().GetBlobContainers().All(item => item.Name != "Invalid_Name"), "No container is created.");
}

static void test_blob_upload_download_round_trip()
{
    Fresh("round-trip");
    var counter = new Counter();
    var (blob, uploaded) = Upload(
        Service(counter: counter).GetBlobContainerClient("round-trip").GetBlobClient("greeting.txt"));
    Check(counter.Requests == 1 && !counter.Queries.Single().Contains("comp=block"),
        "The upload is one request with no Put Block.");
    var downloaded = blob.DownloadContent();
    var details = downloaded.Value.Details;
    Check(downloaded.GetRawResponse().Status == 200, "Download answers 200.");
    Check(downloaded.Value.Content.ToString() == "Hello, world!" && downloaded.Value.Content.ToArray().Length == 13,
        "Identical bytes.");
    Check(details.ContentType == "text/plain" && details.ContentLength == 13 && details.ETag == uploaded &&
        details.BlobType == BlobType.Block && Origin(details.Metadata),
        "Content type, length, ETag, blob type, and metadata.");
}

static void test_blob_get_properties()
{
    var blob = Fresh("properties").GetBlobClient("greeting.txt");
    var uploaded = blob.Upload(BinaryData.FromString("Hello, world!"), new BlobUploadOptions
    {
        HttpHeaders = new BlobHttpHeaders { ContentType = "text/plain" },
        Metadata = new Dictionary<string, string> { ["origin"] = "test" },
    }).Value.ETag;
    var properties = blob.GetProperties();
    var value = properties.Value;
    Check(properties.GetRawResponse().Status == 200 && properties.GetRawResponse().Content.ToArray().Length == 0,
        "Properties answer 200 with no body.");
    Check(value.ContentLength == 13 && value.ContentType == "text/plain" && Origin(value.Metadata) &&
        value.ETag == uploaded && value.BlobType == BlobType.Block && value.LastModified != default,
        "Length, content type, metadata, ETag, and blob type.");
}

static void test_blob_upload_without_overwrite_conflicts()
{
    var blob = Greeting("no-overwrite");
    var before = blob.GetProperties().Value.ETag;
    Reject(() => blob.Upload(BinaryData.FromString("Another payload")), 409, "BlobAlreadyExists");
    var after = blob.DownloadContent().Value;
    Check(after.Content.ToString() == "Hello, world!" && after.Details.ETag == before,
        "The blob keeps its bytes and ETag.");
}

static void test_blob_upload_with_overwrite()
{
    var blob = Greeting("overwrite");
    var before = blob.GetProperties().Value.ETag;
    var replaced = blob.Upload(BinaryData.FromString("Twenty bytes of text"), overwrite: true);
    Check(replaced.GetRawResponse().Status == 201 && replaced.Value.ETag != before, "A new ETag.");
    var downloaded = blob.DownloadContent();
    Check(downloaded.GetRawResponse().Status == 200, "Download answers 200.");
    var after = downloaded.Value;
    Check(after.Content.ToString() == "Twenty bytes of text" && after.Details.ContentLength == 20 &&
        after.Details.ETag == replaced.Value.ETag, "The new content and ETag.");
}

static void test_blob_list_by_prefix()
{
    var container = Fresh("list-prefix");
    foreach (var name in new[] { "logs/a.txt", "logs/b.txt", "data/c.txt" })
        container.GetBlobClient(name).Upload(BinaryData.FromString(name));
    CheckBlobList(container.GetBlobs(BlobTraits.None, BlobStates.None, "logs/", CancellationToken.None).AsPages());
}

static void CheckBlobList(IEnumerable<Page<BlobItem>> pages)
{
    var listed = Items(pages);
    Check(listed.Select(item => item.Name).Order().SequenceEqual(["logs/a.txt", "logs/b.txt"]),
        "Only the blobs under logs/.");
    Check(listed.All(item => item.Properties.BlobType == BlobType.Block && item.Properties.ContentLength == 10 &&
        item.Properties.ETag != null && item.Properties.LastModified != null),
        "Each blob's type, length, ETag, and Last-Modified.");
}

static void test_blob_delete_then_missing()
{
    var blob = Greeting("delete-blob");
    Check(blob.Delete().Status == 202, "Delete answers 202.");
    Reject(() => blob.DownloadContent(), 404, "BlobNotFound");
    Reject(() => blob.GetProperties(), 404, "BlobNotFound", head: true);
}

static void test_container_not_found()
{
    var container = Service().GetBlobContainerClient("missing-container");
    Reject(() => container.GetBlobClient("file.txt").Upload(BinaryData.FromString("data")), 404,
        "ContainerNotFound");
    Reject(() => container.Delete(), 404, "ContainerNotFound");
    Check(!Listed("missing-container"), "No container is created.");
}

static void test_wrong_key_refused()
{
    AccountKey(Account(Endpoint()));
    var counter = new Counter();
    var wrong = Convert.ToBase64String(RandomNumberGenerator.GetBytes(64));
    Reject(() => Service(wrong, counter).GetBlobContainers().ToArray(), 403, "AuthenticationFailed");
    Check(counter.Requests == 1, "The client doesn't retry.");
}

static void test_common_shared_key_blob_flow()
{
    var service = Service();
    var container = service.GetBlobContainerClient("common-flow");
    Check(container.Create().GetRawResponse().Status == 201, "Container_Create 201.");
    var containers = Items(service.GetBlobContainers(prefix: "common-flow").AsPages());
    Check(containers.Any(item => item.Name == "common-flow"), "Listing containers finds common-flow.");
    var blob = container.GetBlobClient("a.txt");
    var uploaded = blob.Upload(BinaryData.FromString("Shared Key"), new BlobUploadOptions
    {
        HttpHeaders = new BlobHttpHeaders { ContentType = "text/plain" },
    });
    Check(uploaded.GetRawResponse().Status == 201, "Upload 201.");
    var properties = blob.GetProperties();
    Check(properties.GetRawResponse().Status == 200 && properties.Value.ContentLength == 10 &&
        properties.Value.ContentType == "text/plain", "Properties answer 200.");
    var downloaded = blob.DownloadContent();
    Check(downloaded.GetRawResponse().Status == 200 && downloaded.Value.Content.ToString() == "Shared Key",
        "Download answers 200 with the bytes.");
    var blobs = Items(container.GetBlobs(BlobTraits.None, BlobStates.None, "a", CancellationToken.None).AsPages());
    Check(blobs.Any(item => item.Name == "a.txt"), "Listing blobs finds a.txt.");
    Check(blob.Delete().Status == 202, "Blob delete 202.");
    Check(container.Delete().Status == 202, "Container delete 202.");
}

static void test_container_get_properties()
{
    var container = Service().GetBlobContainerClient("container-properties");
    var created = container.Create(metadata: new Dictionary<string, string> { ["origin"] = "test" });
    var properties = container.GetProperties();
    var value = properties.Value;
    Check(created.GetRawResponse().Status == 201 && properties.GetRawResponse().Status == 200,
        "Create 201 and Get Container Properties 200.");
    Check(Origin(value.Metadata) && value.ETag == created.Value.ETag && value.LastModified != default &&
        value.LeaseState == LeaseState.Available && value.LeaseStatus == LeaseStatus.Unlocked,
        "Metadata set at creation, ETag, Last-Modified, and no lease.");
}

static void test_container_set_metadata()
{
    var container = Service().GetBlobContainerClient("container-metadata");
    var before = container.Create(metadata: new Dictionary<string, string> { ["origin"] = "test" }).Value.ETag;
    var replaced = container.SetMetadata(new Dictionary<string, string> { ["stage"] = "two" });
    var after = container.GetProperties().Value;
    Check(replaced.GetRawResponse().Status == 200 && replaced.Value.ETag != before &&
        after.ETag == replaced.Value.ETag && after.Metadata.Count == 1 && after.Metadata["stage"] == "two",
        "The new metadata replaces the old, with a new ETag.");
    Check(container.SetMetadata(new Dictionary<string, string>()).GetRawResponse().Status == 200 &&
        container.GetProperties().Value.Metadata.Count == 0, "An empty set clears the metadata.");
}

static void test_container_set_metadata_invalid()
{
    var container = Service().GetBlobContainerClient("container-metadata-invalid");
    container.Create(metadata: new Dictionary<string, string> { ["origin"] = "test" });
    Reject(() => container.SetMetadata(new Dictionary<string, string> { ["not-valid"] = "x" }), 400,
        "InvalidMetadata");
    Check(Origin(container.GetProperties().Value.Metadata), "The metadata is unchanged.");
}

static void test_blob_set_metadata()
{
    var blob = Greeting("blob-metadata");
    var before = blob.GetProperties().Value.ETag;
    var replaced = blob.SetMetadata(new Dictionary<string, string> { ["stage"] = "two" });
    var after = blob.GetProperties().Value;
    Check(replaced.GetRawResponse().Status == 200 && replaced.Value.ETag != before &&
        after.ETag == replaced.Value.ETag && after.Metadata.Count == 1 && after.Metadata["stage"] == "two" &&
        after.ContentType == "text/plain", "The new metadata replaces the old, with a new ETag.");
    Check(blob.SetMetadata(new Dictionary<string, string>()).GetRawResponse().Status == 200 &&
        blob.GetProperties().Value.Metadata.Count == 0, "An empty set clears the metadata.");
}

static void test_blob_set_metadata_invalid()
{
    var blob = Greeting("blob-metadata-invalid");
    Reject(() => blob.SetMetadata(new Dictionary<string, string> { ["not-valid"] = "x" }), 400,
        "InvalidMetadata");
    Check(Origin(blob.GetProperties().Value.Metadata), "The metadata is unchanged.");
}

static void test_blob_set_http_headers()
{
    var blob = Greeting("blob-headers");
    var digest = MD5.HashData("Hello, world!"u8.ToArray());
    var set = blob.SetHttpHeaders(new BlobHttpHeaders
    {
        ContentType = "text/html",
        ContentEncoding = "identity",
        ContentLanguage = "en",
        ContentDisposition = "inline",
        CacheControl = "no-cache",
        ContentHash = digest,
    });
    var value = blob.GetProperties().Value;
    Check(set.GetRawResponse().Status == 200 && value.ETag == set.Value.ETag &&
        value.ContentType == "text/html" && value.ContentEncoding == "identity" &&
        value.ContentLanguage == "en" && value.ContentDisposition == "inline" &&
        value.CacheControl == "no-cache" && value.ContentHash.SequenceEqual(digest),
        "Each content property is set.");
    Check(blob.SetHttpHeaders(new BlobHttpHeaders()).GetRawResponse().Status == 200, "Clearing answers 200.");
    var cleared = blob.GetProperties().Value;
    Check(string.IsNullOrEmpty(cleared.ContentType) && string.IsNullOrEmpty(cleared.ContentEncoding) &&
        string.IsNullOrEmpty(cleared.ContentLanguage) && string.IsNullOrEmpty(cleared.ContentDisposition) &&
        string.IsNullOrEmpty(cleared.CacheControl) && (cleared.ContentHash?.Length ?? 0) == 0 &&
        Origin(cleared.Metadata), "A property left out is cleared, and the metadata stays.");
    Check(blob.DownloadContent().Value.Details.ContentType == "application/octet-stream",
        "A download without a content type answers the default.");
}

static void test_blob_set_http_headers_invalid_md5()
{
    var blob = Greeting("blob-headers-invalid-md5");
    Reject(() => blob.SetHttpHeaders(new BlobHttpHeaders { ContentHash = new byte[3] }), 400, "InvalidMd5");
    Check(blob.GetProperties().Value.ContentType == "text/plain", "The properties are unchanged.");
}

static void test_blob_download_range()
{
    var blob = Greeting("range");
    foreach (var (range, content, contentRange) in new[]
    {
        (new HttpRange(7, 5), "world", "bytes 7-11/13"),
        (new HttpRange(7), "world!", "bytes 7-12/13"),
    })
    {
        var part = blob.DownloadContent(new BlobDownloadOptions { Range = range });
        Check(part.GetRawResponse().Status == 206 && part.Value.Content.ToString() == content &&
            part.Value.Details.ContentRange == contentRange, $"The range answers 206 with {contentRange}.");
    }
}

static void test_blob_download_range_invalid()
{
    var blob = Greeting("range-invalid");
    Reject(() => blob.DownloadContent(new BlobDownloadOptions { Range = new HttpRange(13) }), 416,
        "InvalidRange");
}

static void test_blob_download_chunked()
{
    var container = Fresh("chunked");
    var options = new BlobDownloadToOptions
    {
        TransferOptions = new StorageTransferOptions
        {
            InitialTransferSize = 4,
            MaximumTransferSize = 4,
            MaximumConcurrency = 1,
        },
    };
    Upload(container.GetBlobClient("greeting.txt"));
    var counter = new Counter();
    using var whole = new MemoryStream();
    Service(counter: counter).GetBlobContainerClient("chunked").GetBlobClient("greeting.txt")
        .DownloadTo(whole, options);
    Check(whole.ToArray().SequenceEqual("Hello, world!"u8.ToArray()) && counter.Requests == 4,
        "Four ranged requests give the 13 bytes.");
    var empty = container.GetBlobClient("empty.bin");
    empty.Upload(BinaryData.FromBytes(Array.Empty<byte>()));
    using var nothing = new MemoryStream();
    empty.DownloadTo(nothing, options);
    Check(nothing.Length == 0, "An empty blob downloads as no bytes.");
}

static void test_blob_download_if_match_stale()
{
    Fresh("if-match");
    var (blob, stale) = Upload(Service().GetBlobContainerClient("if-match").GetBlobClient("greeting.txt"));
    blob.Upload(BinaryData.FromString("Twenty bytes of text"), overwrite: true);
    Reject(() => blob.DownloadContent(new BlobDownloadOptions
    {
        Conditions = new BlobRequestConditions { IfMatch = stale },
    }), 412, "ConditionNotMet");
}

// Runs the listing assertions on results split across pages, which a service may return at any
// point. The driver image's build runs this, and an exception fails the build.
static void CheckPaging()
{
    var now = DateTimeOffset.UnixEpoch.AddDays(1);
    var container = BlobsModelFactory.BlobContainerItem("container-list",
        BlobsModelFactory.BlobContainerProperties(now, new ETag("\"1\"")));
    CheckContainerList([Split<BlobContainerItem>(200), Split(200, container), Split<BlobContainerItem>(200)]);
    BlobItem Block(string name) => BlobsModelFactory.BlobItem(name, false,
        BlobsModelFactory.BlobItemProperties(false, contentLength: 10, blobType: BlobType.Block,
            eTag: new ETag("\"1\""), lastModified: now));
    CheckBlobList([Split(200, Block("logs/a.txt")), Split(200, Block("logs/b.txt"))]);
    MustFail(() => CheckContainerList([Split(200, container), Split(200, container)]));
    MustFail(() => CheckBlobList([Split(200, Block("logs/a.txt")), Split(500, Block("logs/b.txt"))]));
}

static Page<T> Split<T>(int status, params T[] items) => Page<T>.FromValues(items, null, new Answered(status));

static void MustFail(Action assertion)
{
    try { assertion(); }
    catch (ScenarioFailure) { return; }
    throw new InvalidOperationException("A listing assertion accepted a wrong result.");
}

partial class Program
{
    const string Subscription = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const string AzureSuffix = ".blob.core.windows.net";
}

sealed class ScenarioFailure(string message) : Exception(message);

// One case's result. Every run reports the exchanges, and a run against Azure also the responses.
#pragma warning disable IDE1006
sealed record Case(
    string id, string outcome, string detail, string[] tests,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string[]? responses = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] JsonObject[]? exchanges = null);
#pragma warning restore IDE1006

// Counts the requests the client sends, retries included.
sealed class Counter : HttpPipelineSynchronousPolicy
{
    public List<string> Queries { get; } = [];

    public int Requests => Queries.Count;

    public override void OnSendingRequest(HttpMessage message) => Queries.Add(message.Request.Uri.Query);
}

sealed class ArmTrace : HttpPipelineSynchronousPolicy
{
    public List<(string Method, string Url, int Status, bool Bearer)> Requests { get; } = [];

    public override void OnReceivedResponse(HttpMessage message)
    {
        var uri = message.Request.Uri.ToUri();
        var url = $"{uri.GetLeftPart(UriPartial.Authority)}{uri.AbsolutePath.ToLowerInvariant()}{uri.Query}";
        var bearer = message.Request.Headers.TryGetValue("Authorization", out var value) &&
            value.StartsWith("Bearer ", StringComparison.Ordinal);
        Requests.Add((message.Request.Method.ToString(), url, message.Response.Status, bearer));
    }
}

// Hands the Resource Manager client the token the setup request returned.
sealed class IssuedToken(string token) : TokenCredential
{
    public override AccessToken GetToken(TokenRequestContext context, CancellationToken cancellation) =>
        new(token, DateTimeOffset.UtcNow.AddMinutes(5));

    public override ValueTask<AccessToken> GetTokenAsync(TokenRequestContext context, CancellationToken cancellation) =>
        ValueTask.FromResult(GetToken(context, cancellation));
}

// A response with only a status, for the pages CheckPaging builds.
sealed class Answered(int status) : Response
{
    public override int Status => status;
    public override string ReasonPhrase => "";
    public override Stream? ContentStream { get; set; }
    public override string ClientRequestId { get; set; } = "";
    public override void Dispose() { }
    protected override bool ContainsHeader(string name) => false;
    protected override IEnumerable<HttpHeader> EnumerateHeaders() => [];

    protected override bool TryGetHeader(string name, out string value)
    {
        value = "";
        return false;
    }

    protected override bool TryGetHeaderValues(string name, out IEnumerable<string> values)
    {
        values = [];
        return false;
    }
}

static class Keys
{
    public static readonly Dictionary<string, string> ByAccount = [];
}
