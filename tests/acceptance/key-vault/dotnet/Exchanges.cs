using System.Net.Http.Headers;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json.Nodes;

// Records each exchange of the running case with the vault: one request the client sent and the response to it,
// as the client saw them, without the value of Authorization. The acceptance check and the run against Azure
// replace the other values that a recording mustn't hold.
static partial class Tests
{
  internal static readonly List<JsonObject> Exchanges = [];

  // What the exchanges hold of this run, each by the placeholder that stands for it.
  internal static readonly Dictionary<string, string> Replacements = [];

  // The scheme, host, and port of the vault whose exchanges are recorded, or null before a vault is known.
  static string? recordedVault;

  internal static void RecordVault(Uri vault, string tenant)
  {
    recordedVault = vault.GetLeftPart(UriPartial.Authority);
    Replacements["{endpoint}"] = recordedVault;
    Replacements["{vault}"] = vault.Authority;
    Replacements["{tenant}"] = tenant;
  }

  // A request's body, read before the request is sent, so the content can still be sent.
  internal static async Task<byte[]> Sent(HttpRequestMessage request, CancellationToken cancellation)
  {
    if (request.Content is not { } content) return [];
    await content.LoadIntoBufferAsync(cancellation);
    return await content.ReadAsByteArrayAsync(cancellation);
  }

  internal static async Task Record(HttpRequestMessage request, byte[] sent, HttpResponseMessage response,
      CancellationToken cancellation)
  {
    if (recordedVault is null || request.RequestUri!.GetLeftPart(UriPartial.Authority) != recordedVault) return;
    await response.Content.LoadIntoBufferAsync(cancellation);
    var received = await response.Content.ReadAsByteArrayAsync(cancellation);
    var asked = Message(request.Headers, request.Content?.Headers, sent);
    asked["method"] = request.Method.Method;
    asked["target"] = request.RequestUri.PathAndQuery;
    var answer = Message(response.Headers, response.Content.Headers, received);
    answer["status"] = (int)response.StatusCode;
    Exchanges.Add(new JsonObject { ["request"] = asked, ["response"] = answer });
  }

  // A message's headers, its body's length in bytes, and its body as text. A body that isn't UTF-8 is null,
  // with the SHA-256 of its bytes.
  static JsonObject Message(HttpHeaders headers, HttpHeaders? content, byte[] body)
  {
    var named = new JsonObject();
    foreach (var (name, values) in content is null ? headers : headers.Concat(content))
      named[name] = name.Equals("Authorization", StringComparison.OrdinalIgnoreCase) ? "" : string.Join(", ", values);
    string? text;
    try { text = new UTF8Encoding(false, true).GetString(body); }
    catch (DecoderFallbackException) { text = null; }
    var message = new JsonObject { ["headers"] = named, ["length"] = body.Length, ["body"] = text };
    if (text == null) message["digest"] = Convert.ToHexString(SHA256.HashData(body));
    return message;
  }

  // Writes the exchanges of a test that ran against Azure Double where the suite's runner asked for them.
  internal static void WriteExchanges()
  {
    if (Environment.GetEnvironmentVariable("ACCEPTANCE_EXCHANGES") is not { Length: > 0 } file) return;
    var replacements = new JsonObject();
    foreach (var (placeholder, value) in Replacements) replacements[placeholder] = value;
    File.WriteAllText(file, new JsonObject
    {
      ["replacements"] = replacements,
      ["exchanges"] = new JsonArray(Exchanges.Select(exchange => (JsonNode)exchange.DeepClone()).ToArray()),
    }.ToJsonString());
  }
}
