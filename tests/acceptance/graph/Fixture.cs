using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Net.Http.Json;
using System.Net.Security;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.AspNetCore.Hosting.Server;
using Microsoft.AspNetCore.Hosting.Server.Features;
using Microsoft.Graph;
using Microsoft.Graph.Models.ODataErrors;
using User = Microsoft.Graph.Models.User;
using Microsoft.Kiota.Abstractions.Authentication;
using Microsoft.Kiota.Http.HttpClientLibrary.Middleware;
using Microsoft.Kiota.Http.HttpClientLibrary.Middleware.Options;

/// What a test runs against: Azure Double, or Microsoft Graph with the objects in `azure`.
sealed class Fixture(AzureInput? azure = null) : IAsyncDisposable
{
  public readonly AzureInput? Azure = azure;
  public readonly string Tenant = Values.Guid("tenant");
  public readonly string U = azure?.User ?? Values.Guid("user");
  public readonly string Guest = Values.Guid("guest");
  public readonly string[] Groups = azure?.Groups.Select(group => group.Id).ToArray()
      ?? Enumerable.Range(0, 20).Select(i => Values.Guid("group-" + i)).ToArray();
  public readonly string Before = Values.Name("before");
  public readonly string After = Values.Name("after");
  public readonly string Shared = azure?.Groups[0].Name ?? Values.Name("shared");
  public readonly string Reader = azure?.Groups[2].Name ?? Values.Name("reader") + "'s Group";
  public readonly string Alias = azure?.Groups[2].Alias ?? Values.Name("alias");
  public readonly string Domain = Values.Name("domain") + ".example.test";
  public string Principal => Values.Record("principal", "member@" + Domain);
  public string GuestPrincipal => Values.Record("guest-principal", "guest_" + Domain + "#EXT#@tenant." + Domain);
  public string OnPremises => Values.Record("on-premises", "localmember@" + Domain);
  public readonly List<(string Method, int Status, string? Retry, long Started, long Completed, string Body)> Attempts = [];
  public readonly List<string> AuthorityRequests = [];
  public readonly System.Collections.Concurrent.ConcurrentQueue<string> Diagnostics = new();
  public JsonObject Document = new();
  public GraphServiceClient Graph = null!;
  public HttpClient Http = null!;
  public HttpClient Application = null!;
  public string Portal = "";
  public string Origin = "";
  public string Issuer = "";
  public string? Bearer;
  public bool ProbeHost;
  public const long Now = 1800000000;
  /// The seed of Graph's request identifiers in each product this program starts.
  public const ulong RequestSeed = 5570557055705570557;
  readonly RSA signing = RSA.Create(2048);
  readonly string temporary = Path.Combine(Path.GetTempPath(), "graph-acceptance-" + Guid.NewGuid());
  readonly List<HttpClient> clients = [];
  Process product = null!;
  WebApplication authority = null!;
  X509Certificate2 root = null!;
  X509Certificate2 productRoot = null!;
  X509Certificate2 leaf = null!;
  string? version;
  TcpListener? control;
  Task? controlTask;

  public static void Check(bool condition, string message)
  {
    if (!condition) throw new InvalidOperationException(message);
  }

  public static void SetEqual(IEnumerable<string?> actual, params string[] expected)
  {
    var items = actual.ToArray();
    Check(items.Length == expected.Length && items.ToHashSet().SetEquals(expected), "ID sets differ");
  }

  public static (X509Certificate2 Root, X509Certificate2 Leaf) Certificates(string temporary)
  {
    Directory.CreateDirectory(temporary);
    using var rootKey = RSA.Create(2048);
    var ca = new CertificateRequest("CN=Graph acceptance root", rootKey, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    ca.CertificateExtensions.Add(new X509BasicConstraintsExtension(true, false, 0, true));
    ca.CertificateExtensions.Add(new X509KeyUsageExtension(X509KeyUsageFlags.KeyCertSign, true));
    var root = ca.CreateSelfSigned(DateTimeOffset.UtcNow.AddDays(-1), DateTimeOffset.UtcNow.AddDays(2));
    using var leafKey = RSA.Create(2048);
    var request = new CertificateRequest("CN=localhost", leafKey, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    var san = new SubjectAlternativeNameBuilder();
    san.AddDnsName("localhost");
    request.CertificateExtensions.Add(san.Build());
    request.CertificateExtensions.Add(new X509BasicConstraintsExtension(false, false, 0, true));
    request.CertificateExtensions.Add(new X509EnhancedKeyUsageExtension(
        new System.Security.Cryptography.OidCollection { new("1.3.6.1.5.5.7.3.1") }, true));
    using var publicLeaf = request.Create(root, DateTimeOffset.UtcNow.AddHours(-1),
        DateTimeOffset.UtcNow.AddDays(1), RandomNumberGenerator.GetBytes(16));
    using var keyedLeaf = publicLeaf.CopyWithPrivateKey(leafKey);
    var leaf = X509CertificateLoader.LoadPkcs12(keyedLeaf.Export(X509ContentType.Pfx), null);
    File.WriteAllText(Path.Combine(temporary, "root.pem"), root.ExportCertificatePem());
    File.WriteAllText(Path.Combine(temporary, "leaf.pem"), leaf.ExportCertificatePem());
    File.WriteAllText(Path.Combine(temporary, "key.pem"), leafKey.ExportPkcs8PrivateKeyPem());
    return (root, leaf);
  }

  public async Task Start()
  {
    if (Azure is not null)
    {
      Origin = AzureRun.Origin;
      await Seed();
      Bearer = Token(appOnly: true);
      Graph = Client();
      return;
    }
    Directory.CreateDirectory(temporary);
    if (Values.External)
    {
      var path = Environment.GetEnvironmentVariable("GRAPH_CERTIFICATES") ?? "/fixture";
      root = X509CertificateLoader.LoadCertificateFromFile(Path.Combine(path, "root.pem"));
      using var pem = X509Certificate2.CreateFromPemFile(Path.Combine(path, "leaf.pem"), Path.Combine(path, "key.pem"));
      leaf = X509CertificateLoader.LoadPkcs12(pem.Export(X509ContentType.Pfx), null);
    }
    else (root, leaf) = Certificates(temporary);
    var builder = WebApplication.CreateSlimBuilder();
    builder.Logging.ClearProviders();
    builder.WebHost.ConfigureKestrel(options => options.Listen(IPAddress.Loopback, Values.External ? 8444 : 0, listen => listen.UseHttps(leaf)));
    authority = builder.Build();
    authority.MapGet("/{tenant}/v2.0/.well-known/openid-configuration", async (string tenant, HttpContext context) =>
    {
      AuthorityRequests.Add(context.Request.Path);
      if (ProbeHost)
      {
        using var status = await Http.GetAsync(Portal + "api/status");
        Check(status.IsSuccessStatusCode, "Authority cannot call the host during discovery");
      }
      return Results.Json(new
      {
        issuer = Issuer + "/" + tenant + "/v2.0",
        jwks_uri = Issuer + "/" + tenant + "/discovery/v2.0/keys"
      });
    });
    authority.MapGet("/{tenant}/.well-known/openid-configuration", (string tenant, HttpContext context) =>
    {
      AuthorityRequests.Add(context.Request.Path);
      return Results.Json(new
      {
        issuer = "https://sts.windows.net/" + tenant + "/",
        jwks_uri = Issuer + "/" + tenant + "/discovery/v2.0/keys"
      });
    });
    authority.MapGet("/{tenant}/discovery/v2.0/keys", (HttpContext context) =>
    {
      AuthorityRequests.Add(context.Request.Path);
      var key = signing.ExportParameters(false);
      return Results.Json(new
      {
        keys = new[] { new { kty = "RSA", use = "sig", alg = "RS256",
                kid = Values.Name("signing-key"), n = B64(key.Modulus!), e = B64(key.Exponent!) } }
      });
    });
    authority.MapGet("/profile", async () =>
    {
      var user = await Graph.Me.GetAsync(c =>
      {
        Auth(c.Headers);
        c.QueryParameters.Select = ["id", "displayName", "userPrincipalName"];
      });
      Check(user != null, "The application received no profile");
      return Results.Json(new { user!.Id, user.DisplayName, user.UserPrincipalName });
    });
    await authority.StartAsync();
    Issuer = authority.Services.GetRequiredService<IServer>().Features.Get<IServerAddressesFeature>()!
        .Addresses.Single().Replace("127.0.0.1", "localhost");
    if (Values.External)
    {
      Portal = "http://127.0.0.1:8080/";
      Origin = "https://localhost:8443/";
      var productRootPath = Environment.GetEnvironmentVariable("GRAPH_PRODUCT_ROOT")
          ?? throw new InvalidOperationException("Set GRAPH_PRODUCT_ROOT to the product's exported installation root");
      productRoot = X509Certificate2.CreateFromPem(File.ReadAllText(productRootPath));
    }
    else
    {
      var info = new ProcessStartInfo(Environment.GetEnvironmentVariable("AZURE_DOUBLE_BINARY")
          ?? throw new InvalidOperationException("Set AZURE_DOUBLE_BINARY to the built executable"))
      { RedirectStandardOutput = true, RedirectStandardError = true, UseShellExecute = false };
      foreach (var argument in new[] { "start", "--portal-port", "0", "--resource-manager-port", "0",
            "--authority-port", "0", "--graph-origin", "https://localhost:0", "--key-vault-port", "0",
            "--trust-root", Path.Combine(temporary, "root.pem"),
            "--output", "json" }) info.ArgumentList.Add(argument);
      info.Environment["AZURE_DOUBLE_GRAPH_AUTHORITY"] = Issuer;
      info.Environment["AZURE_DOUBLE_GRAPH_SEED"] = RequestSeed.ToString(System.Globalization.CultureInfo.InvariantCulture);
      info.Environment["XDG_STATE_HOME"] = temporary;
      info.Environment["LOCALAPPDATA"] = temporary;
      info.Environment.Remove("AZURE_DOUBLE_SEED");
      product = Process.Start(info)!;
      product.ErrorDataReceived += (_, e) => { if (e.Data != null) Diagnostics.Enqueue(e.Data); };
      product.BeginErrorReadLine();
      var line = await product.StandardOutput.ReadLineAsync().WaitAsync(TimeSpan.FromSeconds(20));
      if (line == null)
        throw new InvalidOperationException("Product did not report readiness: " + string.Join("; ", Diagnostics));
      var ready = JsonNode.Parse(line!)!;
      Portal = ready["endpoints"]!["portal"]!.GetValue<string>();
      Origin = ready["endpoints"]!["graph"]!.GetValue<string>();
      var export = new ProcessStartInfo(info.FileName) { UseShellExecute = false, RedirectStandardOutput = true };
      foreach (var key in new[] { "XDG_STATE_HOME", "LOCALAPPDATA" })
        export.Environment[key] = info.Environment[key];
      export.ArgumentList.Add("certificate");
      export.ArgumentList.Add("export");
      using var exporter = Process.Start(export)!;
      var pem = await exporter.StandardOutput.ReadToEndAsync().WaitAsync(TimeSpan.FromSeconds(10));
      await exporter.WaitForExitAsync().WaitAsync(TimeSpan.FromSeconds(10));
      Check(exporter.ExitCode == 0, "Could not export the product installation root");
      productRoot = X509Certificate2.CreateFromPem(pem);
      File.WriteAllText(Path.Combine(temporary, "product-root.pem"), pem);
    }
    Check(IsLocalHttps(new Uri(Origin)) && IsLocalHttps(new Uri(Issuer)), "Expected localhost HTTPS endpoints");
    if (Environment.GetEnvironmentVariable("GRAPH_CONTROL_CLOSE") == "1")
    {
      control = new TcpListener(IPAddress.Loopback, 0);
      control.Start();
      controlTask = CloseConnections(control);
    }
    Http = new HttpClient(new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false });
    Application = new HttpClient(new SocketsHttpHandler
    {
      UseProxy = false,
      AllowAutoRedirect = false,
      SslOptions = new SslClientAuthenticationOptions { CertificateChainPolicy = TrustPolicy(root) }
    });
    clients.Add(Application);
    await StopClock();
    await Seed();
    Bearer = Token();
    Graph = Client();
  }

  // Graph resource URIs and v1 issuer values below are token claims, never connection targets.
  public string Token(string audience = "https://graph.microsoft.com", string? issuer = null,
      long exp = Now + 3600, long nbf = Now - 60, bool appOnly = false, bool badSignature = false,
      string? oid = null, string? tenant = null, string version = "2.0", bool clientClaim = true,
      string[]? roles = null)
  {
    if (Azure is not null)
    {
      Check(appOnly, "Azure issues only the tokens of the run's applications");
      return roles is null ? Azure.ReaderToken : Azure.OtherToken;
    }
    var header = B64(JsonSerializer.SerializeToUtf8Bytes(new { alg = "RS256", kid = Values.Name("signing-key") }));
    var claims = new Dictionary<string, object>
    {
      ["tid"] = tenant ?? Tenant,
      ["oid"] = oid ?? U,
      ["ver"] = version,
      ["iss"] = issuer ?? (version == "1.0" ? "https://sts.windows.net/" + Tenant + "/" : Issuer + "/" + Tenant + "/v2.0"),
      ["aud"] = audience,
      ["exp"] = exp,
      ["nbf"] = nbf
    };
    if (clientClaim) claims[version == "1.0" ? "appid" : "azp"] = Values.Guid("client-id");
    if (appOnly) claims["roles"] = roles ?? ["Directory.Read.All"];
    else claims["scp"] = "User.Read Directory.Read.All Group.Read.All User.Read.All";
    var message = header + "." + B64(JsonSerializer.SerializeToUtf8Bytes(claims));
    var signature = signing.SignData(Encoding.ASCII.GetBytes(message), HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    if (badSignature) signature[0] ^= 1;
    return message + "." + B64(signature);
  }

  public GraphServiceClient Client(int retries = 0)
  {
    var origin = new Uri(Origin);
    if (control?.LocalEndpoint is IPEndPoint closed)
      origin = new UriBuilder(origin) { Port = closed.Port }.Uri;
    var transport = new SocketsHttpHandler
    {
      UseProxy = false,
      AllowAutoRedirect = false,
      SslOptions = new SslClientAuthenticationOptions
      {
        // Without a policy, the client trusts the certificates that the system trusts.
        CertificateChainPolicy = Azure is null ? GraphTrustPolicy() : null
      }
    };
    var observer = new Observer(Attempts, origin) { InnerHandler = transport };
    var retry = new RetryHandler(new RetryHandlerOption { MaxRetry = retries, Delay = 1 })
    { InnerHandler = observer };
    var http = new HttpClient(retry) { Timeout = TimeSpan.FromSeconds(30) };
    clients.Add(http);
    return new GraphServiceClient(http, new AnonymousAuthenticationProvider(), new Uri(origin, "v1.0").AbsoluteUri);
  }

  static bool IsLocalHttps(Uri uri) => uri.Scheme == "https" && uri.Host == "localhost";

  public X509ChainPolicy GraphTrustPolicy() => TrustPolicy(productRoot);

  static X509ChainPolicy TrustPolicy(X509Certificate2 trustedRoot) => new()
  {
    TrustMode = X509ChainTrustMode.CustomRootTrust,
    CustomTrustStore = { trustedRoot },
    RevocationMode = X509RevocationMode.NoCheck
  };

  public void Auth(Microsoft.Kiota.Abstractions.RequestHeaders headers)
  {
    if (Bearer != null) headers.Add("Authorization", "Bearer " + Bearer);
  }

  public async Task Seed(int users = 2, int groups = 3)
  {
    Document = new JsonObject
    {
      ["organization"] = new JsonObject
      {
        ["id"] = Tenant,
        ["displayName"] = "Synthetic tenant",
        ["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = Domain },
                new JsonObject { ["name"] = "tenant." + Domain })
      },
      ["users"] = new JsonArray(Enumerable.Range(0, users).Select(i => (JsonNode)new JsonObject
      {
        ["id"] = i == 0 ? U : i == 1 ? Guest : Values.Guid("extra-user-" + i),
        ["displayName"] = i == 0 ? Before : Values.Name("guest-name"),
        ["userPrincipalName"] = i == 0 ? Principal : i == 1
              ? GuestPrincipal : $"user{i}@{Domain}",
        ["onPremisesUserPrincipalName"] = i == 0 ? OnPremises : null,
        ["userType"] = i == 1 ? "Guest" : "Member"
      }).ToArray()),
      ["groups"] = new JsonArray(Enumerable.Range(0, groups).Select(i => (JsonNode)new JsonObject
      {
        ["id"] = Groups[i],
        ["displayName"] = i < 2 ? Shared : Reader,
        ["mailNickname"] = i == 2 ? Alias : $"group{i}",
        ["mail"] = i == 2 ? Alias + "@" + Domain : null,
        ["securityEnabled"] = i != 2,
        ["mailEnabled"] = false
      }).ToArray())
    };
    await Import();
  }

  public JsonObject Group(int index) => (JsonObject)Document["groups"]![index]!;
  public void Members(int index, params string[] ids) =>
      Group(index)["members@odata.bind"] = new JsonArray(ids.Select(id =>
          (JsonNode)JsonValue.Create(Origin + "v1.0/directoryObjects/" + id)!).ToArray());

  public async Task Import()
  {
    // The run created the objects before the program started. The document still says what a test expects.
    if (Azure is not null) return;
    using var request = new HttpRequestMessage(HttpMethod.Post, Portal + "api/management/tenants")
    { Content = JsonContent.Create(new { document = Document }) };
    if (version != null) request.Headers.Add("If-Match", version);
    using var response = await Http.SendAsync(request);
    var body = await response.Content.ReadAsStringAsync();
    Check(response.IsSuccessStatusCode, "Tenant import failed: " + body);
    version = JsonNode.Parse(body)!["etag"]!.ToString();
  }

  /// Stops the instance's service clock at `Now`, so the tokens this fixture signs are current
  /// whatever the host time is. `azure-double time stop` and `time set` send the same requests.
  async Task StopClock()
  {
    using var stopped = await Http.PostAsJsonAsync(Portal + "api/management/time/stop", new { });
    Check(stopped.IsSuccessStatusCode, "Clock stop failed: " + await stopped.Content.ReadAsStringAsync());
    var instant = DateTimeOffset.FromUnixTimeSeconds(Now).UtcDateTime.ToString("yyyy-MM-ddTHH:mm:ssZ",
        System.Globalization.CultureInfo.InvariantCulture);
    using var set = await Http.PutAsJsonAsync(Portal + "api/management/time", new { instant });
    Check(set.IsSuccessStatusCode, "Clock set failed: " + await set.Content.ReadAsStringAsync());
  }

  public async Task Fault(int count, int seconds)
  {
    using var response = await Http.PutAsJsonAsync(Portal + "api/management/faults/throttle-" + Guid.NewGuid(),
        new { path = "/v1.0/users/" + U, count, retryAfter = seconds });
    Check(response.IsSuccessStatusCode, "Fault setup failed: " + await response.Content.ReadAsStringAsync());
  }

  /// The date that an error must have: the time at which `StopClock` stopped Azure Double, or on Azure the error's own
  /// date if it is within a minute of the response's.
  public DateTimeOffset? ErrorDate(ODataError error)
  {
    if (Azure is null) return DateTimeOffset.FromUnixTimeSeconds(Now);
    var response = DateTimeOffset.Parse(error.ResponseHeaders["Date"].Single(), CultureInfo.InvariantCulture);
    var date = error.Error?.InnerError?.Date;
    return (date - response)?.Duration() < TimeSpan.FromMinutes(1) ? date : response;
  }

  public async Task<User> Read() => await Graph.Users[U].GetAsync(c => Auth(c.Headers))
      ?? throw new InvalidOperationException("No user returned");

  public async ValueTask DisposeAsync()
  {
    foreach (var client in clients) client.Dispose();
    Http?.Dispose();
    if (product != null)
    {
      if (!product.HasExited) product.Kill(true);
      await product.WaitForExitAsync();
      product.Dispose();
    }
    if (authority != null) await authority.DisposeAsync();
    signing.Dispose();
    leaf?.Dispose();
    root?.Dispose();
    productRoot?.Dispose();
    if (control != null)
    {
      control.Stop();
      try { await controlTask!; }
      catch (SocketException) { }
      catch (ObjectDisposedException) { }
    }
    if (Directory.Exists(temporary)) Directory.Delete(temporary, true);
  }

  static async Task CloseConnections(TcpListener listener)
  {
    while (true)
    {
      using var socket = await listener.AcceptTcpClientAsync();
    }
  }

  static string B64(byte[] bytes) => Convert.ToBase64String(bytes).TrimEnd('=').Replace('+', '-').Replace('/', '_');
  sealed class Observer(List<(string Method, int Status, string? Retry, long Started, long Completed, string Body)> attempts,
      Uri origin) : DelegatingHandler
  {
    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellation)
    {
      Check(request.RequestUri?.GetLeftPart(UriPartial.Authority) == origin.GetLeftPart(UriPartial.Authority),
          "Graph request leaves the configured HTTPS origin");
      var started = Stopwatch.GetTimestamp();
      var response = await base.SendAsync(request, cancellation);
      var body = await response.Content.ReadAsStringAsync(cancellation);
      attempts.Add((request.Method.Method, (int)response.StatusCode, request.Headers.TryGetValues("Retry-Attempt", out var values) ? values.Single() : null,
          started, Stopwatch.GetTimestamp(), body));
      return response;
    }
  }
}
