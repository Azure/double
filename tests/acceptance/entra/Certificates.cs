using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json.Nodes;
using Microsoft.Identity.Client;
using Microsoft.IdentityModel.JsonWebTokens;
using Microsoft.IdentityModel.Tokens;

static partial class Acceptance
{
  internal static async Task<JsonObject> Token(params (string, string)[] fields)
  {
    using var response = await Http.PostAsync($"{Authority}/oauth2/v2.0/token",
        new FormUrlEncodedContent(fields.Select(f => new KeyValuePair<string, string>(f.Item1, f.Item2))));
    return (JsonObject)JsonNode.Parse(await response.Content.ReadAsStringAsync())!;
  }

  internal static async Task<(RSA, X509Certificate2)> Certificate()
  {
    var rsa = RSA.Create(2048);
    var request = new CertificateRequest("CN=synthetic-client", rsa, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    var certificate = request.CreateSelfSigned(DateTimeOffset.UtcNow.AddDays(-1), DateTimeOffset.UtcNow.AddDays(1));
    Document["applications"]![0]!["keyCredentials"] = new JsonArray(new JsonObject
    {
      ["keyId"] = Guid.NewGuid().ToString(),
      ["type"] = "AsymmetricX509Cert",
      ["usage"] = "Verify",
      ["key"] = Convert.ToBase64String(certificate.RawData)
    });
    await Import();
    return (rsa, certificate);
  }

  internal static string Assertion(RSA rsa, X509Certificate2 certificate, string? client = null, string? audience = null, int offset = 0)
  {
    long now = DateTimeOffset.UtcNow.ToUnixTimeSeconds() + offset;
    var descriptor = new SecurityTokenDescriptor
    {
      Issuer = client ?? Client,
      Audience = audience ?? $"{Authority}/oauth2/v2.0/token",
      Claims = new Dictionary<string, object> { ["sub"] = client ?? Client, ["jti"] = Guid.NewGuid().ToString() },
      NotBefore = DateTimeOffset.FromUnixTimeSeconds(now - 5).UtcDateTime,
      IssuedAt = DateTimeOffset.FromUnixTimeSeconds(now).UtcDateTime,
      Expires = DateTimeOffset.FromUnixTimeSeconds(now + 300).UtcDateTime,
      SigningCredentials = new SigningCredentials(new RsaSecurityKey(rsa), SecurityAlgorithms.RsaSsaPssSha256),
      AdditionalHeaderClaims = new Dictionary<string, object>
      {
        ["x5t#S256"] = Base64UrlEncoder.Encode(SHA256.HashData(certificate.RawData))
      }
    };
    return new JsonWebTokenHandler().CreateToken(descriptor);
  }

  internal static Task<JsonObject> AssertionToken(string assertion) => Token(
      ("grant_type", "client_credentials"), ("client_id", Client), ("scope", DefaultScope),
      ("client_assertion_type", "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"),
      ("client_assertion", assertion));

  public static async Task test_documented_certificate_assertion()
  {
    var (rsa, certificate) = await Certificate();
    using (rsa) using (certificate)
    {
      var response = await AssertionToken(Assertion(rsa, certificate));
      Check(response["token_type"]!.GetValue<string>() == "Bearer" && response["refresh_token"] == null);
      var token = await Validate(response["access_token"]!.GetValue<string>(), Resource);
      Check(token.GetClaim("roles").Value.Contains("Data.Read"));
    }
  }

  /// <summary>
  /// MSAL.NET's own certificate credential, with a Microsoft Entra authority and with a generic
  /// OpenID Connect authority, with and without the certificate chain (<c>x5c</c>).
  /// </summary>
  public static async Task test_msal_certificate_client_credentials()
  {
    var (rsa, certificate) = await Certificate();
    using (rsa) using (certificate)
    {
      foreach (bool entra in new[] { true, false })
        foreach (bool x5c in new[] { false, true })
        {
          Phase = $"{(entra ? "Microsoft Entra" : "OpenID Connect")} authority, x5c {(x5c ? "sent" : "not sent")}";
          var sink = new AssertionSink();
          var builder = ConfidentialClientApplicationBuilder.Create(Client)
              .WithCertificate(certificate, x5c).WithHttpClientFactory(new RecordingMsalHttp(sink));
          builder = entra ? builder.WithAuthority(Authority) : builder.WithOidcAuthority($"{Authority}/v2.0");
          var result = await builder.Build().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
          var token = await Validate(result.AccessToken, Resource);
          Check(token.GetClaim("roles").Value.Contains("Data.Read"));
          CheckAssertion(sink.Assertion, certificate, entra, x5c);
        }
    }
  }

  /// <summary>
  /// The certificate-credentials page names the token endpoint as an assertion's <c>aud</c>, and
  /// MSAL.NET signs the endpoint it called. A client configured with <c>localhost</c> for the
  /// authority's listener names <c>localhost</c> and gets a token. An assertion naming another port,
  /// or a request naming another port in its <c>Host</c>, still fails client authentication.
  /// </summary>
  public static async Task test_msal_assertion_audience_names_the_host_called()
  {
    var (rsa, certificate) = await Certificate();
    using (rsa) using (certificate)
    {
      var origin = new UriBuilder(Origin) { Host = "localhost" }.Uri;
      string called = origin.GetLeftPart(UriPartial.Authority);
      string endpoint = $"{called}/{Tenant}/oauth2/v2.0/token";
      var sink = new AssertionSink();
      Phase = "MSAL.NET through localhost";
      var result = await ConfidentialClientApplicationBuilder.Create(Client)
          .WithCertificate(certificate).WithAuthority($"{called}/{Tenant}").WithInstanceDiscovery(false)
          .WithHttpClientFactory(new RecordingMsalHttp(sink)).Build()
          .AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
      CheckAssertion(sink.Assertion, certificate, true, false);
      var claims = JsonNode.Parse(Base64UrlEncoder.Decode(sink.Assertion!.Split('.')[1]))!;
      Check(claims["aud"]!.GetValue<string>() == endpoint);
      var token = await Validate(result.AccessToken, Resource);
      Check(token.GetClaim("roles").Value.Contains("Data.Read"));

      string elsewhere = new UriBuilder(origin) { Port = origin.Port + 1 }.Uri.GetLeftPart(UriPartial.Authority);
      foreach (var (phase, host, audience) in new[] {
                ("assertion names another port", (string?)null, $"{elsewhere}/{Tenant}/oauth2/v2.0/token"),
                ("Host and assertion name another port", new Uri(elsewhere).Authority, $"{elsewhere}/{Tenant}/oauth2/v2.0/token") })
      {
        Phase = phase;
        using var request = new HttpRequestMessage(HttpMethod.Post, endpoint)
        {
          Content = new FormUrlEncodedContent(new Dictionary<string, string>
          {
            ["grant_type"] = "client_credentials",
            ["client_id"] = Client,
            ["scope"] = DefaultScope,
            ["client_assertion_type"] = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
            ["client_assertion"] = Assertion(rsa, certificate, audience: audience)
          })
        };
        if (host != null) request.Headers.Host = host;
        using var response = await Http.SendAsync(request);
        var body = (JsonObject)JsonNode.Parse(await response.Content.ReadAsStringAsync())!;
        Check(response.StatusCode == System.Net.HttpStatusCode.Unauthorized);
        Check(body["error"]!.GetValue<string>() == "invalid_client");
        Check(body["access_token"] == null && body["refresh_token"] == null && body["id_token"] == null);
      }
    }
  }

  public static async Task test_certificate_credential_rejection()
  {
    var (rsa, certificate) = await Certificate();
    using (rsa) using (certificate) using (var other = RSA.Create(2048))
    {
      string valid = Assertion(rsa, certificate);
      var parts = valid.Split('.');
      byte[] signature = Base64UrlEncoder.DecodeBytes(parts[2]);
      signature[0] ^= 1;
      string corrupted = $"{parts[0]}.{parts[1]}.{Base64UrlEncoder.Encode(signature)}";
      foreach (var assertion in new[] {
                Assertion(other, certificate), corrupted, Assertion(rsa, certificate, Guid.NewGuid().ToString()),
                Assertion(rsa, certificate, audience: $"{Origin}/wrong"), Assertion(rsa, certificate, offset: -600),
                Assertion(rsa, certificate, offset: 600) })
      {
        var response = await AssertionToken(assertion);
        Check(response["access_token"] == null && response["refresh_token"] == null && response["id_token"] == null);
        foreach (var field in new[] { "error", "error_description", "error_codes", "timestamp", "trace_id", "correlation_id" })
          Check(response[field] != null);
      }
      await Validate((await AssertionToken(valid))["access_token"]!.GetValue<string>(), Resource);
    }
  }
}
