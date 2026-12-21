using System.Diagnostics;

namespace ContosoExpenses.Tests;

/// <summary>
/// Azure Double as a process of the <c>azure-double</c> executable that <c>AZURE_DOUBLE</c> names,
/// or the one on the search path. It keeps its state in a new folder that it makes when it starts, so the tests never touch a
/// developer's own installation root, and it needs no container engine.
/// </summary>
public sealed class ProcessAzureDouble : AzureDoubleHost
{
    private readonly string executable =
        Environment.GetEnvironmentVariable("AZURE_DOUBLE") is { Length: > 0 } named ? named : "azure-double";
    private string? state;
    private readonly System.Text.StringBuilder printed = new();
    private Process? server;

    /// <summary>Whether the executable runs, which is how the tests know to skip this host.</summary>
    public bool IsAvailable()
    {
        try
        {
            using var probe = Process.Start(Command(["--version"]).WithRedirects());
            probe?.WaitForExit();
            return probe?.ExitCode == 0;
        }
        catch (System.ComponentModel.Win32Exception)
        {
            return false;
        }
    }

    protected override Task LaunchAsync()
    {
        state = Directory.CreateTempSubdirectory("contoso-expenses-tests-").FullName;
        // The authority and Microsoft Graph serve HTTPS at localhost, which the app's clients need.
        server = Process.Start(Command(
            ["start", "--authority-origin", Authority, "--graph-origin", "https://localhost:7403"])
            .WithRedirects())
            ?? throw new InvalidOperationException($"Could not start {executable}.");
        server.OutputDataReceived += (_, line) => Print(line.Data);
        server.ErrorDataReceived += (_, line) => Print(line.Data);
        server.BeginOutputReadLine();
        server.BeginErrorReadLine();
        return Task.CompletedTask;
    }

    protected override string Output()
    {
        lock (printed)
        {
            return printed.ToString();
        }
    }

    protected override string? Exited() =>
        server is { HasExited: true } ? $"It exited with {server.ExitCode}. {Output()}" : null;

    private void Print(string? line)
    {
        lock (printed)
        {
            printed.AppendLine(line);
        }
    }

    /// <summary>
    /// Passes the tenant as a file in this instance's state folder, because <c>/dev/stdin</c> doesn't
    /// exist on Windows. The folder is deleted when the instance stops.
    /// </summary>
    public override async Task ImportTenantAsync(string tenantJson)
    {
        var document = Path.Combine(state ?? throw new InvalidOperationException("Azure Double isn't started."), "tenant.json");
        await File.WriteAllTextAsync(document, tenantJson);
        await RunCommandAsync(["tenant", "import", "--document", document]);
    }

    protected override ProcessStartInfo Command(IReadOnlyList<string> arguments)
    {
        var start = new ProcessStartInfo(executable);
        foreach (var argument in arguments)
        {
            start.ArgumentList.Add(argument);
        }
        if (state is not null)
        {
            start.Environment["XDG_STATE_HOME"] = state;
        }
        return start;
    }

    public override ValueTask DisposeAsync()
    {
        if (server is { HasExited: false })
        {
            server.Kill(entireProcessTree: true);
            server.WaitForExit();
        }
        server?.Dispose();
        if (state is not null)
        {
            try
            {
                Directory.Delete(state, recursive: true);
            }
            catch (IOException)
            {
                // A leftover temporary folder must not hide a test's own failure.
            }
        }
        return ValueTask.CompletedTask;
    }
}

internal static class ProcessStartInfoExtensions
{
    /// <summary>Discards a child's output so an unread pipe can't stop it.</summary>
    public static ProcessStartInfo WithRedirects(this ProcessStartInfo start)
    {
        start.RedirectStandardOutput = true;
        start.RedirectStandardError = true;
        return start;
    }
}
