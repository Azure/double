# Contoso Expenses sample test

This test runs the [Contoso Expenses sample](../../../samples/contoso-dotnet) the way its [walkthrough](../../../docs/samples/contoso-dotnet.md) does: the sample's dev container image runs the sample's one command, `contoso-expenses-sample`. In one [Microsoft Edge](https://learn.microsoft.com/en-us/microsoft-edge/) session, the test signs in as the approver from the account picker, then signs out and checks that opening the account page redirects to sign-in. It returns to the home page and signs in as the employee with **Use a password**, selects the account row, and enters the password the launcher printed. The test checks the name, user name, and tenant from each user's ID token. Then it checks that startup stops with a clear error in two cases: it starts the sample in a fresh pod where another program already answers on port 5000, and in another fresh pod after removing the prepared `Microsoft.Identity.Web` package from the image's NuGet packages. The first must stop before starting anything, with an error that names the port, instead of reporting ready. The second must stop with an error that names the package and asks for an image rebuild, without trying to reach a package source.

The browser runs in the portal check image, the [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/intro-azure-linux) image that [portal/Containerfile.test](../../../portal/Containerfile.test) builds with the portal's locked `playwright-core` and a checksum-verified Microsoft Edge. Build it once as the [portal README](../../../portal/README.md#check-the-built-pages) describes. Then build the sample's image from the repository root with the sample's [Containerfile](../../../samples/contoso-dotnet/.devcontainer/Containerfile), which compiles Azure Double from the checkout and takes several minutes:

```sh
podman build --file samples/contoso-dotnet/.devcontainer/Containerfile --tag localhost/contoso-dotnet-sample:test .
```

To download crates through a crates.io mirror or packages from a NuGet feed other than nuget.org, add `--build-arg CARGO_REGISTRY_MIRROR=<sparse index URL>` or `--build-arg NUGET_SOURCE=<NuGet v3 feed URL>`, as the Containerfile describes. Run the test from the repository root with both images' names. [cargo xtask contoso-sample](../../../docs/xtask.md#cargo-xtask-contoso-sample) is the runner:

```sh
cargo xtask contoso-sample --browser-image "$image" --sample-image localhost/contoso-dotnet-sample:test
```

The test doesn't build or pull either image. The pod has no network access, so neither container downloads anything. `--output-directory` selects a parent for a fresh `contoso-dotnet-sample-<run ID>` child on every invocation. It defaults to the system temporary directory. A relative path is resolved against the current directory before it is mounted, because Podman reads a relative volume source as a volume name. The `Results:` line names the child's `receipts` directory. Only that directory is mounted for writing; both workloads keep their existing non-root users under default rootless Podman mappings. On Unix the run child is accessible only to its owner on the host, with a writable bind directory nested inside it. On Windows choose an output parent with private ACLs and a Podman share writable to non-root container users. The test doesn't change permissions or ownership on the supplied parent. Keep results private: the sample log contains the run's fictional sign-in password.

The runner's unit tests in [xtask/src/contoso_sample.rs](../../../xtask/src/contoso_sample.rs) need no images, and `cargo xtask ci` runs them with a stand-in for Podman. The isolation test, `runs_sharing_a_parent_read_only_their_own_readiness_and_exit_files`, supplies stale readiness and exit receipts in the parent and has the stand-in report an early sample exit in two runs. The runner must report each early exit, use distinct result directories, and leave the stale receipts untouched. Other tests check that a relative `--output-directory` reaches Podman as an absolute path and that a failed browser check with unconfirmed cleanup exits with status 2 and both reasons. The [launcher's tests](../../../samples/contoso-dotnet/launcher/src/launch.rs) check its busy-port check, its readiness test that only the process it started counts as listening, and its missing-package message.

The runner checks `app-exit` for an early stop while it waits for the sample to become ready. After startup, the browser result comes from `browser-exit`, even if `podman run` reports a different status. The app can still be running when the browser finishes, so a successful run doesn't require `app-exit`. The startup checks write `busy-port.log` and `busy-port-exit`, and `missing-package.log` and `missing-package-exit`.

The task exits with one of three statuses:

- 0 when all 16 browser checks and both startup checks pass, and Podman confirms that the run's pods and volume are gone.
- 1 (`FAIL`) when the sample is missing, stops early, isn't ready within 10 minutes, prints no test password, fails a browser check, or doesn't stop with a clear error in a startup check, and Podman confirms the cleanup.
- 2 (`ERROR`) when the task can't verify the result, for example when an image is missing, the browser records no exit status, or Podman doesn't confirm that the run's pods and volume are gone. When a check also failed, the `ERROR` line gives both the failure and the cleanup problem.

Cleanup removes only this run's pods and volume and prints the command to remove any that Podman doesn't confirm are gone.

Before attempting sign-in, `browser/checks.mjs` opens `https://localhost:7402` in Edge with certificate validation enabled, so the test always opts a disposable Edge profile in to the sample's root with the [certificate command](../../../docs/manage-installation-root.md) `azure-double certificate trust --browser-profile <profile> --certificate <public root>`. The portal check image built from this checkout includes that command. The sample container exports only the public root certificate; the browser container mounts that export read-only and never mounts the sample's installation state. The runner stops if the export fails, the public file is missing, empty or unusable, or the required command is unavailable. It checks that Edge rejects the root before opting in, in a different profile, and after removing the opt-in. The browser sandbox stays enabled. The test removes its private profiles, public certificate volume and pod. A certificate error during sign-in is a failure, not a reason to disable validation. This test starts Podman directly and runs Edge headless; it doesn't verify Visual Studio Code port forwarding or a host browser.

| Path | Contents |
|---|---|
| [xtask/src/contoso_sample.rs](../../../xtask/src/contoso_sample.rs) | Starts each pod with no network access, runs `contoso-expenses-sample` in the sample container, runs the browser checks in the portal check image, and runs the two startup checks |
| [browser/checks.mjs](browser/checks.mjs) | The [Playwright](https://playwright.dev/) script that signs each user in and checks the account page and sign-out |
| [samples/contoso-dotnet/launcher](../../../samples/contoso-dotnet/launcher) | The sample's launcher, which the sample image builds and the startup checks exercise |
