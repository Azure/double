using System.Collections.Concurrent;
using System.Net;
using System.Net.Security;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json.Nodes;
using Microsoft.IdentityModel.JsonWebTokens;
using Microsoft.IdentityModel.Tokens;

sealed class Authority : IDisposable
{
  internal const string Tenant = "11111111-1111-4111-8111-111111111111";
  internal const string Application = "22222222-2222-4222-8222-222222222222";
  internal const string Principal = "33333333-3333-4333-8333-333333333333";
  internal const string ObserverApplication = "66666666-6666-4666-8666-666666666666";
  internal const string ObserverPrincipal = "77777777-7777-4777-8777-777777777777";
  internal const string User = "44444444-4444-4444-8444-444444444444";
  internal const string Group = "55555555-5555-4555-8555-555555555555";
  internal static readonly long Time = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
  readonly RSA signing = RSA.Create(2048);
  readonly RSA tlsKey = RSA.Create(2048);
  readonly TcpListener listener = new(IPAddress.Loopback, 0);
  readonly TcpListener metadataListener = new(IPAddress.Loopback, 0);
  readonly CancellationTokenSource stop = new();
  readonly X509Certificate2 certificate;
  readonly bool secure;
  readonly ConcurrentDictionary<string, int> requests = new();
  readonly ConcurrentQueue<string> scopes = new();
  internal string Origin { get; }
  readonly string httpMetadataOrigin;
  internal string MetadataOrigin => HttpsMetadata ? Origin : httpMetadataOrigin;
  internal string Root { get; }
  internal bool VersionOne { get; set; }
  internal bool HttpsMetadata { get; set; }
  internal bool LocalOidc { get; set; }
  internal string CredentialAuthority => LocalOidc ? $"{Origin}dstsv2" : Origin;
  internal string Issuer => LocalOidc
      ? $"{Origin}dstsv2/{Tenant}"
      : $"https://login.microsoftonline.com/{Tenant}/v2.0";
  // The issuer Microsoft Entra ID's v1.0 discovery document publishes and its v1.0 tokens carry.
  internal string VersionOneIssuer => $"https://sts.windows.net/{Tenant}/";
  internal bool UserCaller { get; set; }
  internal string? Variant { get; set; }
  internal string Audience { get; set; } = "https://vault.azure.net";

  internal Authority(bool secure = true)
  {
    this.secure = secure;
    using var rootKey = RSA.Create(2048);
    var rootRequest = new CertificateRequest("CN=Synthetic Test Authority", rootKey,
        HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    rootRequest.CertificateExtensions.Add(new X509BasicConstraintsExtension(true, false, 0, true));
    rootRequest.CertificateExtensions.Add(new X509KeyUsageExtension(X509KeyUsageFlags.KeyCertSign, true));
    rootRequest.CertificateExtensions.Add(new X509SubjectKeyIdentifierExtension(rootRequest.PublicKey, false));
    using var root = rootRequest.CreateSelfSigned(DateTimeOffset.UtcNow.AddHours(-1),
        DateTimeOffset.UtcNow.AddDays(2));
    var request = new CertificateRequest("CN=localhost", tlsKey,
        HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    request.CertificateExtensions.Add(new X509BasicConstraintsExtension(false, false, 0, true));
    // Python 3.13 and later verify TLS with X509 strict checks, which require the leaf to
    // name its issuer's key.
    request.CertificateExtensions.Add(X509AuthorityKeyIdentifierExtension.CreateFromCertificate(root, true, false));
    request.CertificateExtensions.Add(new X509KeyUsageExtension(X509KeyUsageFlags.DigitalSignature, true));
    var names = new SubjectAlternativeNameBuilder();
    names.AddDnsName("localhost");
    names.AddDnsName("vault.azure-double.localhost");
    names.AddIpAddress(IPAddress.Loopback);
    request.CertificateExtensions.Add(names.Build());
    using var leaf = request.Create(root, DateTimeOffset.UtcNow.AddMinutes(-30),
        DateTimeOffset.UtcNow.AddDays(1), RandomNumberGenerator.GetBytes(16));
    using var ephemeral = leaf.CopyWithPrivateKey(tlsKey);
    // Re-import through a PFX round trip so the certificate carries a persisted (not ephemeral)
    // private key. SslStream.AuthenticateAsServerAsync on Windows rejects an ephemeral-keyed
    // certificate for server authentication with "the platform does not support ephemeral keys",
    // so the in-memory key from CopyWithPrivateKey needs this round trip before it can serve TLS.
    certificate = X509CertificateLoader.LoadPkcs12(
        ephemeral.Export(X509ContentType.Pfx), null, X509KeyStorageFlags.Exportable);
    Root = root.ExportCertificatePem();
    listener.Start();
    Origin = $"{(secure ? "https" : "http")}://localhost:{((IPEndPoint)listener.LocalEndpoint).Port}/";
    metadataListener.Start();
    httpMetadataOrigin = $"http://localhost:{((IPEndPoint)metadataListener.LocalEndpoint).Port}/";
    _ = Listen(listener, secure);
    _ = Listen(metadataListener, false);
  }

  internal static string Encode(byte[] bytes) =>
      Convert.ToBase64String(bytes).TrimEnd('=').Replace('+', '-').Replace('/', '_');

  internal string ExportHostCertificate(string directory)
  {
    Directory.CreateDirectory(directory);
    var certificatePath = Path.GetFullPath(Path.Combine(directory, "synthetic-vault.pem"));
    var keyPath = Path.GetFullPath(Path.Combine(directory, "synthetic-vault-key.pem"));
    File.WriteAllText(certificatePath, certificate.ExportCertificatePem());
    File.WriteAllText(keyPath, tlsKey.ExportPkcs8PrivateKeyPem());
    return $"vault.azure-double.localhost={certificatePath},{keyPath}";
  }

  internal string Mint(JsonObject? changes = null)
  {
    var claims = new JsonObject
    {
      ["ver"] = "2.0",
      ["tid"] = Tenant,
      ["oid"] = Principal,
      ["azp"] = Application,
      ["iss"] = Issuer,
      ["aud"] = Audience,
      ["nbf"] = Time - 600,
      ["exp"] = Time + 172800,
      ["iat"] = Time - 600
    };
    if (VersionOne)
    {
      claims["ver"] = "1.0";
      claims["appid"] = Application;
      claims.Remove("azp");
      claims["iss"] = VersionOneIssuer;
    }
    if (changes is not null)
      foreach (var pair in changes)
        claims[pair.Key] = pair.Value?.DeepClone();
    var observer = claims["oid"]?.GetValue<string>() == ObserverPrincipal;
    if (!observer)
    {
      switch (Variant)
      {
        case "issuer": claims["iss"] = "https://invalid.example/"; break;
        case "tenant": claims["tid"] = "88888888-8888-4888-8888-888888888888"; break;
        case "audience": claims["aud"] = "https://invalid.example"; break;
        case "expired": claims["exp"] = Time - 1; break;
      }
    }
    var header = Encode(Encoding.UTF8.GetBytes("""{"alg":"RS256","kid":"test-signing-key","typ":"JWT"}"""));
    var payload = Encode(Encoding.UTF8.GetBytes(claims.ToJsonString()));
    var content = $"{header}.{payload}";
    if (!observer && Variant == "signature")
    {
      using var unrelated = RSA.Create(2048);
      return $"{content}.{Encode(unrelated.SignData(Encoding.ASCII.GetBytes(content), HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1))}";
    }
    return $"{content}.{Encode(signing.SignData(Encoding.ASCII.GetBytes(content), HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1))}";
  }

  internal JsonObject Statistics() => new()
  {
    ["requests"] = new JsonObject(requests.Select(pair =>
        new KeyValuePair<string, JsonNode?>(pair.Key, JsonValue.Create(pair.Value)))),
    ["scopes"] = new JsonArray(scopes.Select(scope => (JsonNode?)JsonValue.Create(scope)).ToArray())
  };

  internal async Task Verify(string token, bool versionOne = false, string[]? validAudiences = null)
  {
    var policy = new X509ChainPolicy
    {
      TrustMode = X509ChainTrustMode.CustomRootTrust,
      RevocationMode = X509RevocationMode.NoCheck
    };
    policy.CustomTrustStore.Add(X509Certificate2.CreateFromPem(Root));
    using var http = new HttpClient(new SocketsHttpHandler
    {
      UseProxy = false,
      SslOptions = new SslClientAuthenticationOptions { CertificateChainPolicy = policy }
    });
    var discovery = JsonNode.Parse(await http.GetStringAsync(
        $"{httpMetadataOrigin}{Tenant}/v2.0/.well-known/openid-configuration"))!;
    var keys = new JsonWebKeySet(await http.GetStringAsync(discovery["jwks_uri"]!.GetValue<string>()));
    var result = await new JsonWebTokenHandler().ValidateTokenAsync(token, new TokenValidationParameters
    {
      RequireSignedTokens = true,
      ValidateIssuerSigningKey = true,
      IssuerSigningKeys = keys.GetSigningKeys(),
      ValidAlgorithms = [SecurityAlgorithms.RsaSha256],
      ValidateIssuer = true,
      ValidIssuer = versionOne ? VersionOneIssuer : discovery["issuer"]!.GetValue<string>(),
      ValidateAudience = true,
      ValidAudiences = validAudiences ?? ["https://vault.azure.net", "cfa8b339-82a2-471a-a3c9-0fc0be7a4093"],
      ValidateLifetime = true,
      RequireExpirationTime = true,
      ClockSkew = TimeSpan.Zero
    });
    if (!result.IsValid) throw new InvalidOperationException("The generated test token failed validation.");
  }

  async Task Listen(TcpListener source, bool useTls)
  {
    while (!stop.IsCancellationRequested)
    {
      TcpClient client;
      try { client = await source.AcceptTcpClientAsync(stop.Token); }
      catch (OperationCanceledException) { break; }
      _ = ServeReported(client, useTls);
    }
  }

  async Task ServeReported(TcpClient client, bool useTls)
  {
    try { await Serve(client, useTls); }
    catch (Exception error)
    {
      Console.Error.WriteLine($"Test authority connection failed ({error.GetType().Name}: {error.Message}).");
    }
  }

  async Task Serve(TcpClient client, bool useTls)
  {
    using (client)
    using (var stream = useTls ? new SslStream(client.GetStream()) : (Stream)client.GetStream())
    {
      if (stream is SslStream tls)
        await tls.AuthenticateAsServerAsync(certificate, false, false);
      var bytes = new List<byte>();
      var buffer = new byte[1];
      while (bytes.Count < 65536)
      {
        if (await stream.ReadAsync(buffer) == 0) return;
        bytes.Add(buffer[0]);
        if (bytes.Count >= 4 && bytes.TakeLast(4).SequenceEqual("\r\n\r\n"u8.ToArray())) break;
      }
      var head = Encoding.ASCII.GetString(bytes.ToArray());
      var path = head.Split(' ')[1].Split('?')[0];
      var length = head.Split("\r\n").FirstOrDefault(line =>
          line.StartsWith("Content-Length:", StringComparison.OrdinalIgnoreCase));
      var body = new byte[length is null ? 0 : int.Parse(length.Split(':')[1])];
      await stream.ReadExactlyAsync(body);
      requests.AddOrUpdate(path, 1, (_, count) => count + 1);
      JsonNode response;
      int status = 200;
      if (path.EndsWith("/.well-known/openid-configuration"))
        response = new JsonObject
        {
          // The v1.0 document at /{tenant}/.well-known/openid-configuration names the v1.0 issuer;
          // the v2.0 document and the local OIDC document name their own.
          ["issuer"] = path.Contains("/v2.0/") || path.StartsWith("/dstsv2") ? Issuer : VersionOneIssuer,
          ["jwks_uri"] = $"{MetadataOrigin}{Tenant}/discovery/v2.0/keys",
          ["authorization_endpoint"] = $"{Origin}{Tenant}/oauth2/v2.0/authorize",
          ["token_endpoint"] = $"{Origin}{Tenant}/oauth2/v2.0/token"
        };
      else if (path.EndsWith("/keys"))
      {
        var key = signing.ExportParameters(false);
        response = new JsonObject
        {
          ["keys"] = new JsonArray(new JsonObject
          {
            ["kty"] = "RSA",
            ["use"] = "sig",
            ["alg"] = "RS256",
            ["kid"] = "test-signing-key",
            ["n"] = Encode(key.Modulus!),
            ["e"] = Encode(key.Exponent!)
          })
        };
      }
      else if (path.EndsWith("/token"))
      {
        var form = Encoding.UTF8.GetString(body).Split('&').Select(field =>
            field.Split('=', 2)).ToDictionary(field => field[0],
            field => Uri.UnescapeDataString(field[1].Replace('+', ' ')));
        scopes.Enqueue(form["scope"]);
        var caller = form["client_id"];
        var resource = form["scope"].EndsWith("/.default")
            ? form["scope"][..^"/.default".Length] : form["scope"];
        var token = Mint(new JsonObject
        {
          ["oid"] = caller == ObserverApplication ? ObserverPrincipal : UserCaller ? User : Principal,
          [VersionOne ? "appid" : "azp"] = caller,
          ["aud"] = resource
        });
        if (Variant is null || caller == ObserverApplication)
          await Verify(token, VersionOne, [resource, "cfa8b339-82a2-471a-a3c9-0fc0be7a4093"]);
        response = new JsonObject
        {
          ["access_token"] = token,
          ["token_type"] = "Bearer",
          ["expires_in"] = 3600
        };
      }
      else if (path == "/mint")
        response = new JsonObject { ["token"] = Mint(JsonNode.Parse(body)!.AsObject()) };
      else if (path == "/stats") response = Statistics();
      else { status = 404; response = new JsonObject { ["error"] = "unknown_test_dependency" }; }
      var output = Encoding.UTF8.GetBytes(response.ToJsonString());
      await stream.WriteAsync(Encoding.ASCII.GetBytes(
          $"HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {output.Length}\r\nConnection: close\r\n\r\n"));
      await stream.WriteAsync(output);
      if (stream is SslStream tlsStream) await tlsStream.ShutdownAsync();
    }
  }

  public void Dispose()
  {
    stop.Cancel();
    listener.Stop();
    metadataListener.Stop();
    certificate.Dispose();
    signing.Dispose();
    tlsKey.Dispose();
    stop.Dispose();
  }
}
