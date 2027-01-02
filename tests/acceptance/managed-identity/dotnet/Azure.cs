using System.Collections.Concurrent;
using System.Diagnostics;
using System.Net;
using System.Net.Http.Headers;
using System.Net.Http.Json;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

// One request of a released client, and its answer. The query's client_id has no value.
sealed record SentRequest(string Method, string Path, string Query, int Status, string? Code);

// Runs the cases on an Azure virtual machine that has a system-assigned and a user-assigned identity,
// or in an App Service app that has a system-assigned one. Only the setup differs from a run against
// Azure Double.
static class AzureRun
{
  const string Login = "https://login.microsoftonline.com";
  const string TenantSetting = "MANAGED_IDENTITY_AZURE_TENANT";

  // Every .NET case the suite requires, and whether it runs in the app or on the machine.
  // python/run_azure.py has the Python cases.
  static readonly (string Id, string Test, Func<Task> Run, bool InApp)[] AzureCases =
  [
    ("imds-system-assigned", nameof(Cases.test_imds_system_assigned), Cases.test_imds_system_assigned, false),
    ("imds-user-assigned-client-id", nameof(Cases.test_imds_user_assigned_client_id), Cases.test_imds_user_assigned_client_id, false),
    ("imds-unmatched-client-id", nameof(Cases.test_imds_unmatched_client_id), Cases.test_imds_unmatched_client_id, false),
    ("imds-without-assignment", nameof(Cases.test_imds_without_assignment), Cases.test_imds_without_assignment, false),
    ("imds-token-accepted-by-key-vault", nameof(Cases.test_imds_token_accepted_by_key_vault), Cases.test_imds_token_accepted_by_key_vault, false),
    ("app-service-system-assigned", nameof(Cases.test_app_service_system_assigned), Cases.test_app_service_system_assigned, true),
    ("app-service-wrong-header", nameof(Cases.test_app_service_wrong_header), Cases.test_app_service_wrong_header, true),
  ];

  // The cases the run's Azure resources can't set up, and why.
  static readonly Dictionary<string, string> Skipped = new()
  {
    ["imds-without-assignment"] = "The run's virtual machine has assigned identities.",
  };

  static IEnumerable<(string Id, string Test, Func<Task> Run, bool InApp)> HostCases =>
    AzureCases.Where(item => item.InApp == AppServiceEndpoint is not null);

  // What the clients of the current case sent. Azure has no request log to read.
  internal static readonly List<SentRequest> Requests = [];

  internal static bool Active => Environment.GetEnvironmentVariable(TenantSetting) is not null;

  // App Service sets this in an app that has an identity, and a virtual machine has no such setting.
  internal static string? AppServiceEndpoint => Active ? Environment.GetEnvironmentVariable("IDENTITY_ENDPOINT") : null;

  static string Setting(string name) =>
    Environment.GetEnvironmentVariable(name) ?? throw new InvalidOperationException($"Set {name}.");

  // The identities and the vault that the run created, in place of a synthetic tenant.
  internal static Host Host()
  {
    var vault = new Uri(Setting("MANAGED_IDENTITY_AZURE_VAULT")).Host.Split('.', 2);
    var system = AppServiceEndpoint is null ? "SYSTEM" : "APP";
    return new Host
    {
      Cloud = new Cloud(Login, vault[1], vault[0]),
      Instant = DateTimeOffset.UtcNow,
      Tenant = Setting(TenantSetting),
      SystemObject = Setting($"MANAGED_IDENTITY_AZURE_{system}_OBJECT"),
      SystemClient = Setting($"MANAGED_IDENTITY_AZURE_{system}_CLIENT"),
      UserObject = Setting("MANAGED_IDENTITY_AZURE_USER_OBJECT"),
      UserClient = Setting("MANAGED_IDENTITY_AZURE_USER_CLIENT"),
      HeaderValue = AppServiceEndpoint is null ? "" : Setting("IDENTITY_HEADER"),
      Secret = "synthetic-" + Guid.NewGuid(),
    };
  }

  // The newest request at this path, in the form of Azure Double's request log.
  internal static JsonObject LastEntry(string path)
  {
    var sent = Requests.LastOrDefault(request => request.Path == path);
    global::Host.Check(sent is not null, $"the client sent a request to {path}");
    return new JsonObject { ["method"] = sent!.Method, ["status"] = sent.Status, ["query"] = sent.Query };
  }

  // A new role and the vault's host name take a while to work everywhere, so this waits for several
  // answers in a row. These requests aren't the case's own, and the report leaves them out.
  internal static async Task WaitForRole(Host host)
  {
    const int enough = 5;
    var waited = Stopwatch.StartNew();
    var answers = 0;
    while (true)
    {
      string problem;
      try
      {
        using var ask = new HttpRequestMessage(HttpMethod.Get, "http://169.254.169.254/metadata/identity/oauth2/token"
          + $"?api-version=2018-02-01&resource={Uri.EscapeDataString(host.Cloud.VaultResource)}");
        ask.Headers.Add("Metadata", "true");
        using var issued = await global::Host.Http.SendAsync(ask);
        issued.EnsureSuccessStatusCode();
        var token = (await issued.Content.ReadFromJsonAsync<JsonObject>())!["access_token"]!.GetValue<string>();
        // The case reads and sets a secret, and one role allows both. The secret doesn't exist yet.
        using var read = new HttpRequestMessage(HttpMethod.Get, host.Cloud.Vault + "secrets/absent?api-version=7.5");
        read.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token);
        using var response = await global::Host.Http.SendAsync(read);
        answers = response.StatusCode == HttpStatusCode.NotFound ? answers + 1 : 0;
        if (answers == enough) return;
        problem = $"status {(int)response.StatusCode}";
      }
      catch (Exception error) when (error is HttpRequestException or TaskCanceledException)
      {
        answers = 0;
        problem = error.GetType().Name;
      }
      global::Host.Check(waited.Elapsed < TimeSpan.FromMinutes(10), $"the vault didn't accept the identity in 10 minutes: {problem}");
      Console.Error.WriteLine($"Waiting for the identity's role: {problem}");
      await Task.Delay(TimeSpan.FromSeconds(5));
    }
  }

  // Records the requests that this process sends from now on, or returns null in a run against Azure
  // Double. It reads .NET's own diagnostic events, so the released clients keep their transports.
  internal static ConcurrentQueue<SentRequest>? Record()
  {
    if (!Active) return null;
    var recorder = new Recorder();
    DiagnosticListener.AllListeners.Subscribe(recorder);
    return recorder.Sent;
  }

  sealed class Recorder : IObserver<DiagnosticListener>, IObserver<KeyValuePair<string, object?>>
  {
    const string ResponseEvent = "System.Net.Http.Response";
    internal readonly ConcurrentQueue<SentRequest> Sent = new();

    public void OnNext(DiagnosticListener listener)
    {
      if (listener.Name == "HttpHandlerDiagnosticListener") listener.Subscribe(this, name => name == ResponseEvent);
    }

    public void OnNext(KeyValuePair<string, object?> item)
    {
      if (item.Key != ResponseEvent
          || item.Value?.GetType().GetProperty("Response")?.GetValue(item.Value) is not HttpResponseMessage response) return;
      var request = response.RequestMessage!;
      Sent.Enqueue(new SentRequest(request.Method.Method, request.RequestUri!.AbsolutePath,
        Regex.Replace(request.RequestUri.Query, "(client_id=)[^&]*", "$1REDACTED"), (int)response.StatusCode, Code(response)));
    }

    public void OnCompleted() { }
    public void OnError(Exception error) { }

    // Key Vault puts the code in an error object, and the identity endpoint gives it as the error.
    // The body stays readable for the client.
    static string? Code(HttpResponseMessage response)
    {
      if (response.IsSuccessStatusCode) return null;
      response.Content.LoadIntoBufferAsync().GetAwaiter().GetResult();
      try
      {
        var error = (JsonNode.Parse(response.Content.ReadAsStringAsync().GetAwaiter().GetResult()) as JsonObject)?["error"];
        return (error is JsonObject detail ? detail["code"] : error)?.ToString();
      }
      catch (JsonException) { return null; }
    }
  }

  internal static async Task<int> Report(string results)
  {
    // Azure's time, from the metadata that validating a token also reads.
    using var metadata = await global::Host.Http.GetAsync($"{Login}/{Setting(TenantSetting)}/.well-known/openid-configuration");
    var started = metadata.Headers.Date ?? throw new InvalidOperationException("Azure's response has no Date header.");
    var cases = new List<object>();
    foreach (var (id, test, run, _) in HostCases)
    {
      var (outcome, detail, responses) = Skipped.TryGetValue(id, out var reason)
        ? ("skipped", reason, Array.Empty<string>())
        : await Outcome(run);
      cases.Add(new
      {
        id, outcome, detail,
        tests = new[] { $"tests/acceptance/managed-identity/dotnet/Program.cs::{test}" },
        responses,
      });
    }
    await File.WriteAllTextAsync(results, JsonSerializer.Serialize(new
    {
      started,
      versions = new[] { "Azure.Identity", "Microsoft.Identity.Client", "Azure.Security.KeyVault.Secrets" }
        .ToDictionary(name => name, Version),
      cases,
    }));
    return 0;
  }

  static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!.InformationalVersion.Split('+')[0];

  // The detail is for people to share. No assertion's text holds an ID or a token, and any other
  // exception is named by its type only.
  static async Task<(string Outcome, string Detail, string[] Responses)> Outcome(Func<Task> run)
  {
    Requests.Clear();
    string? problem = null;
    try { await run(); }
    catch (Exception error) { problem = error is AssertionFailure ? error.Message : error.GetType().Name; }
    return (problem is null ? "passed" : "failed", problem ?? "The released .NET client matched the expected result.",
      Requests.Select(sent => $"{sent.Method} {sent.Status} {sent.Code}".TrimEnd()).ToArray());
  }

  // Checks that the machine and the app each run their own cases with their own identity.
  static void TestHosts()
  {
    foreach (var name in new[] { "SYSTEM_OBJECT", "SYSTEM_CLIENT", "USER_OBJECT", "USER_CLIENT", "APP_OBJECT", "APP_CLIENT" })
      Environment.SetEnvironmentVariable($"MANAGED_IDENTITY_AZURE_{name}", name);
    Environment.SetEnvironmentVariable("MANAGED_IDENTITY_AZURE_VAULT", "https://vault.example/");
    foreach (var (endpoint, header, system, prefix, count) in new[] { (null, "", "SYSTEM", "imds-", 5), ("http://app/token", "header", "APP", "app-service-", 2) })
    {
      Environment.SetEnvironmentVariable("IDENTITY_ENDPOINT", endpoint);
      Environment.SetEnvironmentVariable("IDENTITY_HEADER", endpoint is null ? null : header);
      var host = Host();
      global::Host.Check((host.SystemObject, host.SystemClient, host.HeaderValue) == ($"{system}_OBJECT", $"{system}_CLIENT", header),
        $"the {system} identity and its header");
      var cases = HostCases.Select(item => item.Id).ToArray();
      global::Host.Check(cases.Length == count && cases.All(id => id.StartsWith(prefix)), $"the {system} cases, not {string.Join(", ", cases)}");
      global::Host.Check(endpoint is null || global::Host.AppServiceEndpoint == endpoint, "the app's own endpoint");
    }
  }

  // Checks what a report holds, with a local server and no Azure.
  internal static async Task<int> TestReport()
  {
    Environment.SetEnvironmentVariable(TenantSetting, "tenant");
    using var server = new HttpListener();
    server.Prefixes.Add("http://127.0.0.1:18099/");
    server.Start();
    var answers = new Queue<(int Status, string Body)>([
      (200, "{}"), (400, """{"error":"invalid_request"}"""), (401, """{"error":{"code":"Unauthorized","message":"private"}}"""), (502, "<html>"),
    ]);
    var serving = Task.Run(async () =>
    {
      while (answers.TryDequeue(out var answer))
      {
        var context = await server.GetContextAsync();
        context.Response.StatusCode = answer.Status;
        await using var body = new StreamWriter(context.Response.OutputStream);
        await body.WriteAsync(answer.Body);
      }
    });
    var sent = Record()!;
    using var client = new HttpClient();
    var bodies = new List<string>();
    for (var request = 0; request < 4; request++)
    {
      using var response = await client.GetAsync("http://127.0.0.1:18099/token?client_id=private&resource=a");
      bodies.Add(await response.Content.ReadAsStringAsync());
    }
    await serving;
    var (outcome, _, responses) = await Outcome(() =>
    {
      Requests.AddRange(sent);
      return Task.CompletedTask;
    });
    global::Host.Check(outcome == "passed", "a case that ends passes");
    global::Host.Check(responses.SequenceEqual(["GET 200", "GET 400 invalid_request", "GET 401 Unauthorized", "GET 502"]),
      $"the report holds each status and code, not {string.Join(", ", responses)}");
    global::Host.Check(bodies[1].Contains("invalid_request"), "the client still reads an error's body");
    global::Host.Check(LastEntry("/token")["query"]!.GetValue<string>() == "?client_id=REDACTED&resource=a", "a query has no client ID");
    var (failed, detail, none) = await Outcome(() => throw new InvalidOperationException("private"));
    global::Host.Check((failed, detail, none.Length) == ("failed", nameof(InvalidOperationException), 0),
      "a failure holds no message, and no request of the case before");
    TestHosts();
    Console.WriteLine("PASS test_azure_report");
    return 0;
  }
}
