using System.Net.Security;
using System.Security.Cryptography.X509Certificates;

namespace ContosoExpenses.Tests;

/// <summary>
/// An HTTP handler that trusts the installation roots of the Azure Doubles these tests started,
/// and nothing else. Every Azure Double makes its own root, and some libraries keep the first HTTP
/// client they build for the life of the process, so the handler trusts every root added so far,
/// not only the current one.
/// </summary>
public static class Trust
{
    private static readonly Lock Gate = new();
    private static readonly List<X509Certificate2> Roots = [];

    public static void Add(X509Certificate2 root)
    {
        lock (Gate)
        {
            Roots.Add(root);
        }
    }

    /// <summary>
    /// The pin that Chromium's <c>--ignore-certificate-errors-spki-list</c> takes for the
    /// certificate that the server at <paramref name="host"/> and <paramref name="port"/> presents:
    /// the base64 SHA-256 of its public key. It fails unless the certificate chains to
    /// <paramref name="root"/>, the root of the Azure Double this test started, so the pin is never
    /// taken from a stranger or from an Azure Double left over from an earlier test.
    /// </summary>
    public static async Task<string> PinAsync(string host, int port, X509Certificate2 root)
    {
        using var client = new System.Net.Sockets.TcpClient();
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        await client.ConnectAsync(host, port, timeout.Token);
        await using var stream = new SslStream(client.GetStream(), leaveInnerStreamOpen: false);
        using var handler = Handler([root]);
        var options = handler.SslOptions!;
        options.TargetHost = host;
        await stream.AuthenticateAsClientAsync(options, timeout.Token);
        using var leaf = new X509Certificate2(stream.RemoteCertificate!);
        return Convert.ToBase64String(System.Security.Cryptography.SHA256.HashData(leaf.PublicKey.ExportSubjectPublicKeyInfo()));
    }

    public static SocketsHttpHandler Handler() => Handler(null);

    /// <summary>A handler that trusts only <paramref name="only"/>, or every root the tests started when it is null.</summary>
    private static SocketsHttpHandler Handler(X509Certificate2[]? only) => new()
    {
        SslOptions = new SslClientAuthenticationOptions
        {
            RemoteCertificateValidationCallback = (_, certificate, _, errors) =>
            {
                if (certificate is null)
                {
                    return false;
                }
                using var leaf = new X509Certificate2(certificate);
                using var chain = new X509Chain();
                chain.ChainPolicy.TrustMode = X509ChainTrustMode.CustomRootTrust;
                lock (Gate)
                {
                    foreach (var root in only ?? [.. Roots])
                    {
                        chain.ChainPolicy.CustomTrustStore.Add(root);
                    }
                }
                chain.ChainPolicy.RevocationMode = X509RevocationMode.NoCheck;
                // Only a name mismatch is left to the platform's own verdict, so a certificate for
                // another host fails even when a root signed it.
                var nameErrors = errors & SslPolicyErrors.RemoteCertificateNameMismatch;
                return chain.Build(leaf) && nameErrors == SslPolicyErrors.None;
            },
        },
    };
}
