# Local portal

This folder holds the source of the Azure Double portal, a set of static pages that identify the local test environment. The [portal page](../docs/portal.md) shows the pages and describes how to use them. This README covers building the portal and checking the built pages.

## Build and open the portal

The lockfile pins the [Fluent UI](https://github.com/microsoft/fluentui) web components, build tools and browser test driver. The build bundles the link component locally. Viewing the portal needs no package registry, CDN, or running service.

1. From `portal`, run `npm ci --ignore-scripts --no-audit` using your configured package registry. npm installs the locked packages into `portal/node_modules` and exits with status 0.
2. Run `cargo xtask portal-assets` from the workspace root, or `npm run build` from `portal`. The build writes the pages, the bundled link script, the styles, and the notices to `portal/dist`:

   ```console
   $ npm run build

   > build
   > node build.mjs

   $ echo "exit $?"
   exit 0
   $ ls dist
   about.html
   index.html
   navigation.js
   notices.txt
   shell.css
   $ echo "exit $?"
   exit 0
   ```

   If the task can't start `node`, it exits with status 1. Install [Node.js](https://nodejs.org/) and make sure `node --version` works in the same terminal. The [development tasks page](../docs/xtask.md#cargo-xtask-portal-assets) shows the error.
3. Open `portal/dist/index.html` in a browser. The browser shows the **Overview** page.

To serve the portal at a forwarded prefix, mount the whole `dist` directory and open its `index.html` or a directory URL ending in `/`. Sibling links and assets resolve relative to the document. Distribute `notices.txt` with the assets.

The portal uses `@fluentui/web-components` for link behavior and styling instead of maintaining its own implementation of the Fluent component. At build time, `esbuild` bundles the link and its imports into one local script without shipping the whole component library. The test driver, `playwright-core`, sends real keystrokes and reads the browser's accessibility tree without installing another browser. Neither build tool ships in the portal.

## Check the built pages

Run the following commands from the workspace root on an x86-64 machine with [Podman](https://podman.io/). Set npm's registry to your approved feed before provisioning. The [test image recipe](Containerfile.test) verifies the browser package's signature and checksum, then installs the locked npm packages. Only provisioning needs network access.

```shell
base=mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
image="localhost/portal-check:$(git rev-parse --short HEAD)-$$"
podman pull "$base"
podman build --pull=never --ignorefile portal/test.containerignore -f portal/Containerfile.test --build-arg "NPM_REGISTRY=$(npm config get registry)" -t "$image" .
podman run --rm --pull=never --network none --user dev "$image"
```

The last command builds and tests the assets without host mounts. It runs the browser inside the container because the checks use Chromium's accessibility protocol. The tests visit each built page beneath a forwarded prefix on an ephemeral loopback port. A request outside that prefix fails the check. The tests press Tab through each page, then Enter on **Skip to content**, and fail if any focus outline has less than 3:1 contrast with the color behind it. Another check delays the link script by 300 ms and fails unless **About** opens when clicked as soon as it appears. A separate offline check opens `index.html` directly from disk, follows **About**, and checks the heading and test-double notice. The image records its installed RPMs in `/opt/portal-rpms.txt`. Use the same image for other local browser checks, then remove it with `podman rmi "$image"`.

A passing run ends with this summary:

```console
...
ℹ tests 7
ℹ suites 0
ℹ pass 7
ℹ fail 0
ℹ cancelled 0
ℹ skipped 0
ℹ todo 0
ℹ duration_ms 6890.598441
```
