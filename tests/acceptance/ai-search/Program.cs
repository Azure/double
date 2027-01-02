using System.Net;
using System.Net.Http.Json;
using System.Net.Security;
using System.Net.Sockets;
using System.Reflection;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Search.Documents;
using Azure.Search.Documents.Indexes;
using Azure.Search.Documents.Indexes.Models;
using Azure.Search.Documents.Models;

// The released Azure.Search.Documents 12.1.0 and Azure.Identity 1.21.0 clients, unchanged, against
// Azure Double's AI Search listener. The run creates the search service through the management API,
// and refuses one that already exists, whose indexes another run may own. Each test creates what it
// reads through the clients, after it empties that service.
if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return;
}

var tests = new Dictionary<string, Action>
{
    ["create-and-read-index"] = test_create_and_read_index,
    ["list-and-delete-index"] = test_list_and_delete_index,
    ["document-batch"] = test_document_batch,
    ["document-batch-limit"] = test_document_batch_limit,
    ["date-milliseconds"] = test_date_milliseconds,
    ["get-document-and-count"] = test_get_document_and_count,
    ["search-all-paged-ordered"] = test_search_all_paged_ordered,
    ["search-filter"] = test_search_filter,
    ["search-simple-term"] = test_search_simple_term,
    ["search-total-count"] = test_search_total_count,
    ["search-follows-pages"] = test_search_follows_pages,
    ["query-key-reads-and-searches"] = test_query_key_reads_and_searches,
    ["query-key-create-index-refused"] = test_query_key_create_index_refused,
    ["query-key-upload-refused"] = test_query_key_upload_refused,
    ["entra-token-all-operations"] = test_entra_token_all_operations,
    ["entra-reader-only-reads"] = test_entra_reader_only_reads,
    ["entra-no-role-refused"] = test_entra_no_role_refused,
    ["error-document-not-found"] = test_error_document_not_found,
    ["error-index-not-found"] = test_error_index_not_found,
};
if (args is ["--results", var results])
{
    var cases = tests.Select(test =>
    {
        try
        {
            test.Value();
            return Result(test.Key, "passed", "The released AI Search client matched the expected result.");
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
    File.WriteAllText(results, JsonSerializer.Serialize(new { cases }));
    return;
}
tests.Single(test => TestName(test.Key) == args.Single()).Value();

static string TestName(string id) => "test_" + id.Replace('-', '_');
static object Result(string id, string outcome, string detail) =>
    new { id, outcome, detail, tests = new[] { $"tests/acceptance/ai-search/Program.cs::{TestName(id)}" } };

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

// The search service's HTTPS endpoint, such as https://ai-search.azure-double.localhost:7409/.
static Uri Endpoint() => Local.Endpoint("AI_SEARCH_ENDPOINT", null, "https");

static SearchClientOptions Options()
{
    var options = new SearchClientOptions { Transport = Local.Transport };
    options.Retry.MaxRetries = 0;
    return options;
}

// The management API on the portal listener, such as http://127.0.0.1:7400/. These are test setup
// requests, not a released client.
static HttpResponseMessage Send(HttpMethod method, string path, JsonNode? body = null)
{
    var portal = Local.Endpoint("AI_SEARCH_PORTAL", "http://127.0.0.1:7400/", "http");
    using var request = new HttpRequestMessage(method, new Uri(portal, path))
    {
        Content = body == null ? null : JsonContent.Create(body),
    };
    return Local.Http.SendAsync(request).GetAwaiter().GetResult();
}

static JsonNode Manage(HttpMethod method, string path, JsonNode? body = null)
{
    using var response = Send(method, path, body);
    Check(response.IsSuccessStatusCode, $"Setup: {method} {path} answered {(int)response.StatusCode}.");
    return JsonNode.Parse(response.Content.ReadAsStringAsync().GetAwaiter().GetResult())!;
}

static JsonNode ServiceKeys() => (Service.Keys ??= new(CreateService)).Value;

// The search service this run creates, with its keys. The service takes tokens of the tenant this
// imports first, and grants its callers their roles. A service that already exists may hold another
// run's indexes, which Empty would delete, so the run refuses it before it changes anything.
static JsonNode CreateService()
{
    Local.CheckRefusals();
    using (var shown = Send(HttpMethod.Get, "api/management/ai-search/service"))
    {
        if (shown.IsSuccessStatusCode)
            throw new ScenarioFailure("Setup: the search service already exists, and another run may own its indexes. Run against an Azure Double that this run starts with empty state.");
        Check(shown.StatusCode == HttpStatusCode.NotFound, $"Setup: reading the search service answered {(int)shown.StatusCode}.");
    }
    Caller[] callers = [Caller.Operator, Caller.Reader, Caller.Stranger];
    var principals = new JsonArray(new JsonObject
    {
        ["id"] = "44444444-4444-4444-8444-444444444444",
        ["appId"] = "55555555-5555-4555-8555-555555555555",
        ["servicePrincipalNames"] = new JsonArray("https://search.azure.com"),
    });
    foreach (var caller in callers)
        principals.Add(new JsonObject { ["id"] = caller.ObjectId, ["appId"] = caller.ClientId });
    Manage(HttpMethod.Post, "api/management/tenants", new JsonObject
    {
        ["document"] = new JsonObject
        {
            ["organization"] = new JsonObject { ["id"] = Caller.Tenant, ["displayName"] = "Contoso Search" },
            ["applications"] = new JsonArray(callers.Select(caller =>
                (JsonNode)new JsonObject { ["id"] = caller.ApplicationId, ["appId"] = caller.ClientId }).ToArray()),
            ["servicePrincipals"] = principals,
        },
    });
    return Manage(HttpMethod.Post, "api/management/ai-search/service", new JsonObject
    {
        ["tenant"] = Caller.Tenant,
        ["grants"] = new JsonObject
        {
            [Caller.Operator.ObjectId] = "Search Service Contributor, Search Index Data Contributor",
            [Caller.Reader.ObjectId] = "Search Index Data Reader",
        },
    });
}

// A client that signs in as `caller` with a secret the management API makes now, at the product's
// authority, which AI_SEARCH_AUTHORITY names, such as https://localhost:7402/.
static SearchIndexClient SignedIn(Caller caller)
{
    var password = Manage(HttpMethod.Post,
        $"api/management/tenants/{Caller.Tenant}/applications/{caller.ApplicationId}/add-password", new JsonObject());
    var options = new ClientSecretCredentialOptions
    {
        AuthorityHost = Local.Endpoint("AI_SEARCH_AUTHORITY", null, "https"),
#if AZURE_DOUBLE_TEST
        // WARNING: Don't keep this setting in production code. It turns off authority
        // validation, so the client doesn't confirm that its sign-in server is a genuine
        // Microsoft one. It's off here only because the client can't validate Azure
        // Double's authority:
        // https://github.com/Azure/double/blob/main/docs/services/entra/differences.md#client-validation
        // and https://github.com/Azure/double/issues/986
        DisableInstanceDiscovery = true,
#endif
        Transport = Local.Transport,
    };
    options.Retry.MaxRetries = 0;
    var credential = new ClientSecretCredential(Caller.Tenant, caller.ClientId, password["secretText"]!.GetValue<string>(), options);
    return new SearchIndexClient(Endpoint(), credential, Options());
}

static AzureKeyCredential AdminKey() => new(ServiceKeys()["primaryKey"]!.GetValue<string>());
static AzureKeyCredential QueryKey() => new(ServiceKeys()["queryKey"]!.GetValue<string>());

static SearchIndexClient Indexes(AzureKeyCredential key) => new(Endpoint(), key, Options());

// An admin client on a search service that holds no index. The run created the service, so every
// index on it is the run's own.
static SearchIndexClient Empty()
{
    var indexes = Indexes(AdminKey());
    foreach (var name in indexes.GetIndexNames().ToList()) indexes.DeleteIndex(name);
    return indexes;
}

static SearchIndex Hotels(string name) => new(name, new[]
{
    new SearchField("HotelId", SearchFieldDataType.String) { IsKey = true, IsSearchable = false, IsFilterable = true, IsSortable = false, IsFacetable = false },
    new SearchField("Description", SearchFieldDataType.String) { IsKey = false, IsSearchable = true, IsFilterable = false, IsSortable = false, IsFacetable = false },
    new SearchField("Rating", SearchFieldDataType.Double) { IsKey = false, IsSearchable = false, IsFilterable = true, IsSortable = true, IsFacetable = true },
    new SearchField("ParkingIncluded", SearchFieldDataType.Boolean) { IsKey = false, IsSearchable = false, IsFilterable = true, IsSortable = false, IsFacetable = true },
    new SearchField("LastRenovationDate", SearchFieldDataType.DateTimeOffset) { IsKey = false, IsSearchable = false, IsFilterable = true, IsSortable = true, IsFacetable = false },
    new SearchField("Tags", SearchFieldDataType.Collection(SearchFieldDataType.String)) { IsKey = false, IsSearchable = true, IsFilterable = true, IsSortable = false, IsFacetable = true },
});

static SearchDocument Hotel(string id, string description, double rating, bool parking, string renovated, params string[] tags) => new()
{
    ["HotelId"] = id,
    ["Description"] = description,
    ["Rating"] = rating,
    ["ParkingIncluded"] = parking,
    ["LastRenovationDate"] = DateTimeOffset.Parse(renovated, System.Globalization.CultureInfo.InvariantCulture),
    ["Tags"] = tags,
};

static SearchDocument[] Three() =>
[
    Hotel("1", "Quiet hotel near the lake", 4.5, true, "2020-01-01T00:00:00Z", "pool", "wifi"),
    Hotel("2", "Budget motel by the highway", 3.0, false, "2015-06-01T00:00:00Z", "wifi"),
    Hotel("3", "Resort with a lake view and spa", 4.0, false, "2022-03-15T00:00:00Z", "spa", "pool"),
];

static SearchDocument[] Five() =>
[
    .. Three(),
    Hotel("4", "Downtown business hotel", 2.0, true, "2018-09-01T00:00:00Z", "wifi", "gym"),
    Hotel("5", "Old roadside inn", 1.5, true, "2010-04-01T00:00:00Z"),
];

// Creates the index hotels on an empty service and uploads `documents` with the admin key.
static SearchClient Seed(SearchDocument[] documents)
{
    var indexes = Empty();
    Check(indexes.CreateIndex(Hotels("hotels")).GetRawResponse().Status == 201, "Create the index hotels.");
    var client = indexes.GetSearchClient("hotels");
    if (documents.Length > 0)
    {
        var batch = IndexDocumentsBatch.Create(documents.Select(IndexDocumentsAction.Upload).ToArray());
        var indexed = client.IndexDocuments(batch, new IndexDocumentsOptions { ThrowOnAnyError = false });
        Check(indexed.GetRawResponse().Status == 200, "Upload the fixture documents.");
    }
    return client;
}

static List<string> HotelIds(SearchResults<SearchDocument> results) =>
    results.GetResults().Select(result => result.Document.GetString("HotelId")).ToList();

static List<string> Sorted(IEnumerable<string> keys) => keys.Order(StringComparer.Ordinal).ToList();

static void Same(IEnumerable<string> actual, string[] expected, string what) =>
    Check(actual.SequenceEqual(expected), $"{what}: got [{string.Join(",", actual)}], expected [{string.Join(",", expected)}].");

static void Check(bool success, string detail)
{
    if (!success) throw new ScenarioFailure(detail);
}

static void Refused(Action action, int status, string what)
{
    try
    {
        action();
    }
    catch (RequestFailedException error) when (error.Status == status)
    {
        return;
    }
    throw new ScenarioFailure($"{what} wasn't refused with {status}.");
}

static void test_create_and_read_index()
{
    var indexes = Empty();
    var created = indexes.CreateIndex(Hotels("hotels"));
    Check(created.GetRawResponse().Status == 201, "Indexes_Create answers 201.");
    var read = indexes.GetIndex("hotels");
    Check(read.GetRawResponse().Status == 200, "Indexes_Get answers 200.");
    Check(read.Value.Name == "hotels", "The index is named hotels.");
    var expected = Hotels("hotels").Fields;
    Check(read.Value.Fields.Count == expected.Count, "The index has exactly the six fields.");
    foreach (var (got, sent) in read.Value.Fields.Zip(expected))
    {
        Check(got.Name == sent.Name && got.Type == sent.Type && got.IsKey == sent.IsKey
            && got.IsSearchable == sent.IsSearchable && got.IsFilterable == sent.IsFilterable
            && got.IsSortable == sent.IsSortable && got.IsFacetable == sent.IsFacetable,
            $"The field {sent.Name} reads back as it was sent.");
    }
}

static void test_list_and_delete_index()
{
    var indexes = Empty();
    foreach (var name in new[] { "hotels-a", "hotels-b" })
    {
        var index = new SearchIndex(name, new[] { new SearchField("HotelId", SearchFieldDataType.String) { IsKey = true } });
        Check(indexes.CreateIndex(index).GetRawResponse().Status == 201, $"Create {name}.");
    }
    Same(Sorted(indexes.GetIndexes().Select(index => index.Name)), ["hotels-a", "hotels-b"], "GetIndexes");
    Same(Sorted(indexes.GetIndexNames()), ["hotels-a", "hotels-b"], "GetIndexNames");
    Check(indexes.DeleteIndex("hotels-b").Status == 204, "Indexes_Delete answers 204.");
    Same(Sorted(indexes.GetIndexNames()), ["hotels-a"], "GetIndexNames after the delete");
}

static void test_document_batch()
{
    var client = Seed([]);
    var options = new IndexDocumentsOptions { ThrowOnAnyError = false };
    var uploaded = client.IndexDocuments(IndexDocumentsBatch.Create(Three().Select(IndexDocumentsAction.Upload).ToArray()), options);
    CheckResults(uploaded, ["1", "2", "3"]);
    var changed = client.IndexDocuments(IndexDocumentsBatch.Create(
        IndexDocumentsAction.Merge(new SearchDocument { ["HotelId"] = "1", ["Rating"] = 5.0 }),
        IndexDocumentsAction.Delete(new SearchDocument { ["HotelId"] = "3" })), options);
    CheckResults(changed, ["1", "3"]);
}

static void test_document_batch_limit()
{
    var client = Seed([]);
    var options = new IndexDocumentsOptions { ThrowOnAnyError = false };
    IndexDocumentsBatch<SearchDocument> Uploads(int first, int count) => IndexDocumentsBatch.Create(
        Enumerable.Range(first, count).Select(key => IndexDocumentsAction.Upload(new SearchDocument { ["HotelId"] = $"{key}" })).ToArray());
    var full = client.IndexDocuments(Uploads(0, 1000), options);
    CheckResults(full, Enumerable.Range(0, 1000).Select(key => $"{key}").ToArray());
    Refused(() => client.IndexDocuments(Uploads(1000, 1001), options), 413, "A batch of 1,001 actions");
    Check(client.GetDocumentCount().Value == 1000, "The document count is still 1,000.");
    Refused(() => client.GetDocument<SearchDocument>("1000"), 404, "Reading a document of the refused batch");
}

static void test_date_milliseconds()
{
    var client = Seed([]);
    var sent = DateTimeOffset.Parse("2024-04-15T10:30:09.7552052Z", System.Globalization.CultureInfo.InvariantCulture);
    var uploaded = client.IndexDocuments(IndexDocumentsBatch.Upload(new[]
    {
        new SearchDocument { ["HotelId"] = "1", ["LastRenovationDate"] = sent },
    }));
    CheckResults(uploaded, ["1"]);
    var read = client.GetDocument<SearchDocument>("1").Value.GetDateTimeOffset("LastRenovationDate");
    var expected = new DateTimeOffset(2024, 4, 15, 10, 30, 9, 755, TimeSpan.Zero);
    Check(read == expected && read?.Offset == TimeSpan.Zero,
        $"LastRenovationDate reads back as {read:O}, expected {expected:O}.");
}

static void CheckResults(Response<IndexDocumentsResult> response, string[] keys)
{
    Check(response.GetRawResponse().Status == 200, "Documents_Index answers 200.");
    var results = response.Value.Results;
    Same(results.Select(result => result.Key), keys, "The result keys, in action order");
    foreach (var result in results)
        Check(result.Succeeded && result.Status is >= 200 and <= 299 && result.ErrorMessage == null,
            $"The action for {result.Key} succeeded.");
}

static void test_get_document_and_count()
{
    var client = Seed(Three());
    var read = client.GetDocument<SearchDocument>("1");
    Check(read.GetRawResponse().Status == 200, "Documents_Get answers 200.");
    var document = read.Value;
    Check(document.GetString("HotelId") == "1", "HotelId is 1.");
    Check(document.GetString("Description") == "Quiet hotel near the lake", "Description reads back.");
    Check(document.GetDouble("Rating") == 4.5, "Rating is 4.5.");
    Check(document.GetBoolean("ParkingIncluded") == true, "ParkingIncluded is true.");
    Check(document.GetDateTimeOffset("LastRenovationDate") == new DateTimeOffset(2020, 1, 1, 0, 0, 0, TimeSpan.Zero),
        "LastRenovationDate is 2020-01-01T00:00:00Z.");
    Same(document.GetStringCollection("Tags"), ["pool", "wifi"], "Tags");
    Check(client.GetDocumentCount().Value == 3, "The document count is 3.");
}

static void test_search_all_paged_ordered()
{
    var client = Seed(Five());
    var every = client.Search<SearchDocument>("*");
    Check(every.GetRawResponse().Status == 200, "Documents_SearchPost answers 200.");
    Same(Sorted(HotelIds(every.Value)), ["1", "2", "3", "4", "5"], "Search *");
    var options = new SearchOptions { Size = 2, Skip = 1 };
    options.Select.Add("HotelId");
    options.Select.Add("Rating");
    options.OrderBy.Add("Rating desc");
    var paged = client.Search<SearchDocument>("*", options).Value.GetResults().ToList();
    Same(paged.Select(result => result.Document.GetString("HotelId")), ["3", "2"], "Ordered and paged");
    Check(paged[0].Document.GetDouble("Rating") == 4.0 && paged[1].Document.GetDouble("Rating") == 3.0, "The ratings are 4 and 3.");
    foreach (var result in paged)
        Same(Sorted(result.Document.Keys), ["HotelId", "Rating"], "The selected fields");
}

static void test_search_filter()
{
    var client = Seed(Five());
    foreach (var (filter, expected) in new (string, string[])[]
    {
        ("Rating gt 3 and ParkingIncluded eq true", ["1"]),
        ("Rating lt 2 or HotelId eq '2'", ["2", "5"]),
        ("search.in(HotelId, '1,3')", ["1", "3"]),
        ("Rating ge 2 and Rating le 4", ["2", "3", "4"]),
    })
    {
        var found = client.Search<SearchDocument>("*", new SearchOptions { Filter = filter });
        Same(Sorted(HotelIds(found.Value)), expected, filter);
    }
}

static void test_search_simple_term()
{
    var client = Seed(Five());
    Same(Sorted(HotelIds(client.Search<SearchDocument>("lake").Value)), ["1", "3"], "Search lake");
}

static void test_search_total_count()
{
    var client = Seed(Five());
    var found = client.Search<SearchDocument>("*", new SearchOptions
    {
        Filter = "ParkingIncluded eq true",
        Size = 1,
        IncludeTotalCount = true,
    }).Value;
    Check(found.TotalCount == 3, $"TotalCount is 3, not {found.TotalCount}.");
    Check(found.GetResults().Count() == 1, "One document is returned.");
}

static void test_search_follows_pages()
{
    var client = Seed(Enumerable.Range(1, 120)
        .Select(number => Hotel($"{number:000}", "Chain hotel", number, false, "2020-01-01T00:00:00Z")).ToArray());
    var options = new SearchOptions { IncludeTotalCount = true };
    options.OrderBy.Add("Rating desc");
    var found = client.Search<SearchDocument>("*", options).Value;
    Check(found.TotalCount == 120, $"TotalCount is 120, not {found.TotalCount}.");
    var pages = found.GetResults().AsPages().Select(page => page.Values.Count).ToList();
    Check(pages.Count > 1, "The results span more than one page.");
    Same(HotelIds(client.Search<SearchDocument>("*", options).Value),
        Enumerable.Range(1, 120).Reverse().Select(number => $"{number:000}").ToArray(), "Every page, in order");
}

static void test_query_key_reads_and_searches()
{
    Seed(Five());
    var client = Indexes(QueryKey()).GetSearchClient("hotels");
    var read = client.GetDocument<SearchDocument>("1");
    Check(read.GetRawResponse().Status == 200 && read.Value.GetString("HotelId") == "1", "The query key reads HotelId 1.");
    var found = client.Search<SearchDocument>("*");
    Check(found.GetRawResponse().Status == 200, "The query key searches.");
    Same(Sorted(HotelIds(found.Value)), ["1", "2", "3", "4", "5"], "Search * with the query key");
}

static void test_query_key_create_index_refused()
{
    var admin = Empty();
    var query = Indexes(QueryKey());
    Refused(() => query.CreateIndex(new SearchIndex("hotels-denied",
        new[] { new SearchField("HotelId", SearchFieldDataType.String) { IsKey = true } })), 403, "CreateIndex with the query key");
    Refused(() => admin.GetIndex("hotels-denied"), 404, "Reading hotels-denied");
}

static void test_query_key_upload_refused()
{
    var admin = Seed([]);
    var query = Indexes(QueryKey()).GetSearchClient("hotels");
    Refused(() => query.IndexDocuments(IndexDocumentsBatch.Upload(new[] { new SearchDocument { ["HotelId"] = "9" } })),
        403, "IndexDocuments with the query key");
    Refused(() => admin.GetDocument<SearchDocument>("9"), 404, "Reading HotelId 9");
}

static void test_error_document_not_found()
{
    var client = Seed([]);
    Refused(() => client.GetDocument<SearchDocument>("999"), 404, "GetDocument for 999");
}

static void test_error_index_not_found()
{
    var indexes = Empty();
    Refused(() => indexes.GetIndex("missing-index"), 404, "GetIndex for missing-index");
}

static void test_entra_token_all_operations()
{
    Empty();
    var indexes = SignedIn(Caller.Operator);
    var index = new SearchIndex("hotels-entra", new[] { new SearchField("HotelId", SearchFieldDataType.String) { IsKey = true } });
    Check(indexes.CreateIndex(index).GetRawResponse().Status == 201, "Indexes_Create answers 201.");
    var read = indexes.GetIndex("hotels-entra");
    Check(read.GetRawResponse().Status == 200 && read.Value.Name == "hotels-entra", "Indexes_Get reads hotels-entra.");
    Check(indexes.GetIndexNames().Contains("hotels-entra"), "Indexes_List includes hotels-entra.");
    var search = indexes.GetSearchClient("hotels-entra");
    var indexed = search.IndexDocuments(IndexDocumentsBatch.Upload(new[] { new SearchDocument { ["HotelId"] = "1" } }));
    Check(indexed.GetRawResponse().Status == 200 && indexed.Value.Results.Single() is { Key: "1", Succeeded: true },
        "Documents_Index uploads HotelId 1.");
    Check(search.GetDocument<SearchDocument>("1").Value.GetString("HotelId") == "1", "Documents_Get reads HotelId 1.");
    Check(search.GetDocumentCount().Value == 1, "Documents_Count is 1.");
    Same(HotelIds(search.Search<SearchDocument>("*").Value), ["1"], "Search * with a token");
    Check(indexes.DeleteIndex("hotels-entra").Status == 204, "Indexes_Delete answers 204.");
}

static void test_entra_reader_only_reads()
{
    var admin = Seed(Three());
    var indexes = SignedIn(Caller.Reader);
    var client = indexes.GetSearchClient("hotels");
    Check(client.GetDocument<SearchDocument>("1").Value.GetString("HotelId") == "1", "The reader reads HotelId 1.");
    Check(client.GetDocumentCount().Value == 3, "The reader counts 3 documents.");
    Same(Sorted(HotelIds(client.Search<SearchDocument>("*").Value)), ["1", "2", "3"], "Search * as the reader");
    Refused(() => client.IndexDocuments(IndexDocumentsBatch.Upload(new[] { new SearchDocument { ["HotelId"] = "9" } })),
        403, "IndexDocuments as the reader");
    Refused(() => indexes.DeleteIndex("hotels"), 403, "DeleteIndex as the reader");
    Check(admin.GetDocumentCount().Value == 3, "The index still holds 3 documents.");
}

static void test_entra_no_role_refused()
{
    Seed(Three());
    var client = SignedIn(Caller.Stranger).GetSearchClient("hotels");
    Refused(() => client.Search<SearchDocument>("*"), 403, "Search without a role");
    Refused(() => client.GetDocument<SearchDocument>("1"), 403, "GetDocument without a role");
}

// An application of the test tenant and its service principal.
sealed record Caller(string ApplicationId, string ClientId, string ObjectId)
{
    public const string Tenant = "11111111-1111-4111-8111-111111111111";

    // Manages indexes, and reads and changes documents.
    public static readonly Caller Operator = Numbered(1);

    // Only reads documents.
    public static readonly Caller Reader = Numbered(2);

    // Holds no role.
    public static readonly Caller Stranger = Numbered(3);

    private static Caller Numbered(int number) => new(
        $"aaaaaaaa-0000-4000-8000-00000000000{number}",
        $"bbbbbbbb-0000-4000-8000-00000000000{number}",
        $"cccccccc-0000-4000-8000-00000000000{number}");
}

sealed class ScenarioFailure(string message) : Exception(message);

// The search service this run created, which ServiceKeys reads once.
static class Service
{
    internal static Lazy<JsonNode>? Keys;
}

// The only way out of this process. The management requests, the sign-in, and every AI Search request
// share one handler, which trusts only the product's root, whose PEM file AI_SEARCH_ROOT names, and
// follows no redirect. It refuses a remote host when the request is sent and again before it opens a
// socket, so it opens a connection to this machine or none.
static class Local
{
    static int connections;
    static readonly Lazy<HttpClient> Client = new(() => new HttpClient(new LocalOnly(Handler()))
    {
        Timeout = TimeSpan.FromSeconds(30),
    });
    static readonly Lazy<HttpPipelineTransport> Pipeline = new(() => new HttpClientTransport(Client.Value));
    internal static HttpClient Http => Client.Value;
    internal static HttpPipelineTransport Transport => Pipeline.Value;

    static SocketsHttpHandler Handler()
    {
        var policy = new X509ChainPolicy
        {
            TrustMode = X509ChainTrustMode.CustomRootTrust,
            RevocationMode = X509RevocationMode.NoCheck,
        };
        policy.CustomTrustStore.Add(X509Certificate2.CreateFromPem(File.ReadAllText(Environment.GetEnvironmentVariable("AI_SEARCH_ROOT")
            ?? throw new ScenarioFailure("Set AI_SEARCH_ROOT."))));
        return new SocketsHttpHandler
        {
            UseProxy = false,
            AllowAutoRedirect = false,
            ConnectCallback = Connect,
            SslOptions = new SslClientAuthenticationOptions { CertificateChainPolicy = policy },
        };
    }

    // Reads an endpoint setting, and refuses one that names another machine.
    internal static Uri Endpoint(string setting, string? fallback, string scheme) =>
        Accept(setting, Environment.GetEnvironmentVariable(setting) ?? fallback
            ?? throw new ScenarioFailure($"Set {setting}."), scheme);

    static Uri Accept(string setting, string value, string scheme)
    {
        if (!Uri.TryCreate(value, UriKind.Absolute, out var endpoint) || endpoint.Scheme != scheme || !IsLocal(endpoint.IdnHost))
            throw new ScenarioFailure($"Use a loopback {scheme} URL in {setting}.");
        return endpoint;
    }

    // localhost and its subdomains, which name this machine, or a loopback address.
    static bool IsLocal(string host) =>
        host.Equals("localhost", StringComparison.OrdinalIgnoreCase) ||
        host.EndsWith(".localhost", StringComparison.OrdinalIgnoreCase) ||
        (IPAddress.TryParse(host.Trim('[', ']'), out var address) && IPAddress.IsLoopback(address));

    static async ValueTask<Stream> Connect(SocketsHttpConnectionContext context, CancellationToken cancellation)
    {
        var host = context.DnsEndPoint.Host;
        if (!IsLocal(host)) throw new RemoteRefused();
        Interlocked.Increment(ref connections);
        var address = IPAddress.TryParse(host.Trim('[', ']'), out var literal) ? literal : IPAddress.Loopback;
        var socket = new Socket(address.AddressFamily, SocketType.Stream, ProtocolType.Tcp) { NoDelay = true };
        try
        {
            await socket.ConnectAsync(address, context.DnsEndPoint.Port, cancellation);
            return new NetworkStream(socket, ownsSocket: true);
        }
        catch
        {
            socket.Dispose();
            throw;
        }
    }

    // Refuses a request to another machine before the handler does any I/O for it.
    sealed class LocalOnly(HttpMessageHandler inner) : DelegatingHandler(inner)
    {
        protected override HttpResponseMessage Send(HttpRequestMessage request, CancellationToken cancellation) =>
            IsLocal(request.RequestUri!.IdnHost) ? base.Send(request, cancellation) : throw new RemoteRefused();

        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellation) =>
            IsLocal(request.RequestUri!.IdnHost) ? base.SendAsync(request, cancellation) : throw new RemoteRefused();
    }

    // Checks, before the first request, that the settings and the shared transport refuse another
    // machine without opening a connection, and that the transport doesn't follow a redirect. The
    // remote names are reserved and reach no one.
    internal static void CheckRefusals()
    {
        foreach (var remote in new[] { "https://search.example/", "https://192.0.2.1/", "https://localhost.example/", "http://localhost/", "not a URL" })
        {
            var refused = false;
            try { Accept("AI_SEARCH_ENDPOINT", remote, "https"); }
            catch (ScenarioFailure) { refused = true; }
            if (!refused) throw new ScenarioFailure($"Setup: the driver accepts {remote} as an endpoint.");
        }
        var remotes = new List<string> { "https://search.example/", "http://192.0.2.1/", "https://localhost.example/" };
        using var outside = Outside();
        if (outside != null) remotes.Add($"http://{outside.LocalEndpoint}/");
        foreach (var remote in remotes)
        {
            if (!Refuses(remote)) throw new ScenarioFailure($"Setup: the transport sends a request to {remote}.");
        }
        if (connections != 0 || outside?.Pending() == true)
            throw new ScenarioFailure("Setup: a refused endpoint opened a connection.");
        using var target = Listen(IPAddress.Loopback);
        using var redirect = Listen(IPAddress.Loopback);
        var answered = Task.Run(() =>
        {
            using var client = redirect.AcceptTcpClient();
            using var stream = client.GetStream();
            var reader = new StreamReader(stream);
            while (!string.IsNullOrEmpty(reader.ReadLine())) { }
            var answer = $"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{target.LocalEndpoint}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream.Write(System.Text.Encoding.ASCII.GetBytes(answer));
        });
        // A transport that follows the redirect waits on the target, which never answers.
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        HttpResponseMessage response;
        try { response = Http.GetAsync($"http://{redirect.LocalEndpoint}/", limit.Token).GetAwaiter().GetResult(); }
        catch (OperationCanceledException) { throw new ScenarioFailure("Setup: the transport follows a redirect."); }
        using (response)
        {
            answered.GetAwaiter().GetResult();
            if (response.StatusCode != HttpStatusCode.TemporaryRedirect || target.Pending())
                throw new ScenarioFailure("Setup: the transport follows a redirect.");
        }
    }

    static bool Refuses(string remote)
    {
        try
        {
            Http.GetAsync(remote).GetAwaiter().GetResult().Dispose();
            return false;
        }
        catch (Exception error) when (Causes(error).Any(cause => cause is RemoteRefused))
        {
            return true;
        }
    }

    // A listener on an address of this machine that isn't a loopback one, which the transport must
    // refuse like a remote host, or none when the machine has no such address.
    static TcpListener? Outside()
    {
        var address = System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces()
            .Where(card => card.OperationalStatus == System.Net.NetworkInformation.OperationalStatus.Up)
            .SelectMany(card => card.GetIPProperties().UnicastAddresses)
            .Select(unicast => unicast.Address)
            .FirstOrDefault(address => address.AddressFamily == AddressFamily.InterNetwork && !IPAddress.IsLoopback(address));
        return address == null ? null : Listen(address);
    }

    static TcpListener Listen(IPAddress address)
    {
        var listener = new TcpListener(address, 0);
        listener.Start();
        return listener;
    }

    static IEnumerable<Exception> Causes(Exception? error)
    {
        for (; error != null; error = error.InnerException) yield return error;
    }
}

sealed class RemoteRefused() : Exception("The driver connects only to this machine.");
