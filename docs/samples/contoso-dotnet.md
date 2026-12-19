# Contoso Expenses sample

Contoso Expenses is a small [ASP.NET Core](https://learn.microsoft.com/en-us/aspnet/core/) app for a fictional company. Use it to try two ways to sign in, compare the accounts the app sees, and sign out. The app uses [Microsoft.Identity.Web](https://learn.microsoft.com/en-us/entra/msal/dotnet/microsoft-identity-web/) with Azure Double's local [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/what-is-entra) authority. You don't need an Azure subscription or a work account. Azure Double is experimental and not for production use.

The [sample code](../../samples/contoso-dotnet) includes its own dev container. The [browser test](../../tests/acceptance/contoso-dotnet-sample/README.md) checks both sign-in choices.

## How the app signs a user in

The app uses the [authorization code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow). It sends the browser to `https://localhost:7402` to sign in. Azure Double returns the browser to the app's registered callback, `http://localhost:5000/signin-oidc`. The app redeems the code with its client secret and opens `/account`. The page shows the name, user name, and tenant from the ID token's `name`, `preferred_username`, and `tid` claims.

[appsettings.json](../../samples/contoso-dotnet/app/appsettings.json) sets `Authority` to the tenant's v2.0 issuer. Microsoft.Identity.Web reads the OpenID Connect metadata and signing keys from Azure Double. The sample's [launcher](../../samples/contoso-dotnet/launcher/src/launch.rs), `contoso-expenses-sample`, uses `azure-double certificate env` to point .NET at the installation root for this app. That setting doesn't affect your browser.

The launcher imports the [fictional tenant](../../samples/contoso-dotnet/azure-double/tenant.json), including both accounts, the app registration, the [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) service principal, and consent for `openid profile`. Each run generates a new test password and client secret. The launcher keeps them in the container's `contoso-expenses-sample` state directory under `XDG_STATE_HOME`, or `~/.local/state` by default.

## Run the sample in its dev container

The sample runs in a development container on [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/intro-azure-linux) 4 with the [.NET 10](https://learn.microsoft.com/en-us/dotnet/core/whats-new/dotnet-10/overview) SDK. Its image builds Azure Double and the launcher from the same checkout and restores the app's locked packages. The launcher restores the app only from those packages and never downloads one, so it needs no network access.

Use this route to check startup, not to sign in from a host browser. You need [Podman](https://podman.io/docs/installation), [Visual Studio Code](https://code.visualstudio.com/), and its [Dev Containers extension](https://code.visualstudio.com/docs/devcontainers/containers). Set `dev.containers.dockerPath` to `podman`.

1. Clone the repository with `git clone https://github.com/Azure/double.git`.

2. In Visual Studio Code, open the clone's `samples/contoso-dotnet` folder and run **Dev Containers: Reopen in Container** from the Command Palette. The first build compiles Azure Double and the launcher and restores the app's packages, which takes several minutes. To build from a crates.io mirror or a NuGet feed other than nuget.org, set `CARGO_REGISTRY_MIRROR` or `NUGET_SOURCE` in the environment that starts Visual Studio Code, as [the Containerfile](../../samples/contoso-dotnet/.devcontainer/Containerfile) describes.

3. In the dev container's terminal, run the sample:

   ```sh
   contoso-expenses-sample
   ```

   Leave the terminal open. The launcher prints a test password just above the two accounts. The excerpt omits that line and shortens the build and startup logs.

   ```console
   ==> Restoring the app's packages from the ones the image prepared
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

The launcher reports ready only when the Azure Double and app processes that it started are the ones listening on their ports, and they answer. If another program already uses one of the ports, 5000 or 7400 to 7405, it stops before starting anything and names the port. If a package the app needs isn't among the ones the image prepared, it stops, names the package, and asks you to rebuild the dev container instead of downloading it.

Port forwarding doesn't make a host browser accept the installation root. For a startup-only check, stop here and press Ctrl+C when finished.

## Run both sign-ins in an offline browser

1. Build the [sample and portal check images](../../tests/acceptance/contoso-dotnet-sample/README.md) from this checkout. The portal check image includes Azure Double with the [profile-scoped certificate command](../manage-installation-root.md), `azure-double certificate trust --browser-profile` with `--certificate`. The portal check recipe provides [Microsoft Edge](https://learn.microsoft.com/en-us/microsoft-edge/) in Azure Linux 4. Use rootless Podman to run the images; the run itself does not pull images or use the network.

2. The runner is a [cargo xtask task](../xtask.md#cargo-xtask-contoso-sample), so it needs the repository's Rust toolchain. From the repository root, list the local images. Replace `<portal check image>` with the portal check image name or ID from that list. Use the sample tag from the sample recipe:

   ```shell
   podman images
   cargo xtask contoso-sample --browser-image <portal check image> --sample-image localhost/contoso-dotnet-sample:test --output-directory "$HOME/contoso-acceptance"
   ```

3. The runner opts in to trust for a new Edge profile only. It puts the app and Edge in the same pod with only loopback, so `http://localhost:5000` and `https://localhost:7402` reach the same app and authority in both containers. After startup, the sample container runs `azure-double certificate export`. The browser container gets only the exported public certificate, read-only, and passes it to `azure-double certificate trust --browser-profile` with `--certificate`. It doesn't receive the signing key, installation state, or either home directory. If the export is missing or unusable, or the browser image doesn't support the required command, the run stops.

   Edge keeps certificate validation enabled. It must reject the certificate before opt-in and in a second profile, then allow both sign-ins in the opted-in profile. `All 19 checks passed.` means the sign-ins, sign-out and trust checks succeed, including rejection after `certificate untrust --browser-profile`. A certificate error during sign-in is a failure; don't bypass validation. The runner then starts the sample twice more, once with port 5000 busy and once without one of its prepared packages, and checks that each start stops with an error that names the cause.

The runner is headless. No window opens on the host. The illustrations below show the fictional account sequence it checks, not a separate host-browser setup.

## What the browser checks: sign in without a password

Open `http://localhost:5000`. Select **Sign in with your work account** (1). Despite the button's wording, use only the fictional accounts in this sample.

![The fictional Contoso Expenses home page with the work account sign-in button marked 1.](../images/contoso-expenses-open-app.png)

Select **Adele Vance** (2). Azure Double's [local sign-in page](../services/entra/README.md#local-sign-in) signs Adele in without asking for a password.

![The local account picker with the fictional Adele Vance account marked 2.](../images/contoso-expenses-pick-account.png)

Check Adele's name, `adele.vance@contoso.example`, and the tenant ID (3). Select **Sign out** (4). This ends both the app session and the sign-in session and takes you back to the home page. **Sign out** submits a form with an antiforgery token, so a link or another site can't sign you out.

![The fictional account details for Adele Vance marked 3 and the Sign out control marked 4.](../images/contoso-expenses-account-and-sign-out.png)

## What the browser checks: sign in with the test password

After signing out, the browser checks that opening `http://localhost:5000/account` redirects to **Pick an account** instead of showing Adele's account. In the same profile and session, return to the home page and select **Sign in with your work account** again. This time, select **Use a password** (5) before you choose an account.

![The fictional Contoso account picker with Use a password marked 5.](../images/contoso-expenses-sign-in-again.png)

On the next page, select **Alex Wilber** (6).

![The password sign-in account list with the fictional Alex Wilber account marked 6.](../images/contoso-expenses-choose-account.png)

The runner enters the test password that `contoso-expenses-sample` prints (7), then selects **Sign in** (8). Never enter a real password.

![The masked test password field marked 7 and Sign in marked 8 for the fictional Alex Wilber account.](../images/contoso-expenses-enter-password.png)

Compare the account details (9) with Adele's. The name changes to Alex Wilber and the user name to `alex.wilber@contoso.example`. The tenant ID stays the same because both users belong to Contoso.

![The account page with the fictional Alex Wilber account and Contoso tenant marked 9.](../images/contoso-expenses-employee-account.png)

## Stop the sample

The offline runner closes Edge, removes the profile opt-in, checks that the same profile rejects the certificate again, and discards the pod, profiles, and public certificate volume. Keep the receipts private because the sample log contains the fictional sign-in password for that run. If cleanup fails, the runner prints the commands to remove its own resources. For startup in Visual Studio Code, press Ctrl+C in the sample terminal to stop the app and Azure Double.
