# Contoso Expenses sample

Contoso Expenses is a small [ASP.NET Core](https://learn.microsoft.com/en-us/aspnet/core/) web app for a fictional company. It signs a user in through Azure Double's [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/what-is-entra) sign-in authority with [Microsoft.Identity.Web](https://learn.microsoft.com/en-us/entra/msal/dotnet/microsoft-identity-web/), shows the signed-in account, and signs the user out. Azure Double is experimental and not for production use.

In the sample's dev container, one command, run in this folder, starts Azure Double, loads the fictional tenant, and starts the app at `http://localhost:5000`:

```bash
contoso-expenses-sample
```

The dev container image builds that command from [launcher](launcher) and prepares the app's locked packages, so it runs without network access. [The sample's page](../../docs/samples/contoso-dotnet.md) starts the app in the dev container from a clean clone, runs both sign-ins separately in an offline browser, and describes how the app signs users in.
