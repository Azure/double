using System.Text.Json;

static partial class Tests
{
  // The recorder sits before the transport, including its loopback and TLS checks.
  internal sealed class CertificateTrace(Uri vault, Uri authority) : DelegatingHandler
  {
    internal const string SecretPath = "/secrets/certificate-secret";
    internal const string UnversionedSecretPath = SecretPath + "/";
    internal List<Attempt> Attempts { get; } = [];
    internal bool UnexpectedSuccessfulVaultVersion { get; private set; }

    internal static string Origin(Uri uri) =>
        uri.GetComponents(UriComponents.SchemeAndServer, UriFormat.UriEscaped);

    internal bool HasAuthenticatedAttempt(string origin) =>
        Attempts.Any(attempt => attempt.Destination == origin && attempt.Authenticated);

    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken token)
    {
      var uri = request.RequestUri!;
      var origin = Origin(uri);
      var discovery = uri.Scheme == "https" && uri.Host == "login.microsoftonline.com";
      var isVault = origin == Origin(vault);
      var isAuthority = origin == Origin(authority);
      var destination = isVault || isAuthority || discovery ? origin : "other";
      var path = (isVault, isAuthority, discovery, uri.AbsolutePath) switch
      {
        (true, _, _, SecretPath or UnversionedSecretPath) => uri.AbsolutePath,
        (_, true, _, $"/{CertificateTenant}/oauth2/v2.0/token") => "/{tenant}/oauth2/v2.0/token",
        (_, _, true, "/common/discovery/instance") => "/common/discovery/instance",
        _ => "/{other}",
      };
      var method = request.Method.Method is "GET" or "POST" or "PUT" ? request.Method.Method : "other";
      var attempt = new Attempt(destination, method, path, request.Headers.Contains("Authorization"));
      Attempts.Add(attempt);
      var response = await base.SendAsync(request, token);
      attempt.Status = (int)response.StatusCode;
      if (isVault && attempt.Authenticated && attempt.Status == 200)
      {
        var versions = uri.Query.TrimStart('?').Split('&')
            .Where(field => Uri.UnescapeDataString(field.Split('=', 2)[0]) == "api-version");
        UnexpectedSuccessfulVaultVersion |= !versions.SequenceEqual(["api-version=2026-04-01"]);
      }
      return response;
    }

    internal sealed record Attempt(string Destination, string Method, string Path, bool Authenticated)
    {
      internal int? Status { get; set; }

      internal string Evidence() => JsonSerializer.Serialize(new
      {
        destination = Destination, method = Method, path = Path, status = Status, authenticated = Authenticated,
      });
    }

    internal void WriteEvidence()
    {
      foreach (var attempt in Attempts)
        Console.WriteLine($"request-evidence: {attempt.Evidence()}");
    }
  }
}
