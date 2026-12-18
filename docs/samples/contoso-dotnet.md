# Contoso Expenses sample

Contoso Expenses is a small [ASP.NET Core](https://learn.microsoft.com/en-us/aspnet/core/) app for a fictional company. Use it to try two ways to sign in, compare the accounts the app sees, and sign out. The app uses [Microsoft.Identity.Web](https://learn.microsoft.com/en-us/entra/msal/dotnet/microsoft-identity-web/) with Azure Double's local [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/what-is-entra) authority. You don't need an Azure subscription or a work account. Azure Double is experimental and not for production use.

The [sample code](../../samples/contoso-dotnet) includes its own dev container. The [browser test](../../tests/acceptance/contoso-dotnet-sample/README.md) checks both sign-in choices.

## How the app signs a user in

The app uses the [authorization code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow). It sends the browser to `https://localhost:7402` to sign in. Azure Double returns the browser to the app's registered callback, `http://localhost:5000/signin-oidc`. The app redeems the code with its client secret and opens `/account`. The page shows the name, user name, and tenant from the ID token's `name`, `preferred_username`, and `tid` claims.

[appsettings.json](../../samples/contoso-dotnet/app/appsettings.json) sets `Authority` to the tenant's v2.0 issuer. Microsoft.Identity.Web reads the OpenID Connect metadata and signing keys from Azure Double. The [startup script](../../samples/contoso-dotnet/run.sh) uses `azure-double certificate env` to point .NET at the installation root for this app. That setting doesn't affect your browser.

The script imports the [fictional tenant](../../samples/contoso-dotnet/azure-double/tenant.json), including both accounts, the app registration, the [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) service principal, and consent for `openid profile`. Each run generates a new test password and client secret. The script keeps them in the container's `contoso-expenses-sample` state directory under `XDG_STATE_HOME`, or `~/.local/state` by default.

## Run the sample in its dev container

The sample runs in a development container on [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/intro-azure-linux) 4 with the [.NET 10](https://learn.microsoft.com/en-us/dotnet/core/whats-new/dotnet-10/overview) SDK. Its image builds Azure Double from the same checkout and restores the app's locked packages, so `run.sh` needs no network access.

You need [Podman](https://podman.io/docs/installation), [Visual Studio Code](https://code.visualstudio.com/), and its [Dev Containers extension](https://code.visualstudio.com/docs/devcontainers/containers). Set `dev.containers.dockerPath` to `podman`. Keep ports 5000 and 7402 free on your machine. The browser needs both the app and the sign-in page at their registered addresses.

1. Clone the repository with `git clone https://github.com/Azure/double.git`.

2. In Visual Studio Code, open the clone's `samples/contoso-dotnet` folder and run **Dev Containers: Reopen in Container** from the Command Palette. The first build compiles Azure Double and restores the app's packages, which takes several minutes. To build from a crates.io mirror or a NuGet feed other than nuget.org, set `CARGO_REGISTRY_MIRROR` or `NUGET_SOURCE` in the environment that starts Visual Studio Code, as [the Containerfile](../../samples/contoso-dotnet/.devcontainer/Containerfile) describes.

3. In the dev container's terminal, run the sample:

   ```sh
   ./run.sh
   ```

   Leave the terminal open. The script prints a test password just above the two accounts. The excerpt omits that line and shortens the build and startup logs.

   ```console
   ==> Building the app
   ...
   ==> Loading the fictional Contoso tenant from azure-double/tenant.json
   ==> Starting Contoso Expenses
   ...
     adele.vance@contoso.example  Adele Vance
     alex.wilber@contoso.example  Alex Wilber
   Contoso Expenses is ready at http://localhost:5000
   Press Ctrl+C to stop the app and Azure Double.
   ```

4. In the **Ports** view, check that Visual Studio Code forwards 5000 and 7402 to the same port numbers on your machine. If either number differs, free the original port and forward it again.

5. Before signing in, use a fresh test browser profile in an isolated environment where the browser can trust **this installation's** root through the shipped [`azure-double certificate` command](../manage-installation-root.md). Run the opt-in where the browser runs, not in a different terminal or container. `certificate env` is only suitable for a client that reads its settings; those settings don't establish trust in Edge. `certificate trust` is supported only in an Azure Linux 4 container with access to that installation and the permissions described in the certificate guide. Don't change host trust or continue through a certificate warning.

   Port forwarding doesn't supply browser trust. This guide doesn't have a verified host-browser setup for this step. If you don't have an isolated browser environment that can use the certificate command for the same installation, stop here; you can verify startup but not the sign-in walkthrough.

## Sign in without a password

Open `http://localhost:5000`. Select **Sign in with your work account** (1). Despite the button's wording, use only the fictional accounts in this sample.

![The fictional Contoso Expenses home page with the work account sign-in button marked 1.](../images/contoso-expenses-open-app.png)

Select **Adele Vance** (2). Azure Double's [local sign-in page](../services/entra/README.md#local-sign-in) signs Adele in without asking for a password.

![The local account picker with the fictional Adele Vance account marked 2.](../images/contoso-expenses-pick-account.png)

Check Adele's name, `adele.vance@contoso.example`, and the tenant ID (3). Select **Sign out** (4). This ends both the app session and the sign-in session and takes you back to the home page.

![The fictional account details for Adele Vance marked 3 and the Sign out control marked 4.](../images/contoso-expenses-account-and-sign-out.png)

## Sign in with the test password

Select **Sign in with your work account** again. This time, select **Use a password** (5) before you choose an account.

![The fictional Contoso account picker with Use a password marked 5.](../images/contoso-expenses-sign-in-again.png)

On the next page, select **Alex Wilber** (6).

![The password sign-in account list with the fictional Alex Wilber account marked 6.](../images/contoso-expenses-choose-account.png)

Find the test password just above the account list in the first terminal. Enter it in the password field (7), then select **Sign in** (8). Never enter a real password.

![The masked test password field marked 7 and Sign in marked 8 for the fictional Alex Wilber account.](../images/contoso-expenses-enter-password.png)

Compare the account details (9) with Adele's. The name changes to Alex Wilber and the user name to `alex.wilber@contoso.example`. The tenant ID stays the same because both users belong to Contoso.

![The account page with the fictional Alex Wilber account and Contoso tenant marked 9.](../images/contoso-expenses-employee-account.png)

## Stop the sample

Sign out, then press Ctrl+C in the first terminal to stop the app and Azure Double. Close the test browser. If you opted in with `certificate trust`, follow the command's undo instruction in the same disposable container, or remove that container. If you could not establish browser trust, stop the sample with Ctrl+C without signing in.
