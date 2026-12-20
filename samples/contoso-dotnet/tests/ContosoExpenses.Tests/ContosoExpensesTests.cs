using System.Net;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace ContosoExpenses.Tests;

/// <summary>
/// Signs in to Contoso Expenses against a real Azure Double, the way a browser does: through the
/// authority's sign-in page, with Azure Double's tenant loaded. Each test starts its own Azure
/// Double, with a new password and client secret. The subclasses say whether it is a process or a
/// container.
/// </summary>
[TestClass]
public abstract partial class ContosoExpensesTests
{
    private const string Tenant = SampleTenant.Id;
    private const string Adele = SampleTenant.Adele;
    private const string Alex = SampleTenant.Alex;

    /// <summary>
    /// Fails the run when neither host is available, so a machine with no Azure Double never
    /// reports a pass for tests that didn't run.
    /// </summary>
    [AssemblyInitialize]
    public static void RequireAHost(TestContext context)
    {
        if (!new ProcessAzureDouble().IsAvailable() && !new ContainerAzureDouble().IsAvailable())
        {
            Assert.Fail(
                "No Azure Double is available to test against. Put azure-double on the search path or set AZURE_DOUBLE, "
                + "or set AZURE_DOUBLE_IMAGE to a loaded image and have Podman (or CONTAINER_ENGINE) run it.");
        }
    }

    private AzureDoubleHost host = null!;
    private ContosoApp app = null!;
    private HttpClient browser = null!;
    private HttpClient authority = null!;
    private string password = null!;

    /// <summary>The Azure Double host to test, or null when this machine can't run it.</summary>
    protected abstract AzureDoubleHost? CreateHost();

    [TestInitialize]
    public async Task StartAsync()
    {
        host = CreateHost() ?? throw new AssertInconclusiveException("This host isn't available here.");
        await host.StartAsync();
        password = SampleTenant.Secret();
        var clientSecret = SampleTenant.Secret();
        // The app is registered for the address the test host serves, not the sample's port 5000.
        await host.ImportTenantAsync(await SampleTenant.LoadAsync(password, clientSecret, ContosoApp.Address));
        Trust.Add(host.Root);
        app = new ContosoApp(clientSecret, $"{AzureDoubleHost.Authority}/{Tenant}/v2.0");
        browser = app.Browser();
        var handler = Trust.Handler();
        handler.AllowAutoRedirect = false;
        authority = new HttpClient(handler);
    }

    [TestCleanup]
    public async Task StopAsync()
    {
        authority?.Dispose();
        browser?.Dispose();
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

    [TestMethod]
    public async Task Picking_an_account_signs_in_Adele()
    {
        await SignInByPickingAsync(Adele);

        var account = await GetAsync("/account");
        Assert.AreEqual("Adele Vance", Text(account, "account-name"));
        Assert.AreEqual(Adele, Text(account, "account-username"));
        Assert.AreEqual(Tenant, Text(account, "account-tenant"));
    }

    [TestMethod]
    public async Task A_password_signs_in_Alex_who_is_in_one_group()
    {
        await SignInWithPasswordAsync(Alex, password);

        var account = await GetAsync("/account");
        Assert.AreEqual("Alex Wilber", Text(account, "account-name"));
        CollectionAssert.AreEqual(new[] { "Employees" }, await GroupsAsync());
    }

    [TestMethod]
    public async Task The_groups_endpoint_lists_the_groups_that_Microsoft_Graph_reports_for_the_user()
    {
        await SignInByPickingAsync(Adele);

        CollectionAssert.AreEqual(new[] { "Approvers", "Employees" }, await GroupsAsync());
    }

    [TestMethod]
    public async Task A_wrong_password_does_not_sign_in()
    {
        var returned = await SignInWithPasswordAsync(Alex, "not-the-password", expectCode: false);

        Assert.AreEqual(HttpStatusCode.BadRequest, returned.StatusCode);
        StringAssert.Contains(await returned.Content.ReadAsStringAsync(), "The member account or password is invalid.");
        await AssertSignInRequiredAsync("/account");
    }

    [TestMethod]
    public async Task Pages_and_the_groups_endpoint_send_a_visitor_to_sign_in()
    {
        await AssertSignInRequiredAsync("/account");
        await AssertSignInRequiredAsync("/api/groups");
    }

    [TestMethod]
    public async Task Signing_out_needs_the_forms_antiforgery_token_and_ends_the_session()
    {
        await SignInByPickingAsync(Adele);
        var page = await browser.GetAsync("/account");
        var html = await page.Content.ReadAsStringAsync();

        Assert.AreEqual(HttpStatusCode.MethodNotAllowed, (await browser.GetAsync("/signout")).StatusCode);
        Assert.AreEqual(HttpStatusCode.BadRequest, (await browser.PostAsync("/signout", new FormUrlEncodedContent([]))).StatusCode);
        Assert.AreEqual("Adele Vance", Text(await GetAsync("/account"), "account-name"));

        var form = Form.Read(html, new Uri($"{ContosoApp.Address}/account"), "<form[^>]*action=\"/signout\"");
        var signedOut = await browser.PostAsync(form.Action, form.With());
        Assert.AreEqual(HttpStatusCode.Redirect, signedOut.StatusCode);
        await AssertSignInRequiredAsync("/account");
    }

    /// <summary>Starts the sign-in, picks <paramref name="user"/> on the authority's page, and returns to the app.</summary>
    private async Task SignInByPickingAsync(string user)
    {
        var page = await OpenSignInPageAsync();
        var picker = Form.Read(page.Html, page.Address, "<form id=\"accounts\"");
        var granted = await authority.PostAsync(picker.Action, picker.With(("username", user)));
        await ReturnToAppAsync(granted, expectCode: true);
    }

    /// <summary>Starts the sign-in and enters <paramref name="user"/> and <paramref name="secret"/> in the password form.</summary>
    private async Task<HttpResponseMessage> SignInWithPasswordAsync(string user, string secret, bool expectCode = true)
    {
        var page = await OpenSignInPageAsync();
        var form = Form.Read(page.Html, page.Address, "<form method=\"post\"");
        var granted = await authority.PostAsync(form.Action, form.With(("username", user), ("password", secret)));
        return await ReturnToAppAsync(granted, expectCode);
    }

    private async Task<(string Html, Uri Address)> OpenSignInPageAsync()
    {
        var challenge = await browser.GetAsync("/signin");
        Assert.AreEqual(HttpStatusCode.Redirect, challenge.StatusCode, "The app redirects to the authority.");
        var address = challenge.Headers.Location!;
        Assert.AreEqual(AzureDoubleHost.Authority, $"{address.Scheme}://{address.Authority}");
        var page = await authority.GetAsync(address);
        Assert.AreEqual(HttpStatusCode.OK, page.StatusCode);
        return (await page.Content.ReadAsStringAsync(), address);
    }

    /// <summary>Posts the authority's answer to the app's callback, as the browser does for a form_post response.</summary>
    private async Task<HttpResponseMessage> ReturnToAppAsync(HttpResponseMessage granted, bool expectCode)
    {
        var html = await granted.Content.ReadAsStringAsync();
        if (!expectCode)
        {
            return granted;
        }
        Assert.AreEqual(HttpStatusCode.OK, granted.StatusCode, html);
        var callback = Form.Read(html, new Uri(AzureDoubleHost.Authority));
        var returned = await browser.PostAsync(callback.Action, callback.With());
        Assert.AreEqual(HttpStatusCode.Redirect, returned.StatusCode, await returned.Content.ReadAsStringAsync());
        return returned;
    }

    private async Task<string[]?> GroupsAsync() => JsonSerializer.Deserialize<string[]>(await GetAsync("/api/groups"));

    private async Task<string> GetAsync(string path)
    {
        var response = await browser.GetAsync(path);
        var body = await response.Content.ReadAsStringAsync();
        Assert.AreEqual(HttpStatusCode.OK, response.StatusCode, body);
        return body;
    }

    private async Task AssertSignInRequiredAsync(string path)
    {
        var response = await browser.GetAsync(path);
        Assert.AreEqual(HttpStatusCode.Redirect, response.StatusCode, path);
        StringAssert.StartsWith(response.Headers.Location!.AbsoluteUri, AzureDoubleHost.Authority);
    }

    private static string Text(string html, string testId)
    {
        var match = Regex.Match(html, $"data-testid=\"{testId}\">([^<]*)<");
        Assert.IsTrue(match.Success, $"No {testId} in:\n{html}");
        return WebUtility.HtmlDecode(match.Groups[1].Value);
    }

}

/// <summary>Runs the tests against Azure Double as a process: <c>AZURE_DOUBLE</c> or <c>azure-double</c> on the search path.</summary>
[TestClass]
public sealed class WithAzureDoubleProcess : ContosoExpensesTests
{
    protected override AzureDoubleHost? CreateHost()
    {
        var host = new ProcessAzureDouble();
        return host.IsAvailable() ? host : null;
    }
}

/// <summary>Runs the tests against Azure Double in a container of the image that <c>AZURE_DOUBLE_IMAGE</c> names.</summary>
[TestClass]
public sealed class WithAzureDoubleContainer : ContosoExpensesTests
{
    protected override AzureDoubleHost? CreateHost()
    {
        var host = new ContainerAzureDouble();
        return host.IsAvailable() ? host : null;
    }
}
