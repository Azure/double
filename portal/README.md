# Local portal

The Azure Double portal identifies the local test environment. Each page carries a test-double notice. **Azure Double** in the top bar returns to **Overview**. The **Workspace** navigation opens **Overview** or **About** and marks the current page. Press Tab to move through links, Shift+Tab to move back, or Enter on **Skip to content** to focus the main section.

## Build and open the portal

From `portal`, run `npm ci --ignore-scripts --no-audit` using your configured package registry. The lockfile pins the [Fluent UI](https://github.com/microsoft/fluentui) web components, build tools and browser test driver. The build bundles the link component locally. Viewing the portal needs no package registry, CDN, or running service.

Run `cargo xtask portal-assets` from the workspace root, or `npm run build` from `portal`. If the task cannot start `node`, install [Node.js](https://nodejs.org/) and make sure `node --version` works in the same terminal. Open `portal/dist/index.html` in a browser. To serve the portal at a forwarded prefix, mount the whole `dist` directory and open its `index.html` or a directory URL ending in `/`. Sibling links and assets resolve relative to the document. Distribute `notices.txt` with the assets.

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
