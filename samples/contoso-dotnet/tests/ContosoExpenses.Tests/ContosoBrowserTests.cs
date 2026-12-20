using System.Diagnostics.CodeAnalysis;
using System.Text.Json;
using System.Text.RegularExpressions;
using Microsoft.Playwright;

namespace ContosoExpenses.Tests;

/// <summary>
/// Signs in to Contoso Expenses in a real browser, driven by Playwright, through Azure Double's
/// sign-in page. The app listens on a port of this machine, and the browser trusts only the
/// certificate that Azure Double's authority presents, by its public key. Each test starts its own
/// Azure Double, with a new password and client secret. The subclasses say whether Azure Double is
/// a process or a container.
/// </summary>
[TestClass]
public abstract class ContosoBrowserTests
{
    /// <summary>
    /// Playwright's driver, started once for the run: a machine where it can't start would otherwise
    /// try again, and hang, in every test. It stops with the process.
    /// </summary>
    private static readonly Lazy<Task<IPlaywright>> Driver = new(StartDriverAsync);

    private AzureDoubleHost host = null!;
    private ContosoApp app = null!;
    private IPlaywright playwright = null!;
    private IBrowser browser = null!;
    private IBrowserContext context = null!;
    private IPage page = null!;
    private string password = null!;
    private string address = null!;

    /// <summary>The Azure Double host to test, or null when this machine can't run it.</summary>
    protected abstract AzureDoubleHost? CreateHost();

    [TestInitialize]
    public async Task StartAsync()
    {
        host = CreateHost() ?? throw new AssertInconclusiveException("This host isn't available here.");
        try
        {
            playwright = await Driver.Value;
        }
        catch (Exception error)
        {
            Unavailable($"Playwright's driver didn't start: {error.Message}");
        }
        await host.StartAsync();
        password = SampleTenant.Secret();
        var clientSecret = SampleTenant.Secret();
        Trust.Add(host.Root);
        // The app binds a port the system picks, on the loopback address only, before the tenant
        // names the address, so no other program can take the port in between. The app asks the
        // authority for its metadata only when the first request arrives.
        app = new ContosoApp(clientSecret, $"{AzureDoubleHost.Authority}/{SampleTenant.Id}/v2.0");
        address = $"http://localhost:{app.Serve()}";
        await host.ImportTenantAsync(await SampleTenant.LoadAsync(password, clientSecret, address));

        // The browser keeps certificate validation on and accepts only the key of the certificate
        // the authority presents, after the test has checked that it chains to Azure Double's root.
        var pin = await Trust.PinAsync("localhost", 7402, host.Root);
        browser = await Launch([$"--ignore-certificate-errors-spki-list={pin}"]);
        context = await browser.NewContextAsync();
        page = await context.NewPageAsync();
    }

    [TestCleanup]
    public async Task StopAsync()
    {
        // Each resource is released even when an earlier one fails to close, so a crashed browser
        // never leaves Azure Double holding the ports for the tests that follow.
        try
        {
            if (browser is not null)
            {
                await browser.DisposeAsync();
            }
        }
        finally
        {
            try
            {
                if (app is not null)
                {
                    await app.DisposeAsync();
                }
            }
            finally
            {
                if (host is not null)
                {
                    await host.DisposeAsync();
                }
            }
        }
    }

    private static async Task<IPlaywright> StartDriverAsync()
    {
        var driver = await Playwright.CreateAsync().WaitAsync(TimeSpan.FromSeconds(60));
        AppDomain.CurrentDomain.ProcessExit += (_, _) => driver.Dispose();
        return driver;
    }

    /// <summary>
    /// A machine without a working browser skips the browser tests and says why, unless
    /// <c>CONTOSO_REQUIRE_BROWSER</c> is set, which makes the missing browser a failure.
    /// </summary>
    [DoesNotReturn]
    private static void Unavailable(string reason)
    {
        const string install = "Install Chromium once from the sample's folder with: "
            + "pwsh tests/ContosoExpenses.Tests/bin/Debug/net10.0/playwright.ps1 install chromium";
        if (Environment.GetEnvironmentVariable("CONTOSO_REQUIRE_BROWSER") is { Length: > 0 })
        {
            Assert.Fail($"CONTOSO_REQUIRE_BROWSER is set, and {reason}. {install}");
        }
        throw new AssertInconclusiveException($"{reason}. {install}");
    }

    private async Task<IBrowser> Launch(string[] args)
    {
        try
        {
            return await playwright.Chromium.LaunchAsync(new BrowserTypeLaunchOptions { Headless = true, Args = args });
        }
        catch (PlaywrightException error) when (error.Message.Contains("Executable doesn't exist", StringComparison.Ordinal))
        {
            Unavailable("Chromium isn't installed for Playwright");
            throw;
        }
    }

    [TestMethod]
    public async Task The_home_page_has_a_title_and_the_experimental_banner()
    {
        var response = await page.GotoAsync(address);

        Assert.AreEqual(200, response!.Status);
        StringAssert.Contains(await page.TitleAsync(), "Contoso Expenses");
        StringAssert.Contains(await Text("banner"), "experimental and not for production use");
        Assert.IsFalse((await page.Locator("body").InnerTextAsync()).Contains("unofficial", StringComparison.OrdinalIgnoreCase));
    }

    [TestMethod]
    public async Task Picking_an_account_signs_in_Adele_and_the_authorize_request_uses_PKCE()
    {
        await page.GotoAsync(address);
        await page.GetByTestId("sign-in").ClickAsync();
        await AtSignInPage();

        var query = System.Web.HttpUtility.ParseQueryString(new Uri(page.Url).Query);
        StringAssert.EndsWith(new Uri(page.Url).AbsolutePath, "/oauth2/v2.0/authorize");
        Assert.AreEqual("code", query["response_type"]);
        Assert.AreEqual($"{address}/signin-oidc", query["redirect_uri"]);
        Assert.AreEqual("S256", query["code_challenge_method"]);

        // The account picker posts the account with path=pick and no password.
        var posts = Record();
        await page.GetByRole(AriaRole.Button, new() { Name = $"Sign in as Adele Vance, {SampleTenant.Adele}", Exact = true }).ClickAsync();
        await AtAccountPage();

        var form = Assert.ContainsSingle(posts);
        Assert.AreEqual(SampleTenant.Adele, form["username"]);
        Assert.AreEqual("pick", form["path"]);
        Assert.IsNull(form["password"]);
        await AssertAccount("Adele Vance", SampleTenant.Adele);
    }

    [TestMethod]
    public async Task A_password_signs_in_Alex_through_Use_a_password()
    {
        await page.GotoAsync(address);
        await page.GetByTestId("sign-in").ClickAsync();
        await AtSignInPage();

        var posts = Record();
        await page.Locator("details").Filter(new() { HasText = "Use a password" })
            .GetByText("Use a password", new() { Exact = true }).ClickAsync();
        await page.GetByRole(AriaRole.Button, new() { NameRegex = new Regex("^Select Alex Wilber") }).ClickAsync();
        await page.GetByLabel("Test password").FillAsync(password);
        await page.GetByRole(AriaRole.Button, new() { Name = "Sign in", Exact = true }).ClickAsync();
        await AtAccountPage();

        var form = Assert.ContainsSingle(posts);
        Assert.AreEqual(SampleTenant.Alex, form["username"]);
        Assert.AreEqual(password, form["password"]);
        Assert.IsNull(form["path"]);
        await AssertAccount("Alex Wilber", SampleTenant.Alex);
    }

    [TestMethod]
    public async Task A_browser_without_the_pin_rejects_the_authority_certificate()
    {
        await using var strict = await Launch([]);
        var tab = await strict.NewPageAsync();

        var error = await Assert.ThrowsAsync<PlaywrightException>(() => tab.GotoAsync(AzureDoubleHost.Authority));

        StringAssert.Contains(error.Message, "ERR_CERT_AUTHORITY_INVALID");
    }

    [TestMethod]
    public async Task The_groups_endpoint_answers_the_signed_in_browser_with_the_groups_from_Graph()
    {
        await SignInByPicking();

        var groups = await context.APIRequest.GetAsync($"{address}/api/groups");

        Assert.AreEqual(200, groups.Status);
        CollectionAssert.AreEqual(new[] { "Approvers", "Employees" }, JsonSerializer.Deserialize<string[]>(await groups.TextAsync()));
    }

    [TestMethod]
    public async Task Signing_out_needs_the_forms_token_and_ends_the_session()
    {
        await SignInByPicking();

        // A link or another page's redirect makes a GET of the sign-out address, which opens in its
        // own tab. Chromium shows its own error page for the refused method, so the test reads the
        // response itself.
        var tab = await context.NewPageAsync();
        var refused = tab.WaitForResponseAsync(r => r.Url == $"{address}/signout" && r.Request.Method == "GET");
        try
        {
            await tab.GotoAsync($"{address}/signout");
        }
        catch (PlaywrightException error) when (error.Message.Contains("ERR_HTTP_RESPONSE_CODE_FAILURE", StringComparison.Ordinal))
        {
        }
        Assert.AreEqual(405, (await refused).Status);
        await tab.CloseAsync();
        await AssertStillSignedIn();

        // Another site's form posts without the antiforgery token.
        var untokened = await context.APIRequest.PostAsync($"{address}/signout", new() { MaxRedirects = 0, Form = context.APIRequest.CreateFormData() });
        Assert.AreEqual(400, untokened.Status);
        await AssertStillSignedIn();

        var signOuts = new List<IRequest>();
        void Record(object? _, IRequest request)
        {
            if (request.Url == $"{address}/signout")
            {
                signOuts.Add(request);
            }
        }
        page.Request += Record;
        await page.GetByTestId("sign-out").ClickAsync();
        await page.GetByTestId("sign-in").WaitForAsync();
        page.Request -= Record;

        var signOut = Assert.ContainsSingle(signOuts);
        Assert.AreEqual("POST", signOut.Method);
        Assert.IsFalse(string.IsNullOrEmpty(System.Web.HttpUtility.ParseQueryString(signOut.PostData ?? "")["__RequestVerificationToken"]));

        // Signing out ends the sign-in page's session too, so the account page sends her back to
        // sign in and doesn't sign her straight in again.
        await page.GotoAsync($"{address}/account");
        await AtSignInPage();
    }

    private async Task SignInByPicking()
    {
        await page.GotoAsync(address);
        await page.GetByTestId("sign-in").ClickAsync();
        await AtSignInPage();
        await page.GetByRole(AriaRole.Button, new() { Name = $"Sign in as Adele Vance, {SampleTenant.Adele}", Exact = true }).ClickAsync();
        await AtAccountPage();
    }

    private async Task AtSignInPage()
    {
        await page.WaitForURLAsync(url => url.StartsWith(AzureDoubleHost.Authority, StringComparison.Ordinal));
        await page.GetByRole(AriaRole.Heading, new() { Name = "Pick an account", Exact = true }).WaitForAsync();
    }

    private async Task AtAccountPage()
    {
        await page.WaitForURLAsync(url => url.StartsWith($"{address}/account", StringComparison.Ordinal));
        await page.GetByTestId("account-name").WaitForAsync();
    }

    private async Task AssertAccount(string name, string user)
    {
        Assert.AreEqual(name, await Text("account-name"));
        Assert.AreEqual(user, await Text("account-username"));
        Assert.AreEqual(SampleTenant.Id, await Text("account-tenant"));
    }

    /// <summary>Opens the account page and expects it to still show Adele's account, with no new sign-in.</summary>
    private async Task AssertStillSignedIn()
    {
        await page.GotoAsync($"{address}/account");
        Assert.AreEqual($"{address}/account", page.Url);
        Assert.AreEqual("Adele Vance", await Text("account-name"));
    }

    private async Task<string> Text(string testId) => (await page.GetByTestId(testId).InnerTextAsync()).Trim();

    /// <summary>The form fields that the page sends to Azure Double's sign-in page from now on.</summary>
    private List<System.Collections.Specialized.NameValueCollection> Record()
    {
        var posts = new List<System.Collections.Specialized.NameValueCollection>();
        page.Request += (_, request) =>
        {
            if (request.Method == "POST" && request.Url.StartsWith(AzureDoubleHost.Authority, StringComparison.Ordinal))
            {
                posts.Add(System.Web.HttpUtility.ParseQueryString(request.PostData ?? ""));
            }
        };
        return posts;
    }
}

/// <summary>Runs the browser tests against Azure Double as a process: <c>AZURE_DOUBLE</c> or <c>azure-double</c> on the search path.</summary>
[TestClass]
public sealed class BrowserWithAzureDoubleProcess : ContosoBrowserTests
{
    protected override AzureDoubleHost? CreateHost()
    {
        var host = new ProcessAzureDouble();
        return host.IsAvailable() ? host : null;
    }
}

/// <summary>Runs the browser tests against Azure Double in a container of the image that <c>AZURE_DOUBLE_IMAGE</c> names.</summary>
[TestClass]
public sealed class BrowserWithAzureDoubleContainer : ContosoBrowserTests
{
    protected override AzureDoubleHost? CreateHost()
    {
        var host = new ContainerAzureDouble();
        return host.IsAvailable() ? host : null;
    }
}
