using System.Diagnostics;
using System.Net.Http.Headers;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using Microsoft.Graph;
using Microsoft.Graph.Models.ODataErrors;
using Microsoft.Kiota.Http.HttpClientLibrary;
using static Fixture;

/// What one case uses in Microsoft Graph: a user, groups in the order in which the case expects them, two
/// applications, and tokens. The reader can read the directory. The other application has no permission.
sealed record AzureInput(string User, AzureGroup[] Groups, AzureApplication Reader, AzureApplication Other,
    string ReaderToken, string OtherToken);

sealed record AzureGroup(string Id, string Name, string Alias);

/// `Id` is the ID of the application's service principal.
sealed record AzureApplication(string Id, string Client, string Name, string Secret);

/// The objects that `cargo xtask acceptance-suite graph --azure` created. xtask's `directory.rs` says which group
/// has which member.
sealed record AzureDirectory(string Tenant, string[] Users, AzureGroup[] Groups, AzureApplication Reader,
    AzureApplication Other);

/// Runs the cases against Microsoft Graph. The client calls and the expected answers are those of a run against Azure
/// Double. The objects are there before the program starts, and the tokens come from Microsoft Entra ID. The run has
/// no signed-in user, so a case that uses a user's token on Azure Double uses the reader's token here.
static partial class AzureRun
{
  public const string Origin = "https://graph.microsoft.com/";

  sealed record AzureCase(string Id, int User, int[] Groups, string? Skipped);

  const string WholeDirectory = "The case lists the whole directory, which has objects that aren't the run's.";
  const string SignedIn = "The case needs a signed-in user, and the run signs in only as applications.";
  const string OwnTokens = "The case signs its own tokens, and Azure accepts only the tokens it issues.";
  const string Fails = "The case makes Microsoft Graph throttle on demand, and Azure can't be told to fail.";

  // Every case the suite requires.
  static readonly AzureCase[] Cases =
  [
    Runs("lookup-groups", 1, 3, 5, 6),
    Runs("lookup-absent-group"),
    Runs("read-direct-and-transitive-memberships"),
    Runs("check-transitive-group-subset", 1, [3, 4, 0, 1, 2, .. Enumerable.Range(7, 15)]),
    Runs("check-no-matching-memberships", 1, 3, 0, 1),
    Runs("get-transitive-group-ids", 1, 3, 4, 5),
    Runs("read-missing-user-error"),
    Runs("read-missing-membership-target"),
    Runs("reject-app-only-own-profile"),
    Runs("app-only-own-profile-exact-error"),
    Runs("lookup-service-principal-by-name"),
    Runs("read-service-principal-by-id"),
    Runs("read-service-principal-by-app-id"),
    Runs("reject-roleless-other-service-principal"),
    Runs("read-missing-service-principal-app-id"),
    Skips("read-directory-resources", WholeDirectory),
    Skips("follow-collection-continuations", WholeDirectory),
    Skips("lookup-member-and-guest-users",
        "The case needs a user with an on-premises name, which only directory synchronization sets."),
    Skips("reject-single-user-properties-on-user-list",
        "The case reads aboutMe, and in a tenant without a SharePoint Online license Azure answers 400 for a list of "
            + "users and also for a single user."),
    Skips("read-own-group-memberships", SignedIn),
    Skips("read-default-user-properties", SignedIn),
    Skips("read-own-profile-over-trusted-https", OwnTokens),
    Skips("reject-invalid-authentication",
        "The case needs correctly signed tokens that are expired, not yet valid, or from a wrong issuer, and only Azure "
            + "can sign its tokens."),
    Skips("injected-throttling-envelope", Fails),
    Skips("retry-throttling-and-recover", Fails),
    Skips("exhaust-throttling-retries", Fails),
    Skips("reflect-shared-tenant-edits",
        "The case changes the directory between its calls, and the run's applications can only read it."),
    Skips("follow-service-principal-continuations",
        "The case needs 101 service principals with the same service principal name, and the run creates only two."),
  ];

  static AzureCase Runs(string id) => Runs(id, 0, 0, 1, 2);

  static AzureCase Runs(string id, int user, params int[] groups) => new(id, user, groups, null);

  static AzureCase Skips(string id, string reason) => new(id, 0, [], reason);

  public static async Task<int> Run(string results)
  {
    var directory = JsonSerializer.Deserialize<AzureDirectory>(
        Environment.GetEnvironmentVariable("GRAPH_AZURE_DIRECTORY")
            ?? throw new InvalidOperationException("Set GRAPH_AZURE_DIRECTORY."), JsonSerializerOptions.Web)!;
    using var http = new HttpClient { Timeout = TimeSpan.FromSeconds(30) };
    var (started, readerToken, otherToken) = await WaitForDirectory(http, directory);
    var cases = new List<object>();
    foreach (var item in Cases)
    {
      var methods = typeof(Scenarios).GetMethods(BindingFlags.Public | BindingFlags.Static)
          .Where(method => method.Name.StartsWith("test_") && Values.ScenarioOf(method.Name) == item.Id).ToArray();
      Check(methods.Length > 0, $"The case {item.Id} has no test.");
      var responses = new List<string>();
      var (outcome, detail) = ("skipped", item.Skipped!);
      if (item.Skipped is null)
      {
        var input = new AzureInput(directory.Users[item.User], [.. item.Groups.Select(i => directory.Groups[i])],
            directory.Reader, directory.Other, readerToken, otherToken);
        (outcome, detail) = await Outcome(input, item.Id, methods, responses);
      }
      cases.Add(new
      {
        id = item.Id,
        outcome,
        detail,
        tests = methods.Select(method => "tests/acceptance/graph/Program.cs::" + method.Name),
        responses
      });
    }
    var versions = new[] { typeof(GraphServiceClient), typeof(HttpClientRequestAdapter) }
        .Select(type => type.Assembly).ToDictionary(assembly => assembly.GetName().Name!, assembly =>
            assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()!.InformationalVersion.Split('+')[0]);
    await File.WriteAllTextAsync(results, JsonSerializer.Serialize(new { started, versions, cases }));
    return 0;
  }

  static async Task<(string Outcome, string Detail)> Outcome(AzureInput input, string id, MethodInfo[] methods,
      List<string> responses)
  {
    Values.Scenario = id;
    foreach (var method in methods)
    {
      Values.Test = method.Name;
      await using var fixture = new Fixture(input);
      try
      {
        await fixture.Start();
        await ((Task)method.Invoke(null, [fixture])!).WaitAsync(TimeSpan.FromSeconds(90));
      }
      catch (ODataError error)
      {
        return ("failed", $"Unexpected SDK status {error.ResponseStatusCode}, code {error.Error?.Code}.");
      }
      catch (InvalidOperationException error)
      {
        // The detail is for people to share, so it holds no ID of the tenant or of anything in it.
        return ("failed", Id().Replace(error.Message, "<id>"));
      }
      catch (Exception error)
      {
        return ("failed", error.GetType().Name);
      }
      finally
      {
        responses.AddRange(fixture.Attempts.Select(attempt =>
            $"{attempt.Method} {attempt.Status} {ErrorCode(attempt.Body)}".TrimEnd()));
      }
    }
    return ("passed", "The released client matched the expected result.");
  }

  [GeneratedRegex("[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}")]
  private static partial Regex Id();

  static string? ErrorCode(string body)
  {
    try { return (string?)JsonNode.Parse(body)?["error"]?["code"]; }
    catch (Exception error) when (error is JsonException or InvalidOperationException) { return null; }
  }

  // New objects, memberships, and permissions take a while to show everywhere, so this waits until several rounds in
  // a row find all of them. A token holds the permissions of its time, so each round asks for new ones. Returns
  // Microsoft Graph's time of the last answer, and the tokens of the last round.
  static async Task<(DateTimeOffset Started, string Reader, string Other)> WaitForDirectory(HttpClient http,
      AzureDirectory directory)
  {
    const int enough = 5;
    var waited = Stopwatch.StartNew();
    var rounds = 0;
    while (true)
    {
      string problem;
      try
      {
        var reader = await Token(http, directory.Tenant, directory.Reader);
        var other = await Token(http, directory.Tenant, directory.Other);
        var started = await FindEverything(http, directory, reader);
        if (++rounds == enough) return (started, reader, other);
        problem = $"{rounds} of {enough} rounds found everything";
      }
      catch (Exception error) when (error is NotReady or HttpRequestException or TaskCanceledException)
      {
        rounds = 0;
        problem = error is NotReady ? error.Message : error.GetType().Name;
      }
      Check(waited.Elapsed < TimeSpan.FromMinutes(10), $"The new directory objects weren't ready in 10 minutes: {problem}.");
      Console.Error.WriteLine($"Waiting for the new directory objects: {problem}.");
      await Task.Delay(TimeSpan.FromSeconds(5));
    }
  }

  sealed class NotReady(string message) : Exception(message);

  static async Task<string> Token(HttpClient http, string tenant, AzureApplication application)
  {
    using var response = await http.PostAsync($"https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token",
        new FormUrlEncodedContent(new Dictionary<string, string>
        {
          ["grant_type"] = "client_credentials",
          ["client_id"] = application.Client,
          ["client_secret"] = application.Secret,
          ["scope"] = Origin + ".default"
        }));
    if (!response.IsSuccessStatusCode) throw new NotReady($"a token request got status {(int)response.StatusCode}");
    return (string)JsonNode.Parse(await response.Content.ReadAsStringAsync())!["access_token"]!;
  }

  static async Task<DateTimeOffset> FindEverything(HttpClient http, AzureDirectory directory, string token)
  {
    var date = DateTimeOffset.MinValue;
    async Task Finds(string what, string path, params string[] expected)
    {
      using var request = new HttpRequestMessage(HttpMethod.Get, $"{Origin}v1.0/{path}");
      request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token);
      using var response = await http.SendAsync(request);
      if (!response.IsSuccessStatusCode) throw new NotReady($"a request for {what} got status {(int)response.StatusCode}");
      var found = JsonNode.Parse(await response.Content.ReadAsStringAsync())!["value"]!.AsArray()
          .Select(item => (string)item!["id"]!).ToHashSet();
      if (!found.SetEquals(expected)) throw new NotReady($"Microsoft Graph found {found.Count} of {expected.Length} {what}");
      date = response.Headers.Date ?? throw new InvalidOperationException("Microsoft Graph's response has no Date header.");
    }
    var (users, groups) = (directory.Users, directory.Groups);
    string[] Ids(params int[] indexes) => [.. indexes.Select(i => groups[i].Id)];
    string Named(AzureGroup group) => $"groups?$filter=displayName eq '{group.Name.Replace("'", "''")}'";
    await Finds("users", $"users?$filter=id in ('{string.Join("','", users)}')", users);
    foreach (var group in groups.DistinctBy(group => group.Name))
      await Finds("groups with a name", Named(group), [.. groups.Where(other => other.Name == group.Name).Select(other => other.Id)]);
    await Finds("groups with an alias", $"groups?$filter=mailNickname eq '{groups[6].Alias}'", groups[6].Id);
    await Finds("groups of the first user", $"users/{users[0]}/transitiveMemberOf", Ids(0, 1, 2));
    await Finds("groups of the second user", $"users/{users[1]}/transitiveMemberOf", Ids(3, 4, 5));
    await Finds("groups of the first group", $"groups/{groups[0].Id}/transitiveMemberOf", Ids(1, 2));
    await Finds("groups of the fourth group", $"groups/{groups[3].Id}/transitiveMemberOf", Ids(4));
    foreach (var application in new[] { directory.Reader, directory.Other })
      await Finds("service principals", $"servicePrincipals?$filter=servicePrincipalNames/any(c:c eq '{application.Client}')",
          application.Id);
    return date;
  }
}
