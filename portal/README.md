# Local portal

This folder holds the source of the Azure Double portal. Its static pages and runtime-status view are embedded in the `azure-double` executable. The [portal page](../docs/portal.md) describes the user experience, and the [CLI guide](../docs/cli.md#start-the-portal) shows how to launch it.

## Build and open the portal

The lockfile pins the [Fluent UI](https://github.com/microsoft/fluentui) web components and design tokens, the build tools, Playwright, and the axe-core accessibility engine. The build bundles the link and switch components locally. Opening the built files needs no package registry or CDN; live runtime status is available when the executable serves the portal.

1. From the workspace root, run `bash xtask/ci/prepare.sh portal`. It installs the locked packages into `portal/node_modules` from the public npm registry and exits with status 0. To restore from another registry, such as a mirror, set `NPM_REGISTRY` to its URL first; npm's own registry setting doesn't apply. CI, the release workflow, and the test image below restore through the same step.
2. Run `cargo xtask portal-assets` from the workspace root, or `npm run build` from `portal`. The build writes the pages, the bundled link script, the status script, the styles, and the notices to `portal/dist`. The repository tracks these outputs because `azure-double` embeds them at compile time. Rebuild and include `portal/dist` whenever the portal sources change.

   ```console
   $ npm run build

   > build
   > node build.mjs

   $ echo "exit $?"
   exit 0
   $ ls dist
   about.html
   all-services.html
   all-services.js
   devops.html
   devops.js
   directory.html
   directory.js
   faults.html
   faults.js
   flags.html
   flags.js
   index.html
   management.html
   management.js
   navigation.js
   notices.txt
   portal.js
   search.js
   services.html
   services.js
   shell.css
   $ echo "exit $?"
   exit 0
   ```

   If the task can't start `node`, it exits with status 1. Install [Node.js](https://nodejs.org/) and make sure `node --version` works in the same terminal. If `portal/node_modules` is missing instead, it exits with status 1 naming `portal/node_modules` and telling you to run step 1 (`bash xtask/ci/prepare.sh portal`). The [development tasks page](../docs/xtask.md#cargo-xtask-portal-assets) shows the error.

   `cargo xtask portal-assets --check` snapshots `portal/dist`, rebuilds it, compares the two, and restores the snapshot afterward so `portal/dist` is left exactly as it found it either way. The comparison is byte-for-byte, so even a line-ending-only difference (for example a tool that reintroduces CRLF on a Windows checkout) counts as stale. It fails and names every file that differs when `portal/dist` doesn't match what the sources build right now, which is how `cargo xtask ci` catches a commit that changed `portal` sources without rebuilding `portal/dist`. When `portal/dist` is stale, run `cargo xtask portal-assets` and commit the result. When `portal/dist` is current, `--check` also checks the built [extension files](extensions), which `npm run build` in `portal` updates. The [development tasks page](../docs/xtask.md#cargo-xtask-portal-assets) has the full behavior.
3. Open `portal/dist/index.html` in a browser. The browser shows the **Overview** page; because no server is running, its status area explains how to start the portal for live status.

The `azure-double portal start` command serves these same files from the executable and provides the local status endpoint. The [CLI guide](../docs/cli.md#start-the-portal) describes its loopback address, readiness output, and shutdown behavior.

The portal uses `@fluentui/web-components` for link and switch behavior and styling instead of maintaining its own implementation of the Fluent components. At build time, `esbuild` bundles the link, the switch, and their imports into one local script, `navigation.js`, without shipping the whole component library. The test driver, `playwright-core`, sends real keystrokes and reads the browser's accessibility tree without installing another browser. Neither build tool ships in the portal.

Every browser check and screenshot script starts its browser through [`browser.mjs`](browser.mjs). It starts the executable that `PORTAL_BROWSER` names, or, when `PORTAL_BROWSER` is unset, Microsoft Edge from its standard install location. The portal check image sets `PORTAL_BROWSER` to the Edge build that [`Containerfile.test`](Containerfile.test) pins. [`cargo xtask screenshots`](../docs/xtask.md#cargo-xtask-screenshots) runs the screenshot scripts, and [`screenshots`](screenshots) records each documentation picture in its own file.

What installed providers add to the portal lives in [`extensions`](extensions), apart from the pages. `cargo xtask portal-assets` builds only `portal/dist` and leaves extension files untouched, and its `--check` checks both. `npm run build` also builds the host into `extensions/dist` and provider modules into `extensions/modules`. `npm run check:extensions-dist` checks both sets of extension files and `npm run test:extensions` runs the extension tests in a real browser. The [portal extension host design](../docs/design/portal-extension-host.md) describes the contract.

Each page that manages a service has its script in [`pages`](pages), such as `pages/directory.js`. The build bundles each one, with the shared request code in `pages/api.js`, into a single file of the same name in `dist`. `pages/api.js` sends every request with the method, path, headers, and body that the matching `azure-double` command sends, which [Portal actions and their commands](../docs/portal.md#portal-actions-and-their-commands) lists.

A protocol that runs in the browser has its implementation in [`protocols`](protocols), one module each, which a page imports and the build bundles into that page's script. [`protocols/xdm.js`](protocols/xdm.js) implements XDM, the Azure DevOps extension SDK's `window.postMessage` protocol between an extension's frame and the page that hosts it, for `pages/devops.js`.

## Check accessibility

The [development tasks page](../docs/xtask.md#cargo-xtask-ai-scan) describes `cargo xtask ai-scan`, its prerequisites, and its exit status. To scan a portal executable you already built, run `node ai-scan.mjs` from `portal` with `AZURE_DOUBLE` set to that executable.

The check uses Playwright to open the portal root and every built HTML page in Microsoft Edge at 1920 × 1080 in each operating system theme. It follows same-origin links to these pages, including query URLs that open Directory editors. It passes the [Accessibility Insights for Web automated rule IDs](axe-config.mjs) to axe-core and includes same-origin frames.

The check writes `portal/ai-scan-report`, which Git ignores. `summary.json` records the axe-core version, scanner errors, and each page's violations and items needing manual review. The per-theme JSON files, such as `dark.json`, hold the full axe results or load errors for each page.

axe-core reports a rule as needing review when it can't decide the result automatically. For example, if it can't determine the background behind a Fluent link's text, it lists `color-contrast` for the navigation links. Measure those contrast ratios by hand. Also review keyboard use, focus order, and screen reader output manually.

## Check the management pages

The management pages have their own browser tests in [`tests/management`](tests/management). Run them from `portal` with `AZURE_DOUBLE` set to the `azure-double` executable, and `AZURE_DOUBLE_EXAMPLE` set to the `azure-double-example-with-faults` executable, both built from the same commit. The Management checks use the example's item, monitor, and fault operations. The Faults page checks use the full executable and its service listeners:

```shell
npm run build
npm run test:management
```

The test of the DevOps demo recorder also needs [FFmpeg](https://ffmpeg.org/) on `PATH` and `REQUEST_REVIEW_VSIX` set to a copy of the [Request Review 0.1.1 release package](https://github.com/dblock/ado-request-review/releases/tag/v0.1.1), and fails without them. The portal check image has both.

Each test starts a real executable on free loopback ports and drives the built pages through the browser:

- **Management** builds a form from every declared operation. Changing an item on the page and then with the matching `azure-double` command gives the same result, and every request the page sends matches an operation and a command in the reference table.
- **Directory** imports the seed tenant, then edits its settings, users with passwords, a guest from another tenant, nested groups, groups that share a name, applications with redirect URIs and a certificate, and a service principal with an app role assignment and consent. Each change is sent as a resource in its published Microsoft Graph shape. With a stored group that holds an integer outside the safe range, it lists and changes the other resources, offers no editor for that group, refuses Delete tenant, and leaves the group unchanged.
- **Faults** creates, changes, and deletes a Microsoft Graph throttling rule, sets a rule that delays Resource Manager requests, and shows why a rule is refused. With a stored rule that holds an integer outside the safe range, it changes another rule, refuses to edit that one, and leaves it unchanged.
- **Feature flags** checks that the table matches what the API lists, reads each switch's and Refresh's description when it has focus, and uses Tab and Space to turn `test` on and off and read it back through the CLI. It holds responses to check that writes and Refresh do not overlap, and checks that after a failed readback only a successful Refresh clears the refusal and enables editing.
- **Azure DevOps** opens a local pull request, installs the [synthetic VSIX](../docs/services/azure-devops/evidence.md#verify-the-browser-workflow), and checks that its tab runs before and after a reload.
- **Accessibility** presses Tab through every page in the light, dark, and high contrast themes and fails if a control can't be reached or its focus outline has less than 3:1 contrast with the color behind it. It runs axe after each change a page makes, and the accessibility scanner also checks pages that hold the seed tenant and a fault rule, writing its reports to `ai-scan-report/with-content`.

Every portal test and script, including the accessibility check and the screenshot script, starts its server through [`supervisor.mjs`](supervisor.mjs). It waits up to 30 seconds for the server's readiness line, and stops the server and waits for it to exit when the caller ends, including when the start fails.

The suite runs one test file at a time and takes about ten minutes.

## Check the built pages

Run the following Bash commands from the workspace root on an x86-64 machine with [Podman](https://podman.io/). The image restores the npm packages from the public npm registry; to use another registry, set `NPM_REGISTRY` to its URL. If you use a crate mirror, set `CARGO_REGISTRY_MIRROR` to its `sparse+` URL. The [test image recipe](Containerfile.test) builds `azure-double` and `azure-double-example-with-faults` from the checked-in `portal/dist` in the [Azure Linux development image](../.devcontainer/Containerfile), verifies the browser package's signature and checksum, and installs the locked npm packages. The development image takes the base image and the Rust toolchain as build arguments with no default. The test image takes only the base image, for its final stage, and builds in the development image, which has the toolchain. [xtask/ci/build-args.sh](../xtask/ci/build-args.sh) prints both from [xtask/ci/azure-linux-image](../xtask/ci/azure-linux-image) and [rust-toolchain.toml](../rust-toolchain.toml); the commands pass its output to both builds, so run them in Bash. Only provisioning needs network access.

```bash
toolchain="localhost/double-portal-toolchain:$$"
image="localhost/portal-check:$(git rev-parse --short HEAD)-$$"
podman pull "$(cat xtask/ci/azure-linux-image)"
podman build --pull=never --build-arg-file <(sh xtask/ci/build-args.sh) -f .devcontainer/Containerfile \
  --build-arg "CARGO_REGISTRY_MIRROR=${CARGO_REGISTRY_MIRROR:-}" -t "$toolchain" .devcontainer
podman build --pull=never --ignorefile portal/test.containerignore -f portal/Containerfile.test \
  --build-arg-file <(sh xtask/ci/build-args.sh) \
  --build-arg "RUST_IMAGE=$toolchain" --build-arg "NPM_REGISTRY=${NPM_REGISTRY:-}" -t "$image" .
podman run --rm --pull=never --network none --user dev "$image"
```

The last command first checks the generated extension host and modules without rewriting them. It then rebuilds the assets and runs the portal, management, and extension suites without host mounts or network access. The image's `azure-double` embeds the checked-in `portal/dist`, and a check fails when a file it serves differs from the fresh build, so a stale `portal/dist` fails the run. The browser runs inside the container because the checks use Chromium's accessibility protocol. The navigation tests start `azure-double portal start` and visit each built page beneath a forwarded prefix on an ephemeral loopback port. A request outside that prefix fails the check. Most tests run once per theme, with the browser reading the theme from its operating system switches rather than from emulation. They press Tab through each page, then Enter on **Skip to content**, and fail if any focus outline has less than 3:1 contrast with the color behind it. Another check delays the link script by 300 ms and confirms **About** opens when clicked as soon as it appears. A separate offline check opens `index.html` directly from disk, follows **About**, and checks the heading and test-double notice. The extension suite checks the host and catalog with sample extensions in the browser, and the example provider's header action in the portal that the example executable serves. The image records its installed RPMs in `/opt/portal-rpms.txt`. To keep the accessibility reports, run the container with `--name` instead of `--rm`, then copy them out with `podman cp <name>:/home/dev/portal/ai-scan-report .` and remove the container. Use the same image for other local browser checks, then remove it with `podman rmi "$image"`. The CI workflow runs the same commands with [xtask/ci/portal-check.sh](../xtask/ci/portal-check.sh), as four groups, each in a container of its own, so the suites run side by side. The management suite is two of the groups: its accessibility file, and every other file.

The navigation checks wait for the live runtime response before stopping the portal.

The test runner reports failures and skips separately; a clean run has neither.

The same command then runs the [management page checks](#check-the-management-pages).
