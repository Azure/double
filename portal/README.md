# Local portal

The Azure Double portal identifies the local test environment. Each page carries a test-double notice. **Azure Double** in the top bar returns to **Overview**. The **Workspace** navigation opens **Overview** or **About** and marks the current page. Press Tab to move through links, Shift+Tab to move back, or Enter on **Skip to content** to focus the main section.

## Build and open the portal

From `portal`, run `npm ci --ignore-scripts --no-audit` using your configured package registry. The lockfile pins the [Fluent UI](https://github.com/microsoft/fluentui) web components, build tools and browser test driver. The build bundles the link component locally. Viewing the portal needs no package registry, CDN, or running service.

Run `cargo xtask portal-assets` from the workspace root, or `npm run build` from `portal`. If the task cannot start `node`, install [Node.js](https://nodejs.org/) and make sure `node --version` works in the same terminal. Open `portal/dist/index.html` in a Chromium browser. To serve the portal at a forwarded prefix, mount the whole `dist` directory and open its `index.html` or a directory URL ending in `/`. Sibling links and assets resolve relative to the document, not the host root. Distribute `notices.txt` with the assets.

## Check the built pages

Set `PORTAL_BROWSER` to an installed Chromium or Microsoft Edge executable and run `npm test` from `portal` after building. The checks inspect the built files, serve them beneath a prefix on an ephemeral loopback port, and test navigation, keyboard focus and the notice on both pages. A separate offline browser context follows a link between the local files. The checks do not install a browser.
