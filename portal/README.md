# Local portal

This folder holds the source of the Azure Double portal. Its static pages and runtime-status view are embedded in the `azure-double` executable. The [portal page](../docs/portal.md) describes the user experience, and the [CLI guide](../docs/cli.md#start-the-portal) shows how to launch it.

## Themes

The portal follows the operating system's light or dark setting, as [Appearance](../docs/portal.md#appearance) describes, using the [Fluent 2](https://fluent2.microsoft.design/) design tokens from `@fluentui/tokens`: `webLightTheme` for light and `webDarkTheme` for dark.

The build writes every light token as a CSS custom property and repeats the tokens that change in a `prefers-color-scheme: dark` media query, so the page switches theme when the setting changes, without a reload or script. The pages declare `color-scheme: light dark`, so the browser draws scroll bars and the first paint in the same theme. A `forced-colors: active` media query adds the line under the top bar and the highlight color on the current page marker for contrast themes.

## Build and open the portal

The lockfile pins the [Fluent UI](https://github.com/microsoft/fluentui) web components and design tokens, the build tools, the browser test driver, and the AI-Scan check. The build bundles the link component locally. Opening the built files needs no package registry or CDN; live runtime status is available when the executable serves the portal.

1. From `portal`, run `npm ci --ignore-scripts --no-audit` using your configured package registry. npm installs the locked packages into `portal/node_modules` and exits with status 0.
2. Run `cargo xtask portal-assets` from the workspace root, or `npm run build` from `portal`. The build writes the pages, the bundled link script, the status script, the styles, and the notices to `portal/dist`. The repository tracks these outputs because `azure-double` embeds them at compile time. Rebuild and include `portal/dist` whenever the portal sources change.

   ```console
   $ npm run build

   > build
   > node build.mjs

   $ echo "exit $?"
   exit 0
   $ ls dist
   about.html
   directory.html
   directory.js
   faults.html
   faults.js
   index.html
   management.html
   management.js
   navigation.js
   notices.txt
   portal.js
   shell.css
   $ echo "exit $?"
   exit 0
   ```

   If the task can't start `node`, it exits with status 1. Install [Node.js](https://nodejs.org/) and make sure `node --version` works in the same terminal. The [development tasks page](../docs/xtask.md#cargo-xtask-portal-assets) shows the error.
3. Open `portal/dist/index.html` in a browser. The browser shows the **Overview** page; because no server is running, its status area explains how to start the portal for live status.

The `azure-double portal start` command serves these same files from the executable and provides the local status endpoint. The [CLI guide](../docs/cli.md#start-the-portal) describes its loopback address, readiness output, and shutdown behavior.

The portal uses `@fluentui/web-components` for link behavior and styling instead of maintaining its own implementation of the Fluent component. At build time, `esbuild` bundles the link and its imports into one local script without shipping the whole component library. The test driver, `playwright-core`, sends real keystrokes and reads the browser's accessibility tree without installing another browser. Neither build tool ships in the portal.

What installed providers add to the portal lives in [`extensions`](extensions), apart from the pages. `npm run build` also builds its host script and styles into `extensions/dist`, `npm run check:extensions-dist` checks that `extensions/dist` matches its sources, and `npm run test:extensions` runs its tests in a real browser. The [portal extension host design](../docs/design/portal-extension-host.md) describes the contract.

Each page that manages a service has its script in [`pages`](pages), such as `pages/directory.js`. The build bundles each one, with the shared request code in `pages/api.js`, into a single file of the same name in `dist`. `pages/api.js` sends every request with the method, path, headers, and body that the matching `azure-double` command sends, which [Portal actions and their commands](../docs/portal.md#portal-actions-and-their-commands) lists.

## Check accessibility with AI-Scan

[AI-Scan](https://github.com/microsoft/accessibility-insights-service/blob/main/packages/cli/README.md), the Accessibility Insights command line scanner, checks every portal page in each theme. Run `cargo xtask ai-scan` from the workspace root with `PORTAL_BROWSER` set to a Chromium-based browser, such as [Microsoft Edge](https://learn.microsoft.com/en-us/deployedge/microsoft-edge-supported-operating-systems). The task builds `azure-double`, starts `azure-double portal start` on a free loopback port, and runs [`ai-scan.mjs`](ai-scan.mjs), which scans the portal's root and each page in `dist` once per theme. The browser receives the switch that sets the operating system theme: none for light, `--force-dark-mode` for dark, and `--force-high-contrast` for forced colors. To scan a portal executable you already built, run `node ai-scan.mjs` from `portal` with `AZURE_DOUBLE` set to that executable.

The check writes `portal/ai-scan-report`, which Git ignores. Each theme has a folder with AI-Scan's HTML report in `index.html` and the per-page axe results in `key_value_stores/scan-results`, and a log of AI-Scan's output, such as `dark.log`. `summary.json` records the AI-Scan and axe-core versions and, for each theme and page, the failures and the rules that need manual review. The task prints one line per page and exits with status `1` when a page has a failure, a page can't be opened, or AI-Scan reports an error. AI-Scan itself exits with status `0` in those cases, so the check reads its result files instead of its exit status.

AI-Scan reports a rule as needing review when it can't decide the result automatically. For example, it can't determine the background behind a Fluent link's text, so it lists `color-contrast` for the navigation links. Measure those contrast ratios by hand. Keyboard use, focus order, and screen reader output also need the human review that [Beautiful, accessible interface](../docs/design/principles.md#p12-beautiful-accessible-interface) describes.

## Check the management pages

The management pages have their own browser tests in [`tests/management`](tests/management). Run them from `portal` with `PORTAL_BROWSER` set to a Chromium-based browser, `AZURE_DOUBLE` set to the `azure-double` executable, and `AZURE_DOUBLE_EXAMPLE` set to the `azure-double-example` executable, both built from the same commit:

```shell
npm run build
npm run test:management
```

Each test starts a real executable on free loopback ports and drives the built pages through the browser:

- **Management** builds a form from every declared operation. Changing an item on the page and then with the matching `azure-double` command gives the same result, and every request the page sends matches an operation and a command in the reference table.
- **Directory** imports the seed tenant, then edits its settings, users with passwords, a guest from another tenant, nested groups, groups that share a name, applications with redirect URIs and a certificate, and a service principal with an app role assignment and consent. Each change is sent as a resource in its published Microsoft Graph shape.
- **Faults** creates, changes, and deletes a Microsoft Graph throttling rule, and shows why a rule is refused.
- **Accessibility** presses Tab through every page in the light, dark, and high contrast themes and fails if a control can't be reached or its focus outline has less than 3:1 contrast with the color behind it. It runs axe after each change a page makes, and AI-Scan on pages that hold the seed tenant and a fault rule, writing its reports to `ai-scan-report/with-content`.

The suite runs one test file at a time and takes about ten minutes.

## Check the built pages

Run the following commands from the workspace root on an x86-64 machine with [Podman](https://podman.io/). Set npm's registry to your approved feed and `CARGO_REGISTRY` to the sparse index URL of your approved crate mirror, starting with `sparse+`, before provisioning. The [test image recipe](Containerfile.test) builds `azure-double` and `azure-double-example` with the pinned Rust toolchain from the checked-in `portal/dist`, verifies the browser package's signature and checksum, then installs the locked npm packages. Only provisioning needs network access.

```shell
rust=mcr.microsoft.com/devcontainers/rust:dev-1-bookworm@sha256:48ad73c5d45816d7869a6e69f7fbe5e282d60c6e6de28c0a27bd219f55e53cca
base=mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
image="localhost/portal-check:$(git rev-parse --short HEAD)-$$"
podman pull "$rust" "$base"
podman build --pull=never --ignorefile portal/test.containerignore -f portal/Containerfile.test --build-arg "NPM_REGISTRY=$(npm config get registry)" --build-arg "CARGO_REGISTRY=$CARGO_REGISTRY" -t "$image" .
podman run --rm --pull=never --network none --user dev "$image"
```

The last command builds the assets from their sources, then tests them and the AI-Scan check against the real portal, without host mounts or network access. The image's `azure-double` embeds the checked-in `portal/dist`, and a check fails when a file it serves differs from the fresh build, so a stale `portal/dist` fails the run. The browser runs inside the container because the checks use Chromium's accessibility protocol. Each browser test starts `azure-double portal start` and visits each built page beneath a forwarded prefix on an ephemeral loopback port. A request outside that prefix fails the check. Most tests run once per theme, with the browser reading the theme from its operating system switches rather than from emulation. They press Tab through each page, then Enter on **Skip to content**, and fail if any focus outline has less than 3:1 contrast with the color behind it. Another check delays the link script by 300 ms and confirms **About** opens when clicked as soon as it appears. A separate offline check opens `index.html` directly from disk, follows **About**, and checks the heading and test-double notice. The image records its installed RPMs in `/opt/portal-rpms.txt`. To keep the AI-Scan reports, run the container with `--name` instead of `--rm`, then copy them out with `podman cp <name>:/home/dev/portal/ai-scan-report .` and remove the container. Use the same image for other local browser checks, then remove it with `podman rmi "$image"`.

After the built pages' tests, the same command runs the [management pages' tests](#check-the-management-pages) against the image's `azure-double` and `azure-double-example`. A passing run prints `ℹ pass 29` for the built pages, then ends with this summary:

```console
...
ℹ tests 43
ℹ suites 0
ℹ pass 43
ℹ fail 0
ℹ cancelled 0
ℹ skipped 0
ℹ todo 0
ℹ duration_ms 600335.801592
```
