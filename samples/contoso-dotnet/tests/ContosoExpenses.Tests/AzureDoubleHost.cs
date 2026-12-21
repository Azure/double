using System.Diagnostics;
using System.Security.Cryptography.X509Certificates;

namespace ContosoExpenses.Tests;

/// <summary>
/// One running Azure Double with its HTTPS sign-in authority and Microsoft Graph listeners, which
/// the tests start, load a tenant into, and stop. A host is either a process or a container. Both
/// serve the same fixed addresses, so only one runs at a time.
/// </summary>
public abstract class AzureDoubleHost : IAsyncDisposable
{
    public const string Authority = "https://localhost:7402";
    public const string PortalStatus = "http://127.0.0.1:7400/api/status";

    /// <summary>The installation root certificate that signs the listeners' certificates.</summary>
    public X509Certificate2 Root { get; private set; } = null!;

    /// <summary>Starts Azure Double and waits until its portal reports ready.</summary>
    public async Task StartAsync()
    {
        using var portal = new HttpClient();
        if (await Answers(portal))
        {
            throw new InvalidOperationException(
                "Something already answers at " + PortalStatus + ". Stop that Azure Double first, so the tests never load a tenant into it.");
        }
        await LaunchAsync();
        for (var attempt = 0; attempt < 240; attempt++)
        {
            if (Exited() is { } why)
            {
                throw new InvalidOperationException($"Azure Double stopped before it was ready. {why}");
            }
            if (await Answers(portal))
            {
                Root = X509Certificate2.CreateFromPem(await RunAsync(["certificate", "export"]));
                return;
            }
            await Task.Delay(250);
        }
        throw new TimeoutException($"Azure Double didn't report ready after one minute. {Output()}");
    }

    /// <summary>Whether the portal answers its readiness request with <c>ready</c>.</summary>
    private static async Task<bool> Answers(HttpClient portal)
    {
        try
        {
            var report = await portal.GetStringAsync(PortalStatus);
            return report.Contains("\"status\":\"ready\"", StringComparison.Ordinal);
        }
        catch (HttpRequestException)
        {
            // The listener doesn't accept connections yet.
            return false;
        }
    }

    /// <summary>What Azure Double printed so far, for a message about why it failed.</summary>
    protected virtual string Output() => string.Empty;

    /// <summary>Why Azure Double already stopped, or null while it runs.</summary>
    protected virtual string? Exited() => null;

    /// <summary>Loads <paramref name="tenantJson"/>, a tenant document, into the running Azure Double.</summary>
    public virtual async Task ImportTenantAsync(string tenantJson) =>
        await RunAsync(["tenant", "import", "--document", "/dev/stdin"], tenantJson);

    /// <summary>Runs <c>azure-double</c> with <paramref name="arguments"/> and returns what it printed.</summary>
    protected Task<string> RunCommandAsync(IReadOnlyList<string> arguments) => RunAsync(arguments);

    /// <summary>Starts the process or container that is Azure Double.</summary>
    protected abstract Task LaunchAsync();

    /// <summary>Runs <c>azure-double</c> with <paramref name="arguments"/> next to the running instance.</summary>
    protected abstract ProcessStartInfo Command(IReadOnlyList<string> arguments);

    public abstract ValueTask DisposeAsync();

    private async Task<string> RunAsync(IReadOnlyList<string> arguments, string? input = null)
    {
        var start = Command(arguments);
        start.RedirectStandardInput = true;
        start.RedirectStandardOutput = true;
        start.RedirectStandardError = true;
        using var process = Process.Start(start)
            ?? throw new InvalidOperationException($"Could not start {start.FileName}.");
        var output = process.StandardOutput.ReadToEndAsync();
        var errors = process.StandardError.ReadToEndAsync();
        try
        {
            await process.StandardInput.WriteAsync(input ?? string.Empty);
            process.StandardInput.Close();
        }
        catch (IOException)
        {
            // The command ended before it read its input. Its exit code and errors say why.
        }
        await process.WaitForExitAsync();
        if (process.ExitCode != 0)
        {
            throw new InvalidOperationException(
                $"{start.FileName} {string.Join(' ', start.ArgumentList)} exited with {process.ExitCode}: {await errors}");
        }
        return await output;
    }
}
