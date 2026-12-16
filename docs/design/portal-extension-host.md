# Portal extension host design

This page describes the design for the browser side of [portal extensions](portal-extensions.md): the script that the portal shell loads, how it mounts what installed providers add, and how a provider's module is written. The extension host in [`portal/extensions`](../../portal/extensions) holds the host, its registry, its resource panel, its [drawing helpers](../../portal/extensions/ui.js), and its tests. The `azure-double-portal-extension` crate embeds the host's built files from `portal/extensions/dist` in [`src/host.rs`](../../crates/azure-double-portal-extension/src/host.rs) and serves them under `/extensions/`.

The design follows [Beautiful, accessible interface](principles.md#p12-beautiful-accessible-interface). Every surface a provider adds says in plain words what it shows and why, every state has a message, and every control works from the keyboard in the light and dark themes.

## How the portal loads a contribution

The shell loads one script, `host.js`. The host asks the server which providers are installed and mounts only what the answer lists.

```mermaid
sequenceDiagram
    participant Shell as Portal shell
    participant Host as Extension host
    participant Server as azure-double
    participant Module as Provider module
    Shell->>Host: Loads host.js
    Host->>Server: GET ./api/portal/extensions
    alt No provider is installed, or the route is missing
        Server-->>Host: An empty list, or a non-JSON answer
        Host-->>Shell: Adds nothing to the header
    else A provider is installed
        Server-->>Host: The descriptor
        opt The descriptor lists refused providers
            Host-->>Shell: Adds a notice that lists them
        end
        Host->>Module: Imports the header action's module
        Host->>Module: mount(slot, context)
        Note over Host,Module: A blade's module loads only when a person opens its tab
    end
```

The descriptor is the JSON that [portal extensions](portal-extensions.md#the-descriptor) describes. The server serves each module from `./extensions/{provider}/`.

The host publishes `window.portalExtensions` as soon as it has the registry, before any header action finishes mounting.

| Member | What it is |
|---|---|
| `started` | A promise that resolves once `registry` and `openResource` are set. It doesn't wait for a header action |
| `ready` | A promise that resolves when every header action has finished mounting or failed |
| `registry` | The parts that passed the host's checks: the providers, the tabs, the header actions, the search providers, and the `refused` list |
| `openResource(target)` | Opens the resource panel for `{ id, type, name }` and selects the first tab |

A header action that never finishes mounting leaves its own slot empty and `ready` pending. The other header actions, the resource panel, and `openResource` don't wait for it.

## The registry the host builds

The host builds its own registry from what the server sends, so a descriptor from an older or newer server still works. The rules are the structural ones, and the host is more lenient about words than the crate. It refuses a part with a bad id, a module outside the provider's folder, a module that isn't a script ending in `.js` or `.mjs`, a tab without a title or a valid `appliesTo`, a header action without a label, or a search provider without a scope. It fills a missing provider title from the provider's name and a missing search label from its scope. It lists the declarations that pass, drops the refused one, and writes each refusal to the browser console, so one bad declaration doesn't remove the other providers' parts.

The `refused` list that the server sends is kept as text, one entry per provider with a string `provider` and a string `problem`. An entry that lacks either string is ignored.

## The notice for refused providers

A provider whose declaration the server refused adds nothing to the portal, and the host tells a person which ones. It adds a message bar under the **Test double** notice at the top of the page. The bar's title counts the services, one sentence says that the other services and the portal aren't affected, and a list gives each provider's name with what to correct in its declaration. The bar shows the server's words as text, never as markup, and it isn't added when the list is empty or missing.

![Notice in the light theme under the Test double notice, listing two fictional services that could not add to the portal, with callouts on the Test double notice, the warning icon, the explanation, and the first service in the list.](../images/portal-extensions-refused-light-1280.png)

![Notice in the dark theme under the Test double notice, with the same four callouts.](../images/portal-extensions-refused-dark-1280.png)

1. The **Test double** notice stays at the top of the page.
2. The warning icon marks the bar as a warning without relying on color alone.
3. The explanation says that other services and the portal keep working, and what to do.
4. Each line gives a service's name and what to correct in its declaration. The services are fictional sample data.

## The module contract

A module is an ES module that the provider ships. A tab or a header action exports `mount(root, context)` and may return a function that removes what it added. The host calls that function when a person closes the panel or selects another tab. A search module exports `search(query, { signal, limit })`.

The `context` is the module's view of the portal, and it is frozen.

| Member | What it does |
|---|---|
| `provider` | The provider's name. |
| `api.fetch(path, init)` | Calls the portal's own JSON API. [What a provider module can do](#what-a-provider-module-can-do) gives the exact scope. |
| `ui` | The portal's drawing helpers: `h` builds elements; `icon`, `iconButton`, and `button` draw Fluent-styled controls with their accessible names; `formatTime` writes a time; and `uniqueId` makes an id. |
| `announce(message)` | Speaks a message to screen readers through a polite live region. |
| `navigate(hash)` | Moves to an address inside the portal, such as `#resource?id=…`. |
| `routes.listen(route, handler)` and `routes.clear(route)` | Follow and clear an address route that the module adds, so the back button works. The route `resource` is the portal's own, and a call that uses it throws, so one module can't close the resource panel. A listener that throws is reported to the console and skipped, and the other listeners and the portal's routes keep working |
| `overlay(element)` | Mounts a drawer or dialog in the portal's overlay layer, outside the header, and returns a function that removes it. |

A tab's module also receives `resource`, the `{ id, type, name }` it is showing, and `close`, which closes the panel.

A header action that fails to load shows `<label> is unavailable` and the page keeps working. A tab that fails shows a message bar that reads `<title> could not load. Close the panel and open it again to retry.`, writes the error to the browser console, and the other tabs stay available.

## What a provider module can do

The host loads a module with `import()`, so the module's script runs in the portal's page with the same privileges as the portal's own scripts. A module can read and change the page, call any address the browser lets the page call, and use the page's storage. The checks below keep a provider's declaration tidy and catch mistakes. They don't isolate a module from the page, and the only protection against a harmful module is that the executable serves the modules of installed providers only.

| Check | What it does |
|---|---|
| The crate and the host refuse a module outside the provider's folder | A declaration can't point at another provider's file as its module |
| The host refuses a module whose address is on another origin | A declaration can't make the page import a script from elsewhere |
| `context.api.fetch` accepts only a string that starts with `/api/` and has no backslash | The host resolves the path under the portal's `api/` folder, and it refuses a path whose resolved address leaves that folder or the portal's origin, after dot segments and encoded dots are resolved |

`context.api.fetch(path, init)` calls the browser's `fetch` with the resolved address and passes `init` through unchanged, so a module can use any method, header, and body that the portal's API accepts. It sends the page's own credentials. The check applies to the call that goes through the helper. A module that calls `fetch` directly isn't covered by it.

The tests check the helper's behavior. A request to `/api/ok` returns status 200 and the body `{ "ok": true, "from": "the portal's api" }`. A path that resolves outside `/api/`, a path with a backslash, an address on another origin, and a value that isn't a string are each refused, and the server receives no request for them.

## The resource panel

The panel opens when a person selects a resource, and it shows the tabs that installed providers add for that resource.

![Resource panel in the light theme, opened on the Rules tab of the fictional contoso-vault key vault, with callouts on the title, resource type, explanation, tabs, tab summary, and tab content.](../images/portal-extensions-panel-light-1280.png)

1. The title is the resource's name.
2. The line under it is the resource type.
3. The explanation says where the tabs come from.
4. The tabs are the views that installed providers add for this type of resource. The arrow keys move between them, and Enter opens one.
5. The tab's summary comes from its declaration.
6. The tab's content is what the provider's module draws.

![Resource panel in the dark theme, opened on the Rules tab of the fictional contoso-vault key vault, with the same six callouts.](../images/portal-extensions-panel-dark-1280.png)

When no installed provider adds a tab for the resource's type, the panel says so and says what to do:

![Resource panel in the light theme for the fictional storage1 storage account, with a callout on the message that no installed service adds a view for this resource type.](../images/portal-extensions-empty-light-1280.png)

1. **No installed service adds a view for this resource type** explains that a service that manages this type of resource adds its tabs when it is installed.

The panel is a Fluent drawer that holds focus while it is open. Escape and **Close** close it and return focus to the control that opened it. Its address, `#resource?id=…&type=…&name=…&blade=…`, identifies the resource and the selected tab, so the back button and a shared link reach the same view. An address with no resource id closes the panel and clears the address, so the panel never keeps showing the resource it showed before. At 390 pixels wide the drawer is as wide as the window less a 24-pixel strip of the page, and nothing scrolls sideways.

![Resource panel in the dark theme at 390 pixels wide, showing the Access tab of the fictional contoso-vault key vault.](../images/portal-extensions-panel-dark-390.png)

## The header action

A provider's one header action sits on the right side of the portal header, after the portal's own links in the keyboard order. The label is its accessible name, and the same text is its tooltip.

![Portal header in the dark theme with keyboard focus on the header action of the sample provider, marked by callout 1, at the right of the header.](../images/portal-extensions-header-dark-1280.png)

1. The header action is the third control in the keyboard order, after **Skip to content** and **Azure Double**. Its focus ring is the Fluent double ring: a white outline with the theme's focus color inside it. The values are fictional sample data.

## Search providers

A search provider answers one scope of the portal's search box. The host lists the search declarations on `window.portalExtensions.registry.searchProviders`, and a search box calls the `runSearch` helper in `registry.js` with that registry. The host doesn't call `runSearch` and doesn't draw a search box.

`runSearch(registry, query, { load, limit, timeoutMs })` asks every provider at once and returns after each has answered, failed, or run out of time. `timeoutMs` is 4000 milliseconds unless the caller sets it, and `limit` is 8 results per scope. A provider that hasn't answered by then is reported in `errors`, and the other providers' results still return. A slow provider therefore delays the whole answer by up to `timeoutMs`, and a caller that shows results waits for that answer.

A result has an `id`, a `title`, an optional `subtitle` and `keywords`, and an `href` that opens it. Results rank by how well they match: an exact title match comes first, then a title prefix, a word prefix, a title substring, a subtitle match, and a keyword match. A provider that fails or isn't installed adds no result and doesn't hide the others.

## What the checks cover

The tests drive the built host in a real browser against a small fixture server, and read the registry directly. The browser is Microsoft Edge 159.0.4402.55 on Windows, driven by Playwright with the built `host.js` and `host.css`.

| What | How it is checked | Themes and size |
|---|---|---|
| Header action button | Axe tags `wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`, and `wcag22aa` find no violation. The icon's stroke measures at least 3:1 (WCAG 1.4.11). The focus ring measures at least 3:1 | Light and dark, 1280 pixels wide |
| Resource panel, its title, type, explanation, tab summary, selected tab, and tab content | Axe finds no violation. Each text color measures at least 4.5:1 (WCAG 1.4.3) | Light and dark, 1280 pixels wide |
| **Close** button | Tab reaches it, and its focus ring measures at least 3:1 | Light and dark, with reduced motion |
| Empty panel | Axe finds no violation, and the title measures at least 4.5:1 | Light and dark |
| Notice for refused providers | Axe finds no violation. The title, explanation, and list measure at least 4.5:1, and the icon at least 3:1 | Light and dark |
| Panel width | The page doesn't scroll sideways, and the dialog fits the window | 320 pixels wide, and 390 pixels in the screenshot |
| Motion | The drawer slides only when motion is allowed | Reduced motion on and off |

The tests also check behavior: a provider that isn't installed adds no tab, no header action, and no request, and it appears once it is installed; the host leaves the portal unchanged when the server has no descriptor route; the header action is reached after the portal's own links and works with Enter and Space; tabs for every resource come first and a tab change removes the previous tab's content; and Escape closes the panel and returns focus; a route listener that throws stops neither the other listeners nor the resource panel; a module can't listen to or clear the portal's own route; and an address that no listener hears, such as `#content`, leaves the open route in place and waits for a listener that a module adds later, which then hears the address as it is then.

The checks don't cover two things, and neither is verified: the **screen reader reading order**, and the **Windows high-contrast theme**. A forced-colors emulation in the browser isn't the Windows theme. Axe and the measured ratios find part of the problems, and a person still checks both before this page claims more.

## Check the host

Run these from `portal`, with `PORTAL_BROWSER` set to the path of a Chromium-based browser:

```console
npm run build
npm run check:extensions-dist
npm run test:extensions
```

`npm run check:extensions-dist` builds the host in memory from its sources and compares the result byte for byte with `extensions/dist`. It lists each file that differs, that is missing, or that a build doesn't make, and it exits with 1 when it finds any. Run it after a change to a file in `portal/extensions` to find out whether `dist` is current. `npm run build` rewrites `dist`.

The crate's own test compares the files the executable embeds with `portal/extensions/dist`, so the embedded files are the committed build. The `check:extensions-dist` command checks that the committed build is the build of the sources.

Run `node extensions/screenshots.mjs` from `portal` to retake the screenshots on this page. The script draws the numbered callouts onto the real page before it captures it, and its data is fictional.
