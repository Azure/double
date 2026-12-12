#if WEB
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json.Nodes;
using Microsoft.AspNetCore.Authentication;
using Microsoft.AspNetCore.Authentication.Cookies;
using Microsoft.AspNetCore.Authentication.OpenIdConnect;
using Microsoft.AspNetCore.WebUtilities;
using Microsoft.Identity.Web;
using Microsoft.Playwright;

static partial class Acceptance
{
    /// <summary>How the web app redeems the authorization code.</summary>
    internal enum Redemption
    {
        /// <summary>The OpenID Connect handler redeems it with the client secret.</summary>
        Handler,
        /// <summary>
        /// Microsoft.Identity.Web redeems it through MSAL.NET with the app's certificate, for an app
        /// configured with Instance and TenantId: MSAL.NET uses a Microsoft Entra authority.
        /// </summary>
        Msal,
        /// <summary>
        /// As <see cref="Msal"/>, for an app configured with Authority: Microsoft.Identity.Web 4.16.1
        /// preserves it and MSAL.NET uses it as a generic OpenID Connect authority.
        /// </summary>
        MsalWithAuthority
    }

    public static Task test_member_web_sign_in() => WebFlow(false, [Scope], Redemption.Handler);
    public static Task test_web_sign_out_callback() => WebFlow(true, [Scope], Redemption.Handler);

    /// <summary>
    /// An app that names no API asks for openid, profile and offline_access alone; Microsoft Graph
    /// hosts those scopes.
    /// </summary>
    public static async Task test_web_sign_in_with_sign_in_scopes_only()
    {
        GraphConsent();
        await WebFlow(false, [], Redemption.Msal);
    }

    /// <summary>A scope with no resource identifier is a Microsoft Graph permission.</summary>
    public static async Task test_web_sign_in_with_a_graph_scope()
    {
        GraphConsent();
        await WebFlow(false, ["User.Read"], Redemption.Handler);
    }

    public static Task test_web_certificate_redemption_with_an_authority() =>
        WebFlow(false, [Scope], Redemption.MsalWithAuthority);

    /// <summary>
    /// The profile scope that Microsoft.Identity.Web always requests adds preferred_username to the
    /// ID token, and Microsoft.Identity.Web names the signed-in user from that claim.
    /// </summary>
    public static Task test_web_user_name_from_profile_claims() =>
        WebFlow(false, [Scope], Redemption.Handler, userName: true);

    /// <summary>Microsoft Graph's service principal, and the tenant's consent for the app to sign users in.</summary>
    internal static void GraphConsent()
    {
        string graph = Guid.NewGuid().ToString();
        Document["servicePrincipals"]!.AsArray().Add(new JsonObject
        {
            ["id"] = graph,
            ["appId"] = "00000003-0000-0000-c000-000000000000",
            ["servicePrincipalNames"] = new JsonArray("https://graph.microsoft.com")
        });
        Document["oauth2PermissionGrants"]!.AsArray().Add(new JsonObject
        {
            ["id"] = "graph-consent",
            ["clientId"] = ClientSp,
            ["resourceId"] = graph,
            ["consentType"] = "AllPrincipals",
            ["scope"] = "openid profile offline_access User.Read"
        });
    }

    internal static async Task WebFlow(bool logout, string[] scopes, Redemption redemption, bool userName = false)
    {
        const string appOrigin = "https://localhost:18582";
        bool msal = redemption != Redemption.Handler;
        RSA? clientKey = null;
        X509Certificate2? clientCertificate = null;
        if (msal) (clientKey, clientCertificate) = await Certificate();
        using var ownedKey = clientKey;
        using var ownedCertificate = clientCertificate;
        var sink = new AssertionSink();
        Document["applications"]![0]!["web"]!["redirectUris"] = new JsonArray(
            appOrigin + "/signin-oidc", appOrigin + "/signout-callback-oidc");
        await Import();
        using var certificate = X509Certificate2.CreateFromPemFile(
            Environment.GetEnvironmentVariable("AUTHORITY_CERT")!,
            Environment.GetEnvironmentVariable("AUTHORITY_KEY")!);
        var builder = WebApplication.CreateBuilder();
        builder.Logging.ClearProviders();
        builder.WebHost.ConfigureKestrel(server => server.ListenLocalhost(18582, listener => listener.UseHttps(certificate)));
        string? identityToken = null, accessToken = null, nonce = null, challengeState = null, callbackState = null, requested = null;
        var authentication = builder.Services.AddAuthentication(OpenIdConnectDefaults.AuthenticationScheme)
            .AddMicrosoftIdentityWebApp(options =>
            {
                if (redemption == Redemption.MsalWithAuthority)
                {
                    options.Authority = $"{Authority}/v2.0";
                }
                else
                {
                    options.Instance = Origin + "/";
                    options.TenantId = Tenant;
                }
                options.ClientId = Client;
                if (msal)
                    options.ClientCredentials = [CertificateDescription.FromCertificate(clientCertificate!)];
                else
                    options.ClientSecret = Secret;
                options.ResponseType = "code";
                options.ResponseMode = "form_post";
                options.UsePkce = true;
                foreach (string scope in scopes) options.Scope.Add(scope);
                options.SaveTokens = true;
                options.Events.OnTokenResponseReceived = context =>
                {
                    identityToken = context.TokenEndpointResponse.IdToken;
                    accessToken = context.TokenEndpointResponse.AccessToken;
                    return Task.CompletedTask;
                };
            });
        if (msal)
        {
            authentication.EnableTokenAcquisitionToCallDownstreamApi().AddInMemoryTokenCaches();
            builder.Services.ConfigureHttpClientDefaults(http => http.AddHttpMessageHandler(() => new AssertionRecorder(sink)));
        }
        builder.Services.AddAuthorization();
        await using var application = builder.Build();
        application.UseAuthentication();
        application.UseAuthorization();
        application.MapGet("/private", () => "Authenticated local session.").RequireAuthorization();
        application.MapGet("/user", (HttpContext context) => context.User.Identity?.Name ?? "").RequireAuthorization();
        application.MapGet("/logout", async context =>
        {
            await context.SignOutAsync(CookieAuthenticationDefaults.AuthenticationScheme);
            await context.SignOutAsync(OpenIdConnectDefaults.AuthenticationScheme,
                new AuthenticationProperties { RedirectUri = "/signedout" });
        });
        application.MapGet("/signedout", () => "Signed out.");
        await application.StartAsync();
        try
        {
            using var playwright = await Playwright.CreateAsync();
            await using var browser = await playwright.Chromium.LaunchAsync(new()
            {
                Headless = true, ExecutablePath = Environment.GetEnvironmentVariable("CHROMIUM_EXECUTABLE")
            });
            var page = await browser.NewPageAsync();
            page.Request += (_, request) =>
            {
                if (request.Url.Contains("/oauth2/v2.0/authorize?"))
                {
                    var query = QueryHelpers.ParseQuery(new Uri(request.Url).Query);
                    nonce = query["nonce"].ToString();
                    challengeState = query["state"].ToString();
                    requested = query["scope"].ToString();
                }
                if (request.Url == appOrigin + "/signin-oidc" && request.Method == "POST")
                    callbackState = QueryHelpers.ParseQuery(request.PostData ?? "")["state"].ToString();
            };
            await page.GotoAsync(appOrigin + "/private");
            Check(page.Url.Contains("/oauth2/v2.0/authorize?") && identityToken == null);
            await page.Locator("#username").FillAsync($"member@{Domain}");
            await page.Locator("#password").FillAsync(Password);
            await page.Locator("#submit").ClickAsync();
            await page.WaitForURLAsync(appOrigin + "/private");
            Check((await page.TextContentAsync("body"))!.Contains("Authenticated local session."));
            Check(!string.IsNullOrEmpty(challengeState) && callbackState == challengeState);
            var identity = await Validate(identityToken!, Client, nonce);
            Check(identity.GetClaim("oid").Value == User);
            if (scopes.Length == 0)
                Check(requested!.Split(' ').Order().SequenceEqual(new[] { "offline_access", "openid", "profile" }));
            if (redemption == Redemption.Handler && scopes.Contains(Scope))
                await Validate(accessToken!, Resource);
            else if (redemption == Redemption.Handler)
                Check(!string.IsNullOrEmpty(accessToken));
            if (msal)
                CheckAssertion(sink.Assertion, clientCertificate!, redemption == Redemption.Msal, false);
            Check(!identity.TryGetClaim("idp", out var idp) || idp.Value == identity.Issuer);
            if (userName)
            {
                await page.GotoAsync(appOrigin + "/user");
                Check((await page.TextContentAsync("body"))?.Trim() == $"member@{Domain}");
                Check(identity.TryGetClaim("name", out var name) && name.Value == DisplayName);
            }
            if (logout)
            {
                string? sentState = null, returnedState = null;
                page.Request += (_, request) =>
                {
                    if (request.Url.Contains("/oauth2/v2.0/logout?"))
                        sentState = QueryHelpers.ParseQuery(new Uri(request.Url).Query)["state"].ToString();
                    if (request.Url.StartsWith(appOrigin + "/signout-callback-oidc?"))
                        returnedState = QueryHelpers.ParseQuery(new Uri(request.Url).Query)["state"].ToString();
                };
                await page.GotoAsync(appOrigin + "/logout");
                await page.WaitForURLAsync(appOrigin + "/signedout");
                Check(!string.IsNullOrEmpty(sentState) && returnedState == sentState);
                await page.GotoAsync(appOrigin + "/private");
                await page.Locator("#username").WaitForAsync();
                Check(page.Url.Contains("/oauth2/v2.0/authorize?"));
            }
        }
        finally { await application.StopAsync(); }
    }
}
#endif
