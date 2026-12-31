using System.Text;
using System.Text.Json.Nodes;
using Azure.Core;
using Azure.Core.Pipeline;

// Records each exchange of the running case, which is one request a Storage client sends and the
// response to it, and the status and error code of each response. It reads a response's body before
// the client does and gives the client the same bytes. It keeps no Authorization value. The
// acceptance check and the run against Azure replace the other values that a recording mustn't hold.
sealed class Responses : HttpPipelineSynchronousPolicy
{
    public static readonly List<string> Seen = [];
    public static readonly List<JsonObject> Exchanges = [];

    // The address of the account, which a request's target leaves out. Null in a run of one test,
    // which records no exchange.
    public static Uri? Endpoint;

    public static void Clear()
    {
        Seen.Clear();
        Exchanges.Clear();
    }

    public override void OnReceivedResponse(HttpMessage message)
    {
        var response = message.Response;
        var code = response.Headers.TryGetValue("x-ms-error-code", out var value) ? $" {value}" : "";
        Seen.Add($"{message.Request.Method} {response.Status}{code}");

        if (Endpoint is not { } endpoint) return;
        var sent = new MemoryStream();
        message.Request.Content?.WriteTo(sent, CancellationToken.None);
        var received = new MemoryStream();
        if (response.ContentStream is { } stream)
        {
            stream.CopyTo(received);
            received.Position = 0;
            response.ContentStream = received;
        }
        var uri = message.Request.Uri.ToUri();
        var path = uri.AbsolutePath;
        var account = endpoint.AbsolutePath.TrimEnd('/');
        if (account.Length > 0 && (path == account || path.StartsWith(account + "/", StringComparison.Ordinal)))
            path = path[account.Length..];
        if (path.Length == 0) path = "/";
        var request = Message(message.Request.Headers.Select(header => (header.Name, header.Value)), sent.ToArray());
        request["method"] = message.Request.Method.Method;
        request["target"] = path + uri.Query;
        var answer = Message(response.Headers.Select(header => (header.Name, header.Value)), received.ToArray());
        answer["status"] = response.Status;
        Exchanges.Add(new JsonObject { ["request"] = request, ["response"] = answer });
    }

    // A message's headers, its body's length in bytes, and its body as text. A body that isn't UTF-8
    // is null, with the SHA-256 of its bytes.
    static JsonObject Message(IEnumerable<(string Name, string Value)> headers, byte[] body)
    {
        var named = new JsonObject();
        foreach (var (name, value) in headers)
            named[name] = name.Equals("Authorization", StringComparison.OrdinalIgnoreCase) ? "" : value;
        string? text;
        try { text = new UTF8Encoding(false, true).GetString(body); }
        catch (DecoderFallbackException) { text = null; }
        var message = new JsonObject { ["headers"] = named, ["length"] = body.Length, ["body"] = text };
        if (text == null) message["digest"] = Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(body));
        return message;
    }
}
