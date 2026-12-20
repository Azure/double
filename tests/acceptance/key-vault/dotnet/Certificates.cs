using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json.Nodes;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Secrets;
using Microsoft.Identity.Client;

// Certificate client credentials at Azure Double's own authority, through the released
// ClientCertificateCredential, rather than the harness issuer the other cases use.
static partial class Tests
{
  const string CertificateTenant = "88888888-8888-4888-8888-888888888888";
  const string CertificateClient = "99999999-9999-4999-8999-999999999999";
  const string CertificatePrincipal = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

  static async Task test_dotnet_certificate_client_credentials(Product server, HttpClient http, Authority issuer)
  {
    using var certificate = ThrowawayCertificate();
    await RegisterCertificateClient(server, http, certificate);
    var authority = new Uri(server.AuthorityOrigin);
    var vault = new Uri(server.Vault);
    var trace = new CertificateTrace(vault, authority);
    using var transport = Trust(trace, server.Root, issuer.Root);
    var client = CertificateClientFor(server, transport, certificate);
    try
    {
      var written = await client.SetSecretAsync("certificate-secret", "synthetic-certificate");
      Check(written.GetRawResponse().Status == 200, "The certificate client sets a secret.");
      var read = await client.GetSecretAsync("certificate-secret");
      Check(read.GetRawResponse().Status == 200, "The certificate client's GET returns HTTP 200.");
      Check(read.Value.Value == "synthetic-certificate", "The certificate client reads the secret back.");
      CheckInstanceDiscoveryRefused(trace);
      var signIn = trace.Attempts.Where(attempt => attempt.Destination == CertificateTrace.Origin(authority)).ToList();
      Check(signIn.Count > 0 && signIn.All(attempt =>
          attempt is { Method: "POST", Path: "/{tenant}/oauth2/v2.0/token", Status: 200 }),
          "Every local sign-in attempt is a successful token request.");
      Check(trace.Attempts.All(attempt => attempt.Status is null
          || attempt.Destination == CertificateTrace.Origin(authority)
          || attempt.Destination == CertificateTrace.Origin(vault)),
          "Only the local authority and vault respond to the released clients.");
      var operations = trace.Attempts.Where(attempt =>
          attempt.Destination == CertificateTrace.Origin(vault)
          && attempt is { Authenticated: true, Status: 200 }).ToList();
      Check(operations.Any(attempt => attempt.Method == "PUT") && operations.Any(attempt => attempt.Method == "GET")
          && operations.All(attempt => attempt.Path is CertificateTrace.SecretPath or CertificateTrace.UnversionedSecretPath)
          && !trace.UnexpectedSuccessfulVaultVersion,
          "The authenticated vault PUT and GET return 200 using api-version 2026-04-01.");
    }
    finally { trace.WriteEvidence(); }
  }

  static async Task test_dotnet_unregistered_certificate(Product server, HttpClient http, Authority issuer)
  {
    using var registered = ThrowawayCertificate();
    using var unregistered = ThrowawayCertificate();
    await RegisterCertificateClient(server, http, registered);
    var authority = new Uri(server.AuthorityOrigin);
    var vault = new Uri(server.Vault);
    var trace = new CertificateTrace(vault, authority);
    using var transport = Trust(trace, server.Root, issuer.Root);
    var client = CertificateClientFor(server, transport, unregistered);
    try
    {
      try
      {
        await client.GetSecretAsync("certificate-secret");
        throw new InvalidOperationException("An unregistered certificate authenticated.");
      }
      catch (AuthenticationFailedException error) when (error.InnerException is MsalServiceException refusal)
      {
        Check(refusal.ErrorCode == "invalid_client" && refusal.StatusCode == 401,
            "MSAL reports invalid_client with HTTP 401.");
        var body = JsonNode.Parse(refusal.ResponseBody)!;
        Check(body["error_codes"] is JsonArray codes && codes.Count == 1 && codes[0]!.GetValue<int>() == 700027,
            "The refusal carries code 700027.");
        Check(body["access_token"] is null, "The refusal carries no token.");
      }
      CheckInstanceDiscoveryRefused(trace);
      Check(trace.Attempts.Any(attempt => attempt.Destination == CertificateTrace.Origin(authority)
          && attempt is { Method: "POST", Path: "/{tenant}/oauth2/v2.0/token", Status: 401 }),
          "The transport observes the local token refusal.");
      Check(!trace.HasAuthenticatedAttempt(CertificateTrace.Origin(vault)),
          "No authenticated request is attempted at the vault origin, even without a response.");
    }
    finally { trace.WriteEvidence(); }
  }

  /// MSAL.NET 4.90.0 validates an authority it doesn't know by asking login.microsoftonline.com
  /// on the authority's port. The loopback-only transport refuses that request before it leaves
  /// the machine, so it gets no response, and MSAL continues without network instance metadata.
  static void CheckInstanceDiscoveryRefused(CertificateTrace trace)
  {
    var discovery = trace.Attempts.Where(attempt =>
        attempt.Destination.StartsWith("https://login.microsoftonline.com", StringComparison.Ordinal)).ToList();
    Check(discovery.Count > 0 && discovery.All(attempt =>
        attempt is { Method: "GET", Path: "/common/discovery/instance", Status: null }),
        "MSAL attempts instance discovery and gets no response.");
  }

  /// A self-signed RSA certificate with its private key, made for one test run and never stored.
  static X509Certificate2 ThrowawayCertificate()
  {
    using var key = RSA.Create(2048);
    var request = new CertificateRequest("CN=Synthetic Certificate Client", key,
        HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    using var created = request.CreateSelfSigned(DateTimeOffset.UtcNow.AddMinutes(-5),
        DateTimeOffset.UtcNow.AddHours(1));
    return X509CertificateLoader.LoadPkcs12(created.Export(X509ContentType.Pfx), null,
        X509KeyStorageFlags.Exportable);
  }

  /// Imports a fictional tenant whose application registers only the public part of
  /// `certificate`, with a service principal named for the vault's listener audience. Then it
  /// points the vault at the product's own authority and grants the client set and get.
  static async Task RegisterCertificateClient(Product server, HttpClient http, X509Certificate2 certificate)
  {
    var audience = $"https://azure-double.localhost:{new Uri(server.Vault).Port}";
    var document = new JsonObject
    {
      ["organization"] = new JsonObject
      {
        ["id"] = CertificateTenant,
        ["displayName"] = "Synthetic Certificate Tenant",
        ["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = "certificate.example", ["isDefault"] = true })
      },
      ["applications"] = new JsonArray(new JsonObject
      {
        ["id"] = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
        ["appId"] = CertificateClient,
        ["displayName"] = "Synthetic Certificate Client",
        ["keyCredentials"] = new JsonArray(new JsonObject
        {
          ["keyId"] = "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
          ["type"] = "AsymmetricX509Cert",
          ["usage"] = "Verify",
          ["key"] = Convert.ToBase64String(certificate.RawData)
        })
      }),
      ["servicePrincipals"] = new JsonArray(
        new JsonObject
        {
          ["id"] = CertificatePrincipal,
          ["appId"] = CertificateClient,
          ["displayName"] = "Synthetic Certificate Client"
        },
        new JsonObject
        {
          ["id"] = "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
          ["appId"] = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093",
          ["displayName"] = "Synthetic Key Vault",
          ["servicePrincipalNames"] = new JsonArray(audience)
        })
    };
    using var imported = await http.PostAsync($"{server.Portal}api/management/tenants",
        Product.Json(new JsonObject { ["document"] = document }));
    Check(imported.IsSuccessStatusCode, "The certificate tenant imports.");
    await server.ChangeConfiguration(http, configuration =>
    {
      configuration["tenant"] = CertificateTenant;
      configuration["authority"] = server.AuthorityOrigin;
      configuration["grants"] = new JsonObject { [CertificatePrincipal] = new JsonArray("set", "get") };
    });
  }

  /// A Secrets client whose released certificate credential signs in at the product's authority.
  static SecretClient CertificateClientFor(Product server, HttpClient http, X509Certificate2 certificate)
  {
    var credential = new ClientCertificateCredential(CertificateTenant, CertificateClient, certificate,
        new ClientCertificateCredentialOptions
        {
          AuthorityHost = new Uri(server.AuthorityOrigin),
          Transport = new HttpClientTransport(http)
        });
    var options = new SecretClientOptions(SecretClientOptions.ServiceVersion.V2026_04_01)
    { Transport = new HttpClientTransport(http) };
    return new SecretClient(new Uri(server.Vault), credential, options);
  }
}
