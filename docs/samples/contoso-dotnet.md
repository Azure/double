# Contoso Expenses sample

Contoso Expenses is a small [ASP.NET Core](https://learn.microsoft.com/en-us/aspnet/core/) app for a fictional company. Use it to try two ways to sign in, compare the accounts the app sees, and sign out. The app uses [Microsoft.Identity.Web](https://learn.microsoft.com/en-us/entra/msal/dotnet/microsoft-identity-web/) with Azure Double's local [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/what-is-entra) authority. You don't need an Azure subscription or a work account. Azure Double is experimental and not for production use.

The [sample code](../../samples/contoso-dotnet) includes its own dev container. The [browser test](../../tests/acceptance/contoso-dotnet-sample/README.md) checks both sign-in choices.

## How the app signs a user in

The app uses the [authorization code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow). It sends the browser to `https://localhost:7402` to sign in. Azure Double returns the browser to the app's registered callback, `http://localhost:5000/signin-oidc`. The app redeems the code with its client secret and opens `/account`. The page shows the name, user name, and tenant from the ID token's `name`, `preferred_username`, and `tid` claims.

The app has one backend call. Sign-in also asks for the Microsoft Graph permission `User.Read`, and `GET /api/groups` sends the user's access token to `GET /v1.0/me/memberOf` on the Graph listener at `https://localhost:7403`. It returns the names of the user's groups as a JSON array, in alphabetical order. Adele Vance belongs to Approvers and Employees, and Alex Wilber to Employees. A visitor who hasn't signed in is sent to the authority.

[appsettings.json](../../samples/contoso-dotnet/app/appsettings.json) sets `Authority` to the tenant's v2.0 issuer. Microsoft.Identity.Web reads the OpenID Connect metadata and signing keys from Azure Double. The sample's [launcher](../../samples/contoso-dotnet/launcher/src/launch.rs), `contoso-expenses-sample`, uses `azure-double certificate env` to point .NET at the installation root for this app. That setting doesn't affect your browser.

The launcher imports the [fictional tenant](../../samples/contoso-dotnet/azure-double/tenant.json), including both accounts, the app registration, the two groups, the [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) service principal, and consent for `openid profile User.Read`. Each run generates a new test password and client secret. The launcher keeps them in the container's `contoso-expenses-sample` state directory under `XDG_STATE_HOME`, or `~/.local/state` by default.

## Run the sample on your machine

`cargo xtask sample contoso-dotnet run` builds the sample's dev container image and starts the sample in it, so you can sign in from your own browser. It needs only [Podman](https://podman.io/docs/installation) and this repository's Rust toolchain. It builds the image natively for the machine that runs Podman, so it needs no emulation on x86-64 or Arm processors, and it doesn't need Visual Studio Code. It was run on macOS with an Arm processor. It uses no shell and no Unix-only command, and the Linux and Windows paths aren't verified. A Linux machine with SELinux enforcing, or a checkout that only its owner can read, can stop the container from reading the sample, because the task mounts the folder read-only without a relabel option. On macOS and Windows, start Podman's machine first with `podman machine init` and `podman machine start`.

1. Clone the repository with `git clone https://github.com/Azure/double.git`, and run this in its folder:

   ```sh
   cargo xtask sample contoso-dotnet run
   ```

   The first run compiles Azure Double and the launcher and restores the app's packages, which takes several minutes. Leave the terminal open. The launcher prints a test password just above the two accounts, and `Contoso Expenses is ready at http://localhost:5000` when the app is up.

2. In a second terminal, export Azure Double's installation root from the container to the current folder:

   ```sh
   podman exec contoso-dotnet-run azure-double certificate export --out /tmp/azure-double-root.pem
   podman cp contoso-dotnet-run:/tmp/azure-double-root.pem azure-double-root.pem
   ```

3. Import `azure-double-root.pem` as a trusted root certificate authority in your browser or your operating system's certificate manager. The sign-in page at `https://localhost:7402` uses a certificate that this root issued, and your browser rejects it until it trusts the root. The root's name constraints limit it to `localhost` and its subdomains, `127.0.0.0/8`, and `::1`, as [Manage the installation root](../manage-installation-root.md) describes, so it can't vouch for any other site. Podman removes the container when it stops, and its state with it, so every run makes a new root. Export and import the root again each time, and remove the old one.

4. Open `http://localhost:5000`, select **Sign in**, and sign in as Adele Vance or Alex Wilber, as [Run both sign-ins in an offline browser](#run-both-sign-ins-in-an-offline-browser) describes.

5. Press Ctrl+C in the first terminal. The launcher stops the app and Azure Double, and Podman removes the container. Remove the root from your trust store, because nothing can use it again.

On macOS, the AirPlay Receiver listens on port `5000` and answers `403 Forbidden` with a `Server: AirTunes` header, so a browser that opens `http://localhost:5000` can reach it instead of the sample. If you see that, turn AirPlay Receiver off in System Settings, under General and AirDrop & Handoff, and run the task again. This was seen on macOS 27 with Podman 6, and the menu names can differ between macOS versions. The sample's redirect URIs name port `5000`, so the task doesn't move it.

The container publishes only the app at port `5000` and the sign-in authority at port `7402`, each on `127.0.0.1` of your machine, so other machines can't reach them. The portal's management API, which has no authentication, isn't published. Inside the container, the launcher's other listeners are on all of the container's addresses, so another container on the same Podman network can reach them. Starting a second run replaces the first, because both use the container name `contoso-dotnet-run`. The task sets `CONTOSO_EXPENSES_BIND=0.0.0.0` in the container, which makes the launcher bind the app and Azure Double's other listeners to all of the container's addresses, so the published ports can reach them. The launcher binds loopback only when that variable is unset, as in the dev container route below. The task starts the sample from a copy of the sample's folder, so a change you make needs another run.

## Run the sample in its dev container

The sample runs in a development container on [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/intro-azure-linux) 4 with the [.NET 10](https://learn.microsoft.com/en-us/dotnet/core/whats-new/dotnet-10/overview) SDK. Its image builds Azure Double and the launcher from the same checkout and restores the app's locked packages. The launcher restores the app only from those packages and never downloads one, so it needs no network access.

Use this route to check startup in your editor, not to sign in from a host browser; [Run the sample on your machine](#run-the-sample-on-your-machine) does that. You need [Podman](https://podman.io/docs/installation), [Visual Studio Code](https://code.visualstudio.com/), and its [Dev Containers extension](https://code.visualstudio.com/docs/devcontainers/containers). Set `dev.containers.dockerPath` to `podman`.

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

Select **Adele Vance** (2). Azure Double's [local sign-in page](../services/entra/sign-in.md) signs Adele in without asking for a password.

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

## Run the tests

The [tests](../../samples/contoso-dotnet/tests/ContosoExpenses.Tests) use [MSTest](https://learn.microsoft.com/en-us/dotnet/core/testing/unit-testing-mstest-intro). Each one starts its own Azure Double, loads the sample's tenant with a new password and client secret, and signs in through the authority's sign-in page. Two sets of tests do that in different ways.

The HTTP tests sign in the way a browser does, with `HttpClient` and no browser, and run in seconds. They check both sign-in choices, a wrong password, the redirect of a visitor who hasn't signed in, sign-out with its antiforgery token, and the groups that `/api/groups` gets from Microsoft Graph.

The browser tests use [Playwright for .NET](https://playwright.dev/dotnet/) to drive Chromium through the real pages: the home page, the account picker, a password sign-in, the groups, and the sign-out checks. They serve the app on a port of the machine, as a browser needs.

The tests can start Azure Double in two ways, and run the same tests with each. A test class skips when its way isn't available, and the run fails when neither is:

| Azure Double | Set | Needs |
|---|---|---|
| A process | `AZURE_DOUBLE`, the path of an `azure-double` executable. The default is `azure-double` on the search path | An executable that runs on this machine, and nothing else |
| A container | `AZURE_DOUBLE_IMAGE`, the image to run, such as `localhost/azure-double:0.1.0-next.57`. `CONTAINER_ENGINE` names the engine, `podman` by default | The engine, and the image loaded in it, as [Run a release image](../container-image.md#run-a-release-image) describes |

The browser tests need Chromium and PowerShell (`pwsh`) for the one-time install, which Playwright puts in your user folder. A machine where Chromium or Playwright's driver can't run skips the browser tests and says why and how to install Chromium, and setting `CONTOSO_REQUIRE_BROWSER` to any value makes that a failure instead. The sample's dev container image has no browser, and its Azure Linux base lacks a library that Playwright's driver needs, so the browser tests skip there. Both ways use the ports `7400` to `7404`, so stop any other Azure Double first. With the [.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0), run this in the sample's folder:

```shell
dotnet build tests/ContosoExpenses.Tests
pwsh tests/ContosoExpenses.Tests/bin/Debug/net10.0/playwright.ps1 install chromium
dotnet test tests/ContosoExpenses.Tests
```

The browser keeps certificate validation on. The test reads the public key of the certificate that Azure Double's authority presents, after checking that it chains to the installation root of the Azure Double the test started, and passes only that key to Chromium with `--ignore-certificate-errors-spki-list`. A test checks that a browser started without the key rejects the certificate. These tests don't exercise `azure-double certificate trust --browser-profile`, which the [browser acceptance test](../../tests/acceptance/contoso-dotnet-sample/README.md) covers with Microsoft Edge.

### How the tests use Azure Double

A test needs the same few steps for any app that signs in against Azure Double, in a process or a container:

1. Start Azure Double with its sign-in authority and Microsoft Graph served over HTTPS, as the [Start Azure Double](../start-azure-double.md) guide describes. A process takes `--authority-origin https://localhost:7402 --graph-origin https://localhost:7403`, and the container image's default command already does. Wait until `http://127.0.0.1:7400/api/status` reports `ready`.
2. Load the tenant with `azure-double tenant import --document`. The process way passes a file in its own state folder, which works on Windows too, and the container way passes `/dev/stdin` with `podman exec --interactive`. The test fills in the tenant's `{{USER_PASSWORD}}` and `{{CLIENT_SECRET}}` and registers the redirect URI of the app it hosts.
3. Read the installation root with `azure-double certificate export`, and make every HTTP client of the test and the app trust that root and no other certificate. The app's HTTP clients, its OpenID Connect backchannel, and the test's own client use a handler that builds the certificate chain against the root. Some libraries keep the first client they build for the life of the process, and each Azure Double makes its own root, so the handler trusts every root the test run started.
4. Host the app in the test process with `WebApplicationFactory`, with its client secret set. ASP.NET marks the sign-in cookies `Secure`, which a cookie jar returns only over `https`, so the test host serves `https://localhost`. The factory does no TLS. Microsoft.Identity.Web's issuer validator builds an HTTP client that the handler can't reach, so the test sets the one issuer that the tenant's tokens carry.
5. Walk the redirects as a browser does. `GET /signin` redirects to the authority's authorize page, which answers with two forms: pick an account, or enter the test password. Post one of them, and post the form that comes back to the app's `/signin-oidc` callback.
6. For a browser, serve the app on a port the system picks, on the loopback address only, before importing the tenant, and register `http://localhost:<port>/signin-oidc` in it. Chromium accepts `Secure` cookies for `http://localhost`, so the app needs no certificate. Start Chromium with the pin of the authority's certificate, and drive the same pages with Playwright's locators and requests.

## Check the infrastructure

[samples/contoso-dotnet/infra/main.bicep](../../samples/contoso-dotnet/infra/main.bicep) is the Azure infrastructure of the sample as [Bicep](https://learn.microsoft.com/azure/azure-resource-manager/bicep/): a resource group, and in it, through [vault.bicep](../../samples/contoso-dotnet/infra/vault.bicep), the Key Vault that holds the app's sign-in client secret. The app reads its secret from configuration, so the file shows where the secret lives in Azure and nothing in the app uses the vault. The vault uses role-based access control, which Azure Double doesn't model, so a vault that it creates from this file refuses every secret request.

`cargo xtask sample contoso-dotnet infra` compiles the file with the Bicep CLI and checks that it declares only resource types and API versions that Azure Double's [Resource Manager](../services/arm/README.md) serves: resource groups at `2025-04-01`, `2024-11-01` or `2022-09-01`, and Key Vault vaults at `2026-05-15`. It needs no Podman.

Use Bicep CLI v0.50.24, the version the [samples workflow](../../.github/workflows/samples.yml) pins. The check fails on any compiler warning, so another version can fail it on this file. Download the file for your system from the [v0.50.24 release](https://github.com/Azure/bicep/releases/tag/v0.50.24), such as `bicep-linux-x64` or `bicep-win-x64.exe`, make it executable if your system needs that, and set `BICEP` to its path or put it on the `PATH` as `bicep`. With the Azure CLI, `az bicep install --version v0.50.24` installs it at `.azure/bin` in your home folder, which isn't on the `PATH`, so set `BICEP` to that file.

Azure Double serves no deployments at subscription scope, so `az deployment sub create` can't send this file to it. [#556](https://github.com/Azure/double/issues/556) tracks that, and the check keeps the file ready for it. It compares types and API versions, and doesn't check locations: Azure Double accepts `westus` and `westindia` for a resource group, and the file uses `westus`.

## Stop the sample

The offline runner closes Edge, removes the profile opt-in, checks that the same profile rejects the certificate again, and discards the pod, profiles, and public certificate volume. Keep the receipts private because the sample log contains the fictional sign-in password for that run. If cleanup fails, the runner prints the commands to remove its own resources. For startup in Visual Studio Code, press Ctrl+C in the sample terminal to stop the app and Azure Double.
