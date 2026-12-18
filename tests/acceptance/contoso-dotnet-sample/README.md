# Contoso Expenses sample test

This test runs the [Contoso Expenses sample](../../../samples/contoso-dotnet) the way its [walkthrough](../../../docs/samples/contoso-dotnet.md) does: the sample's dev container image runs the sample's one command, `./run.sh`. [Microsoft Edge](https://learn.microsoft.com/en-us/microsoft-edge/) then signs in through Azure Double's sign-in page as two of the sample's fictional users: the approver by selecting her account in the page's account picker, and the employee by selecting **Use a password**, then the account, and entering the password that `run.sh` printed. For each user, the test checks that the account page shows the user's name, user name, and tenant from the ID token. It also checks that signing out ends the session, so the account page asks the approver to sign in again.

The browser runs in the portal check image, the [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/intro-azure-linux) image that [portal/Containerfile.test](../../../portal/Containerfile.test) builds with the portal's locked `playwright-core` and a checksum-verified Microsoft Edge. Build it once as the [portal README](../../../portal/README.md#check-the-built-pages) describes. Then build the sample's image from the repository root with the sample's [Containerfile](../../../samples/contoso-dotnet/.devcontainer/Containerfile), which compiles Azure Double from the checkout and takes several minutes:

```sh
podman build --file samples/contoso-dotnet/.devcontainer/Containerfile --tag localhost/contoso-dotnet-sample:test .
```

To download crates through a crates.io mirror or packages from a NuGet feed other than nuget.org, add `--build-arg CARGO_REGISTRY_MIRROR=<sparse index URL>` or `--build-arg NUGET_SOURCE=<NuGet v3 feed URL>`, as the Containerfile describes. Run the test from the repository root with both images' names:

```sh
pwsh tests/acceptance/contoso-dotnet-sample/run.ps1 -BrowserImage "$image" -SampleImage localhost/contoso-dotnet-sample:test
```

The test doesn't build or pull either image. The pod has no network access, so neither container downloads anything. Use `-OutputDirectory` to choose where to save the logs. By default, the test creates a folder under the system temporary directory.

The script checks `app-exit` for an early stop while it waits for the sample to become ready. After startup, the result comes from `browser-exit`, even if `podman run` reports a different status. The app can still be running when the browser finishes, so a successful run doesn't require `app-exit`.

The script exits with status 0 when all 16 checks pass and Podman confirms that the test's pod is gone. Status 1 (`FAIL`) means the sample is missing, stops early, isn't ready within 10 minutes, prints no test password, or fails a browser check. Status 2 (`ERROR`) means the script can't verify the result, for example when an image is missing or the browser records no exit status. Cleanup removes only this run's pod and reports an `ERROR` if Podman doesn't confirm removal.

`run.ps1` saves the installation root that `azure-double certificate export` prints in the sample container as `installation-root.pem` in the output directory. Before Edge starts, `browser/checks.mjs` connects to the sign-in origin, `https://localhost:7402`, from Node with that file as the only trusted root, and stops unless the certificate verifies. It then launches Edge headless and passes `--ignore-certificate-errors-spki-list` with one key: the base64 SHA-256 hash of the DER-encoded public key (SubjectPublicKeyInfo) in the certificate that the sign-in origin presented. Its `trust:` line prints that argument.

| Path | Contents |
|---|---|
| [run.ps1](run.ps1) | Starts the pod with no network access, runs `./run.sh` in the sample container, and runs the browser checks in the portal check image |
| [browser/checks.mjs](browser/checks.mjs) | The [Playwright](https://playwright.dev/) script that signs each user in and checks the account page and sign-out |
