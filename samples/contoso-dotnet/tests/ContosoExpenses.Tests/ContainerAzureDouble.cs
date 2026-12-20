using System.Diagnostics;

namespace ContosoExpenses.Tests;

/// <summary>
/// Azure Double in a container of the image that <c>AZURE_DOUBLE_IMAGE</c> names, run with the
/// engine that <c>CONTAINER_ENGINE</c> names, Podman by default. The container publishes the
/// portal and the four listeners on the host's loopback address, at the ports the app's settings
/// and the tenant's origins use. The image's default command serves them over HTTPS.
/// </summary>
public sealed class ContainerAzureDouble : AzureDoubleHost
{
    private readonly string engine =
        Environment.GetEnvironmentVariable("CONTAINER_ENGINE") is { Length: > 0 } named ? named : "podman";
    private readonly string? image = Environment.GetEnvironmentVariable("AZURE_DOUBLE_IMAGE");
    private readonly string name = $"contoso-expenses-tests-{Environment.ProcessId}";

    /// <summary>Whether an image is named and the engine runs, which is how the tests know to skip this host.</summary>
    public bool IsAvailable()
    {
        if (string.IsNullOrEmpty(image))
        {
            return false;
        }
        try
        {
            using var probe = Process.Start(Engine(["--version"]));
            probe?.WaitForExit();
            return probe?.ExitCode == 0;
        }
        catch (System.ComponentModel.Win32Exception)
        {
            return false;
        }
    }

    protected override async Task LaunchAsync()
    {
        using var run = Process.Start(Engine([
            "run", "--detach", "--name", name, "--read-only", "--pull=never",
            "--publish", "127.0.0.1:7400-7404:7400-7404", image!,
        ])) ?? throw new InvalidOperationException($"Could not start {engine}.");
        await run.WaitForExitAsync();
        if (run.ExitCode != 0)
        {
            throw new InvalidOperationException($"{engine} run failed: {await run.StandardError.ReadToEndAsync()}");
        }
    }

    protected override ProcessStartInfo Command(IReadOnlyList<string> arguments) =>
        Engine(["exec", "--interactive", name, "azure-double", .. arguments]);

    public override async ValueTask DisposeAsync()
    {
        using var remove = Process.Start(Engine(["rm", "--force", "--time", "0", name]));
        if (remove is not null)
        {
            await remove.WaitForExitAsync();
        }
    }

    private ProcessStartInfo Engine(IReadOnlyList<string> arguments)
    {
        var start = new ProcessStartInfo(engine) { RedirectStandardOutput = true, RedirectStandardError = true };
        foreach (var argument in arguments)
        {
            start.ArgumentList.Add(argument);
        }
        return start;
    }
}
