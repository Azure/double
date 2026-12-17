using System.Net;
using System.Text.Json.Nodes;

static partial class Tests
{
  internal static async Task TestCertificateTrace()
  {
    var vault = new Uri("https://vault.azure-double.localhost:18443");
    var authority = new Uri("https://localhost:18443");
    var origin = CertificateTrace.Origin(vault);
    var trace = new CertificateTrace(vault, authority) { InnerHandler = new TraceFixture() };
    using var http = new HttpClient(trace);

    using var request = new HttpRequestMessage(HttpMethod.Get,
        $"{origin}/secrets/certificate-secret?api-version=2026-04-01&sentinel=synthetic-query");
    request.Headers.TryAddWithoutValidation("Authorization", "Bearer synthetic-header");
    try { await http.SendAsync(request); }
    catch (HttpRequestException) { }
    Check(trace.HasAuthenticatedAttempt(origin), "No-response attempts must count.");
    Check(!trace.HasAuthenticatedAttempt(CertificateTrace.Origin(authority)),
        "An authenticated attempt at one origin must not count at another.");
    var row = JsonNode.Parse(trace.Attempts.Single().Evidence())!;
    Check(row["destination"]!.GetValue<string>() == origin && row["method"]!.GetValue<string>() == "GET"
        && row["path"]!.GetValue<string>() == "/secrets/certificate-secret" && row["status"] is null
        && row["authenticated"]!.GetValue<bool>() && row.AsObject().Count == 5,
        "Only safe fields are emitted for an authenticated attempt without a response.");

    foreach (var (method, query, expected) in new[]
    {
      (HttpMethod.Put, "api-version=2026-04-01", true),
      (HttpMethod.Get, "api-version=7.4", false),
      (HttpMethod.Get, "api-version=2026-04-01&api-version=7.4", false),
    })
    {
      var versionTrace = new CertificateTrace(vault, authority) { InnerHandler = new TraceFixture() };
      using var versionHttp = new HttpClient(versionTrace);
      using var operation = new HttpRequestMessage(method, $"{origin}/secrets/certificate-secret?{query}");
      operation.Headers.TryAddWithoutValidation("Authorization", "Bearer synthetic-header");
      using var response = await versionHttp.SendAsync(operation);
      Check(versionTrace.Attempts.Single().Status == 200 && versionTrace.UnexpectedSuccessfulVaultVersion == !expected,
          "Successful responses retain their observed status and only credit the exact API version.");
    }
    Console.WriteLine("Certificate trace checks passed.");
  }

  sealed class TraceFixture : HttpMessageHandler
  {
    protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken token) =>
        request.RequestUri!.Query.Contains("sentinel=", StringComparison.Ordinal)
            ? Task.FromException<HttpResponseMessage>(new HttpRequestException("Synthetic no response."))
            : Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK));
  }
}
