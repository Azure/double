#if WEB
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
    public static Task test_member_web_sign_in() => WebFlow(false);
    public static Task test_web_sign_out_callback() => WebFlow(true);

    internal static async Task WebFlow(bool logout)
    {
        const string appOrigin = "https://localhost:18582";
        Document["applications"]![0]!["web"]!["redirectUris"] = new JsonArray(
            appOrigin + "/signin-oidc", appOrigin + "/signout-callback-oidc");
        await Import();
        using var certificate = X509Certificate2.CreateFromPemFile(
            Environment.GetEnvironmentVariable("AUTHORITY_CERT")!,
            Environment.GetEnvironmentVariable("AUTHORITY_KEY")!);
        var builder = WebApplication.CreateBuilder();
        builder.Logging.ClearProviders();
        builder.WebHost.ConfigureKestrel(server => server.ListenLocalhost(18582, listener => listener.UseHttps(certificate)));
        string? identityToken = null, accessToken = null, nonce = null, challengeState = null, callbackState = null;
        builder.Services.AddAuthentication(OpenIdConnectDefaults.AuthenticationScheme)
            .AddMicrosoftIdentityWebApp(options =>
            {
                options.Instance = Origin + "/";
                options.TenantId = Tenant;
                options.ClientId = Client;
                options.ClientSecret = Secret;
                options.ResponseType = "code";
                options.ResponseMode = "form_post";
                options.UsePkce = true;
                options.Scope.Add(Scope);
                options.SaveTokens = true;
                options.Events.OnTokenResponseReceived = context =>
                {
                    identityToken = context.TokenEndpointResponse.IdToken;
                    accessToken = context.TokenEndpointResponse.AccessToken;
                    return Task.CompletedTask;
                };
            });
        builder.Services.AddAuthorization();
        await using var application = builder.Build();
        application.UseAuthentication();
        application.UseAuthorization();
        application.MapGet("/private", () => "Authenticated local session.").RequireAuthorization();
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
                    nonce = QueryHelpers.ParseQuery(new Uri(request.Url).Query)["nonce"].ToString();
                    challengeState = QueryHelpers.ParseQuery(new Uri(request.Url).Query)["state"].ToString();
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
            await Validate(accessToken!, Resource);
            Check(identity.GetClaim("oid").Value == User);
            Check(!identity.TryGetClaim("idp", out var idp) || idp.Value == identity.Issuer);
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
