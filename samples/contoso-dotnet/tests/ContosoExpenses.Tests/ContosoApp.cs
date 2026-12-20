using Microsoft.AspNetCore.Authentication.OpenIdConnect;
using Microsoft.AspNetCore.Hosting;
using Microsoft.AspNetCore.Mvc.Testing;
using Microsoft.AspNetCore.TestHost;
using Microsoft.Extensions.DependencyInjection;

namespace ContosoExpenses.Tests;

/// <summary>
/// The Contoso Expenses app, hosted in the test process with its own settings: the client secret
/// the test generated, and the Azure Double installation roots that the tests started as the only
/// certificates its HTTP clients trust. The sign-in authority and Microsoft Graph are the Azure Double that the test
/// started, at the addresses in <c>appsettings.json</c>.
/// </summary>
public sealed class ContosoApp(string clientSecret, string issuer) : WebApplicationFactory<Program>
{
    protected override void ConfigureWebHost(IWebHostBuilder builder)
    {
        builder.UseSetting("AzureAd:ClientCredentials:0:ClientSecret", clientSecret);
        // ConfigureTestServices runs after the app registers its own services, which a minimal-hosting
        // app does after the factory's ConfigureServices, so these settings are the last word.
        builder.ConfigureTestServices(services =>
        {
            // Every client made by IHttpClientFactory, including the ones that Microsoft.Identity.Web
            // and the app's Graph client use, trusts the roots.
            services.ConfigureHttpClientDefaults(clients =>
                clients.ConfigurePrimaryHttpMessageHandler(() => Trust.Handler()));
            // Configure, not PostConfigure: the OpenID Connect handler builds its backchannel from
            // this handler in its own post-configure step, which runs before any later one.
            services.Configure<OpenIdConnectOptions>(
                OpenIdConnectDefaults.AuthenticationScheme,
                options => options.BackchannelHttpHandler = Trust.Handler());
            // Microsoft.Identity.Web's issuer validator reads the authority's metadata through an
            // HTTP client of its own, which doesn't trust the root. The test pins the one issuer
            // the tenant's tokens carry, which is a stricter check than that validator's.
            services.PostConfigure<OpenIdConnectOptions>(
                OpenIdConnectDefaults.AuthenticationScheme,
                options =>
                {
                    options.TokenValidationParameters.IssuerValidator = null;
                    options.TokenValidationParameters.ValidateIssuer = true;
                    options.TokenValidationParameters.ValidIssuer = issuer;
                });
        });
    }

    /// <summary>
    /// A browser-like client: it keeps cookies and leaves each redirect to the test. The app is
    /// served at an <c>https</c> address, because ASP.NET marks the sign-in cookies Secure and a
    /// cookie jar sends those back only over <c>https</c>. The test host does no TLS.
    /// </summary>
    public HttpClient Browser() => CreateClient(new WebApplicationFactoryClientOptions
    {
        BaseAddress = new Uri(Address),
        AllowAutoRedirect = false,
        HandleCookies = true,
    });

    public const string Address = "https://localhost";

    /// <summary>
    /// Serves the app on a real port of this machine, which a browser can reach, in place of the
    /// in-memory test server. A browser keeps Secure cookies for <c>http://localhost</c>, so the
    /// address needs no certificate. The system picks the port, on the loopback address only, and
    /// the method returns it.
    /// </summary>
    public int Serve()
    {
        UseKestrel(options => options.Listen(System.Net.IPAddress.Loopback, 0));
        StartServer();
        var addresses = Services.GetRequiredService<Microsoft.AspNetCore.Hosting.Server.IServer>()
            .Features.Get<Microsoft.AspNetCore.Hosting.Server.Features.IServerAddressesFeature>()!;
        return new Uri(addresses.Addresses.First()).Port;
    }
}
