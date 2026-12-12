using System.Reflection;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.AspNetCore.WebUtilities;
using Microsoft.Identity.Client;
using Microsoft.IdentityModel.Tokens;

/// <summary>The last client assertion a released client sent to the token endpoint.</summary>
sealed class AssertionSink
{
  public string? Assertion { get; set; }
}

/// <summary>Reads the client assertion from each form a client posts, and passes the request on.</summary>
sealed class AssertionRecorder(AssertionSink sink) : DelegatingHandler
{
  protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
  {
    if (request.Content != null)
    {
      string assertion = QueryHelpers.ParseQuery(await request.Content.ReadAsStringAsync(cancellationToken))["client_assertion"].ToString();
      if (assertion.Length > 0) sink.Assertion = assertion;
    }
    return await base.SendAsync(request, cancellationToken);
  }
}

/// <summary>Gives MSAL.NET an HTTP client that records its client assertions.</summary>
sealed class RecordingMsalHttp(AssertionSink sink) : IMsalHttpClientFactory
{
  private readonly HttpClient client = new(new AssertionRecorder(sink) { InnerHandler = new HttpClientHandler() });
  public HttpClient GetHttpClient() => client;
}

static partial class Acceptance
{
  /// <summary>
  /// Checks the form of the assertion the client sent, so a passing test shows which form the
  /// authority accepted. MSAL.NET signs PS256 with <c>x5t#S256</c> for Microsoft Entra authorities
  /// and RS256 with the SHA-1 <c>x5t</c> for generic OpenID Connect authorities. MSAL.NET 4.90.0
  /// writes <c>nbf</c> and <c>exp</c> as strings and 4.93.0 as numbers; other versions aren't checked.
  /// </summary>
  internal static void CheckAssertion(string? assertion, X509Certificate2 certificate, bool entra, bool x5c)
  {
    Check(assertion != null);
    var parts = assertion!.Split('.');
    var header = JsonNode.Parse(Base64UrlEncoder.Decode(parts[0]))!.AsObject();
    var claims = JsonNode.Parse(Base64UrlEncoder.Decode(parts[1]))!.AsObject();
    Check(header["alg"]!.GetValue<string>() == (entra ? "PS256" : "RS256"));
    string thumbprint = entra ? "x5t#S256" : "x5t";
    byte[] hash = entra ? SHA256.HashData(certificate.RawData) : SHA1.HashData(certificate.RawData);
    Check(header[thumbprint]!.GetValue<string>() == Base64UrlEncoder.Encode(hash));
    Check(header.ContainsKey("x5c") == x5c);
    string msal = typeof(ConfidentialClientApplication).Assembly
        .GetCustomAttribute<AssemblyInformationalVersionAttribute>()!.InformationalVersion.Split('+')[0];
    JsonValueKind? form = msal switch
    {
      "4.90.0" => JsonValueKind.String,
      "4.93.0" => JsonValueKind.Number,
      _ => null
    };
    if (form != null) Check(claims["nbf"]!.GetValueKind() == form && claims["exp"]!.GetValueKind() == form);
  }
}
